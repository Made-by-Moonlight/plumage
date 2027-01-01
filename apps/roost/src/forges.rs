use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use plumage_client_app::{
    CiState, FailedCheck, Forge, HostLogin, HostUnfit, MergeError, MergeMethod,
    OpenPullRequestError, PullLooks, PullRequest, ReadCiError, ReleaseRun, RemoteAddress,
    RepoLookup, RepoSource, Toolchain,
};
use plumage_client_github::GithubForge;
use plumage_client_gitlab::GitlabForge;
use plumage_kernel::{BranchName, CommitId, Fault};

#[derive(Debug, thiserror::Error)]
pub enum NoForge {
    #[error("{remote} names no host, so there is nowhere to open or merge a pull request")]
    NoHost { remote: String },
    #[error(
        "neither gh nor glab is logged in to {host}, so nothing can be merged there; run \
         `gh auth login --hostname {host}` if it is a GitHub, or \
         `glab auth login --hostname {host}` if it is a GitLab"
    )]
    UnknownHost { host: String },
    #[error("whether {host} is a GitHub or a GitLab could not be found out: {why}")]
    NotFoundOut { host: String, why: String },
    #[error("{host} could not be asked whether it is a GitHub or a GitLab: {why}")]
    Unreachable { host: String, why: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    GitHub,
    GitLab,
}

#[derive(Debug, Default)]
pub struct Forges {
    github: GithubForge,
    gitlab: GitlabForge,
    known: Mutex<HashMap<String, Kind>>,
}

impl Forges {
    pub fn new(github: GithubForge, gitlab: GitlabForge) -> Self {
        Self {
            github,
            gitlab,
            known: Mutex::default(),
        }
    }

    async fn kind_of(&self, remote: &RemoteAddress) -> Result<Kind, NoForge> {
        let Some((host, _path)) = remote.host_and_path() else {
            return Err(NoForge::NoHost {
                remote: remote.shown(),
            });
        };
        if let Some(kind) = self.lock().get(&host) {
            return Ok(*kind);
        }
        let kind = if GithubForge::is_home(&host) {
            Kind::GitHub
        } else if GitlabForge::is_home(&host) {
            Kind::GitLab
        } else {
            self.ask_programs(&host).await?
        };
        self.lock().insert(host, kind);
        Ok(kind)
    }

    async fn ask_programs(&self, host: &str) -> Result<Kind, NoForge> {
        let glab = self.gitlab.login_to(host).await;
        if glab == HostLogin::LoggedIn {
            return Ok(Kind::GitLab);
        }
        let gh = self.github.login_to(host).await;
        if gh == HostLogin::LoggedIn {
            return Ok(Kind::GitHub);
        }
        let host = host.to_owned();
        if let (HostLogin::NotLoggedIn, HostLogin::NotLoggedIn) = (&gh, &glab) {
            return Err(NoForge::UnknownHost { host });
        }
        let why = format!("{}; {}", said_by("gh", &gh), said_by("glab", &glab));
        let is_silent = [&gh, &glab]
            .iter()
            .any(|login| matches!(login, HostLogin::Unreachable(_)));
        Err(if is_silent {
            NoForge::Unreachable { host, why }
        } else {
            NoForge::NotFoundOut { host, why }
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Kind>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn said_by(program: &str, login: &HostLogin) -> String {
    match login {
        HostLogin::LoggedIn => format!("{program} is logged in to it"),
        HostLogin::NotLoggedIn => format!("{program} is not logged in to it"),
        HostLogin::NoProgram => format!(
            "{program} is not installed, or not in a folder Plumage looks in, so install it or name \
             its folder with `plumage toolchain --path DIR`"
        ),
        HostLogin::Unreachable(why) => format!("{program} could not reach it: {why}"),
        HostLogin::Failed(why) => format!("{program} failed: {why}"),
    }
}

fn no_opening(error: NoForge) -> OpenPullRequestError {
    match error {
        NoForge::Unreachable { .. } => OpenPullRequestError::ForgeUnreachable(error.to_string()),
        NoForge::NoHost { .. } | NoForge::UnknownHost { .. } | NoForge::NotFoundOut { .. } => {
            OpenPullRequestError::Unavailable(Fault::new(error))
        }
    }
}

fn no_reading(error: NoForge) -> ReadCiError {
    match error {
        NoForge::Unreachable { .. } => ReadCiError::ForgeUnreachable(error.to_string()),
        NoForge::NoHost { .. } | NoForge::UnknownHost { .. } | NoForge::NotFoundOut { .. } => {
            ReadCiError::Unavailable(Fault::new(error))
        }
    }
}

fn no_merging(error: NoForge) -> MergeError {
    match error {
        NoForge::Unreachable { .. } => MergeError::ForgeUnreachable(error.to_string()),
        NoForge::NoHost { .. } | NoForge::UnknownHost { .. } | NoForge::NotFoundOut { .. } => {
            MergeError::Unavailable(Fault::new(error))
        }
    }
}

impl Forge for Forges {
    fn use_toolchain(&self, toolchain: &Toolchain) {
        self.github.use_toolchain(toolchain);
        self.gitlab.use_toolchain(toolchain);
    }

    async fn finishes_on(&self, repo: &RepoSource) -> Result<(), HostUnfit> {
        let Some((host, _path)) = repo.remote.host_and_path() else {
            let no_host = NoForge::NoHost {
                remote: repo.remote.shown(),
            };
            return Err(HostUnfit::Cannot(no_host.to_string()));
        };
        if GithubForge::is_home(&host) {
            return self.github.finishes_on(repo).await;
        }
        if GitlabForge::is_home(&host) {
            return self.gitlab.finishes_on(repo).await;
        }
        let kind = match self.ask_programs(&host).await {
            Ok(kind) => kind,
            Err(error) => {
                self.lock().remove(&host);
                return Err(HostUnfit::Cannot(error.to_string()));
            }
        };
        self.lock().insert(host, kind);
        match kind {
            Kind::GitHub => self.github.finishes_on(repo).await,
            Kind::GitLab => self.gitlab.finishes_on(repo).await,
        }
    }

    async fn find_or_open(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        title: &str,
    ) -> Result<PullRequest, OpenPullRequestError> {
        match self.kind_of(&repo.remote).await.map_err(no_opening)? {
            Kind::GitHub => self.github.find_or_open(repo, branch, title).await,
            Kind::GitLab => self.gitlab.find_or_open(repo, branch, title).await,
        }
    }

    async fn find(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> Result<Option<PullRequest>, OpenPullRequestError> {
        match self.kind_of(&repo.remote).await.map_err(no_opening)? {
            Kind::GitHub => self.github.find(repo, branch).await,
            Kind::GitLab => self.gitlab.find(repo, branch).await,
        }
    }

    async fn look_at_pulls(
        &self,
        lookups: &[RepoLookup],
    ) -> Result<PullLooks, OpenPullRequestError> {
        let (mut github, mut gitlab) = (Vec::new(), Vec::new());
        for lookup in lookups {
            match self
                .kind_of(&lookup.repo.remote)
                .await
                .map_err(no_opening)?
            {
                Kind::GitHub => github.push(lookup.clone()),
                Kind::GitLab => gitlab.push(lookup.clone()),
            }
        }
        let mut found = PullLooks::default();
        for looked in [
            if github.is_empty() {
                None
            } else {
                Some(self.github.look_at_pulls(&github).await?)
            },
            if gitlab.is_empty() {
                None
            } else {
                Some(self.gitlab.look_at_pulls(&gitlab).await?)
            },
        ]
        .into_iter()
        .flatten()
        {
            found.looks.extend(looked.looks);
            found.open.extend(looked.open);
            found.allowance = found.allowance.or(looked.allowance);
        }
        Ok(found)
    }

    async fn close(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        comment: &str,
    ) -> Result<(), OpenPullRequestError> {
        match self.kind_of(&repo.remote).await.map_err(no_opening)? {
            Kind::GitHub => self.github.close(repo, branch, comment).await,
            Kind::GitLab => self.gitlab.close(repo, branch, comment).await,
        }
    }

    async fn ci_at(&self, repo: &RepoSource, commit: &CommitId) -> Result<CiState, ReadCiError> {
        match self.kind_of(&repo.remote).await.map_err(no_reading)? {
            Kind::GitHub => self.github.ci_at(repo, commit).await,
            Kind::GitLab => self.gitlab.ci_at(repo, commit).await,
        }
    }

    async fn failures_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Vec<FailedCheck>, ReadCiError> {
        match self.kind_of(&repo.remote).await.map_err(no_reading)? {
            Kind::GitHub => self.github.failures_at(repo, commit).await,
            Kind::GitLab => self.gitlab.failures_at(repo, commit).await,
        }
    }

    async fn release_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> Result<Option<ReleaseRun>, ReadCiError> {
        match self.kind_of(&repo.remote).await.map_err(no_reading)? {
            Kind::GitHub => self.github.release_at(repo, commit).await,
            Kind::GitLab => self.gitlab.release_at(repo, commit).await,
        }
    }

    async fn rerun_failed(&self, repo: &RepoSource, commit: &CommitId) -> Result<(), ReadCiError> {
        match self.kind_of(&repo.remote).await.map_err(no_reading)? {
            Kind::GitHub => self.github.rerun_failed(repo, commit).await,
            Kind::GitLab => self.gitlab.rerun_failed(repo, commit).await,
        }
    }

    async fn merge(
        &self,
        repo: &RepoSource,
        number: u64,
        head: &CommitId,
        method: MergeMethod,
    ) -> Result<CommitId, MergeError> {
        match self.kind_of(&repo.remote).await.map_err(no_merging)? {
            Kind::GitHub => self.github.merge(repo, number, head, method).await,
            Kind::GitLab => self.gitlab.merge(repo, number, head, method).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, read_to_string, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use plumage_client_app::{
        Forge, HostUnfit, MergeError, MergeMethod, OpenPullRequestError, PullState, ReadCiError,
        RemoteAddress, RepoLookup, RepoSource, Toolchain, full_reason,
    };
    use plumage_client_github::GithubForge;
    use plumage_client_gitlab::GitlabForge;
    use plumage_kernel::{BranchName, CommitId, RepoName};

    use super::Forges;

    fn program(folder: &Path, name: &str, own_host: &str) -> PathBuf {
        let path = folder.join(name);
        let script = format!(
            "#!/bin/sh\necho \"$*\" >> \"$0.calls\"\ncase \"$*\" in\n\
             'config get user --host {own_host}') echo someone;;\n\
             *quiet.example.com) echo 'dial tcp: i/o timeout' >&2; exit 1;;\n\
             config*) exit 1;;\n\
             auth*) echo 'not logged into any: has not been authenticated' >&2; exit 1;;\n\
             *graphql*) echo '{{\"data\":{{}}}}';;\n\
             *) echo '[]';;\nesac\n"
        );
        write(&path, script).unwrap();
        set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn forges(folder: &Path) -> Forges {
        Forges::new(
            GithubForge::with_program(program(folder, "gh", "github.example.com")),
            GitlabForge::with_program(program(folder, "glab", "gitlab.example.com")),
        )
    }

    fn repo(remote: &str) -> RepoSource {
        RepoSource {
            name: RepoName::parse("widgets").unwrap(),
            remote: RemoteAddress::new(remote),
            checks: Vec::new(),
        }
    }

    fn branch() -> BranchName {
        BranchName::parse("plumage/token-rotation").unwrap()
    }

    async fn state_of(
        forges: &Forges,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> Result<PullState, OpenPullRequestError> {
        let lookup = RepoLookup {
            repo: repo.clone(),
            branches: vec![branch.clone()],
            open_ones: false,
        };
        let looks = forges.look_at_pulls(&[lookup]).await?;
        Ok(looks.looks[&(repo.name.clone(), branch.clone())].state)
    }

    #[tokio::test]
    async fn each_repo_goes_to_the_forge_its_host_is() {
        for (remote, asked, other) in [
            ("git@github.com:acme/widgets.git", "gh", "glab"),
            ("https://gitlab.com/acme/widgets.git", "glab", "gh"),
            ("git@github.example.com:acme/widgets.git", "gh", "glab"),
            ("git@gitlab.example.com:acme/x/widgets.git", "glab", "gh"),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let forges = forges(folder.path());
            let is_home = !remote.contains("example.com");
            for _ in 0..2 {
                let state = state_of(&forges, &repo(remote), &branch()).await.unwrap();
                assert_eq!(state, PullState::Missing, "{remote}");
            }
            let calls = |name: &str| {
                let log = folder.path().join(format!("{name}.calls"));
                if log.exists() {
                    read_to_string(log).unwrap()
                } else {
                    String::new()
                }
            };
            assert_eq!(calls(asked).matches("api ").count(), 2, "{remote}");
            assert_eq!(calls(other).matches("api ").count(), 0, "{remote}");
            assert_eq!(
                calls(asked).matches("config ").count(),
                usize::from(!is_home),
                "{remote}"
            );
            assert!(!is_home || calls(other).is_empty(), "{remote}");
        }
    }

    #[tokio::test]
    async fn one_look_reads_github_in_a_batch_and_gitlab_by_its_own_calls() {
        let folder = tempfile::tempdir().unwrap();
        let forges = forges(folder.path());
        let on = |name: &str, remote: &str| RepoSource {
            name: RepoName::parse(name).unwrap(),
            remote: RemoteAddress::new(remote),
            checks: Vec::new(),
        };
        let hub = on("widgets", "git@github.com:acme/widgets.git");
        let lab = on("gadgets", "https://gitlab.com/acme/gadgets.git");
        let second = BranchName::parse("plumage/second").unwrap();
        let lookups = [
            RepoLookup {
                repo: hub.clone(),
                branches: vec![branch(), second.clone()],
                open_ones: true,
            },
            RepoLookup {
                repo: lab.clone(),
                branches: vec![branch(), second.clone()],
                open_ones: true,
            },
        ];

        let found = forges.look_at_pulls(&lookups).await.unwrap();

        for repo in [&hub, &lab] {
            for one in [branch(), second.clone()] {
                assert_eq!(
                    found.looks[&(repo.name.clone(), one)].state,
                    PullState::Missing
                );
            }
            assert_eq!(found.open[&repo.name], Vec::<BranchName>::new());
        }
        let calls =
            |name: &str| read_to_string(folder.path().join(format!("{name}.calls"))).unwrap();
        assert_eq!(calls("gh").matches("graphql").count(), 1, "{}", calls("gh"));
        assert_eq!(calls("gh").lines().count(), 1, "{}", calls("gh"));
        assert_eq!(
            calls("glab").matches("api ").count(),
            3,
            "{}",
            calls("glab")
        );
    }

    #[tokio::test]
    async fn a_host_neither_knows_is_named_whatever_is_asked() {
        let folder = tempfile::tempdir().unwrap();
        let forges = forges(folder.path());
        let lost = repo("https://me:s3cret@git.example.com/acme/widgets.git");
        let commit = CommitId::parse(&"a".repeat(40)).unwrap();

        let opened = forges.find_or_open(&lost, &branch(), "x").await;
        let read = forges.ci_at(&lost, &commit).await;
        let merged = forges.merge(&lost, 1, &commit, MergeMethod::Rebase).await;

        let (Err(opened), Err(read), Err(merged)) = (opened, read, merged) else {
            panic!("a host nobody knows was used");
        };
        assert!(matches!(opened, OpenPullRequestError::Unavailable(_)));
        assert!(matches!(read, ReadCiError::Unavailable(_)));
        assert!(matches!(merged, MergeError::Unavailable(_)));
        for reason in [
            full_reason(&opened),
            full_reason(&read),
            full_reason(&merged),
        ] {
            assert!(
                reason.contains("neither gh nor glab is logged in to git.example.com"),
                "{reason}"
            );
            assert!(!reason.contains("s3cret"), "{reason}");
        }
        let folder = state_of(&forges, &repo("/srv/git/widgets.git"), &branch()).await;
        let reason = full_reason(&folder.unwrap_err());
        assert!(
            reason.contains("/srv/git/widgets.git names no host"),
            "{reason}"
        );
    }

    const ONLY_HERE: &str = "plumage-glab-only-in-a-toolchain";

    #[tokio::test]
    async fn a_program_only_in_the_toolchain_is_found_there_from_the_next_call_on() {
        let shims = tempfile::tempdir().unwrap();
        program(shims.path(), "plumage-helper-of-glab", "");
        let glab = program(shims.path(), ONLY_HERE, "gitlab.example.com");
        let script = read_to_string(&glab).unwrap().replacen(
            "case",
            "pwd >> \"$0.folders\"\nplumage-helper-of-glab auth 2>/dev/null || [ $? = 1 ] || exit 9\ncase",
            1,
        );
        write(&glab, script).unwrap();
        let forges = Forges::new(
            GithubForge::with_program("plumage-no-such-gh"),
            GitlabForge::with_program(ONLY_HERE),
        );
        let own = repo("git@gitlab.example.com:acme/widgets.git");
        let home = repo("git@gitlab.com:acme/widgets.git");

        for lost in [&own, &home] {
            let error = state_of(&forges, lost, &branch()).await.unwrap_err();
            assert!(matches!(error, OpenPullRequestError::Unavailable(_)));
            let reason = full_reason(&error);
            assert!(reason.contains("is not installed"), "{reason}");
            assert!(
                reason.contains("`plumage toolchain --path DIR`"),
                "{reason}"
            );
            assert!(!reason.contains("logged in"), "{reason}");
        }

        forges.use_toolchain(&Toolchain::new([shims.path().to_owned()]).unwrap());
        for found in [&own, &home] {
            let state = state_of(&forges, found, &branch()).await.unwrap();
            assert_eq!(state, PullState::Missing);
        }
        let folders = read_to_string(shims.path().join(format!("{ONLY_HERE}.folders"))).unwrap();
        assert!(folders.lines().all(|folder| folder == "/"), "{folders}");
    }

    #[tokio::test]
    async fn a_host_that_does_not_answer_is_tried_again() {
        let folder = tempfile::tempdir().unwrap();
        let forges = forges(folder.path());
        let quiet = repo("git@quiet.example.com:acme/widgets.git");
        let commit = CommitId::parse(&"a".repeat(40)).unwrap();
        assert!(matches!(
            state_of(&forges, &quiet, &branch()).await,
            Err(OpenPullRequestError::ForgeUnreachable(why)) if why.contains("quiet.example.com")
        ));
        assert!(matches!(
            forges.ci_at(&quiet, &commit).await,
            Err(ReadCiError::ForgeUnreachable(_))
        ));
        assert!(matches!(
            forges.merge(&quiet, 1, &commit, MergeMethod::Rebase).await,
            Err(MergeError::ForgeUnreachable(_))
        ));
    }

    #[tokio::test]
    async fn a_program_that_fails_is_not_taken_for_a_missing_login() {
        let folder = tempfile::tempdir().unwrap();
        let broken = folder.path().join("glab");
        write(&broken, "#!/bin/sh\necho 'no version is set' >&2\nexit 1\n").unwrap();
        set_permissions(&broken, Permissions::from_mode(0o755)).unwrap();
        let forges = Forges::new(
            GithubForge::with_program(program(folder.path(), "gh", "github.example.com")),
            GitlabForge::with_program(broken),
        );
        let lost = repo("git@git.example.com:acme/widgets.git");
        let reason = full_reason(&state_of(&forges, &lost, &branch()).await.unwrap_err());
        assert!(
            reason.contains("gh is not logged in to it; glab failed: no version is set"),
            "{reason}"
        );
    }

    #[tokio::test]
    async fn finishing_is_asked_of_the_program_even_on_the_homes_and_after_a_host_was_known() {
        let folder = tempfile::tempdir().unwrap();
        let forges = forges(folder.path());
        for (remote, program) in [
            ("git@github.com:acme/widgets.git", "gh"),
            ("git@ssh.github.com:acme/widgets.git", "gh"),
            ("https://gitlab.com/acme/widgets.git", "glab"),
            ("git@altssh.gitlab.com:acme/widgets.git", "glab"),
        ] {
            let lost = forges.finishes_on(&repo(remote)).await.unwrap_err();
            let HostUnfit::Cannot(why) = lost;
            assert!(
                why.contains(&format!("{program} is not logged in")),
                "{why}"
            );
        }
        for remote in ["git@github.example.com:acme/widgets.git"] {
            forges.finishes_on(&repo(remote)).await.unwrap();
        }
        let known = repo("git@gitlab.example.com:acme/widgets.git");
        forges.finishes_on(&known).await.unwrap();
        state_of(&forges, &known, &branch()).await.unwrap();

        let gone = tempfile::tempdir().unwrap();
        let logged_out = Forges::new(
            GithubForge::with_program(program(gone.path(), "gh", "nowhere.example.com")),
            GitlabForge::with_program(gone.path().join("glab")),
        );
        let remote = repo("git@gitlab.example.com:acme/widgets.git");
        let HostUnfit::Cannot(why) = logged_out.finishes_on(&remote).await.unwrap_err();
        assert!(why.contains("glab is not installed"), "{why}");
    }

    #[tokio::test]
    async fn a_host_forgotten_after_logout_is_not_taken_from_what_was_known() {
        let folder = tempfile::tempdir().unwrap();
        let forges = forges(folder.path());
        let remote = repo("git@gitlab.example.com:acme/widgets.git");
        forges.finishes_on(&remote).await.unwrap();
        let glab = folder.path().join("glab");
        write(&glab, "#!/bin/sh\nexit 1\n").unwrap();
        let HostUnfit::Cannot(why) = forges.finishes_on(&remote).await.unwrap_err();
        assert!(why.contains("is not logged in"), "{why}");
    }

    #[tokio::test]
    async fn a_remote_without_a_host_or_a_path_cannot_be_finished_on() {
        let folder = tempfile::tempdir().unwrap();
        let forges = forges(folder.path());
        for (remote, said) in [
            ("/srv/git/widgets.git", "names no host"),
            ("https://github.com/only-one", "not a GitHub repository"),
            ("https://gitlab.com/only-one", "not a GitLab repository"),
        ] {
            let HostUnfit::Cannot(why) = forges.finishes_on(&repo(remote)).await.unwrap_err();
            assert!(why.contains(said), "{remote}: {why}");
        }
    }
}
