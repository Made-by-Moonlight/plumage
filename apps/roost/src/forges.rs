use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use plumage_client_app::{
    CiState, FailedCheck, Forge, MergeError, MergeMethod, OpenPullRequestError, PullRequest,
    PullState, ReadCiError, RemoteAddress, RepoSource,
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
        } else if GitlabForge::is_home(&host) || self.gitlab.is_logged_in(&host).await {
            Kind::GitLab
        } else if self.github.is_logged_in(&host).await {
            Kind::GitHub
        } else {
            return Err(NoForge::UnknownHost { host });
        };
        self.lock().insert(host, kind);
        Ok(kind)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Kind>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn no_opening(error: NoForge) -> OpenPullRequestError {
    OpenPullRequestError::Unavailable(Fault::new(error))
}

fn no_reading(error: NoForge) -> ReadCiError {
    ReadCiError::Unavailable(Fault::new(error))
}

fn no_merging(error: NoForge) -> MergeError {
    MergeError::Unavailable(Fault::new(error))
}

impl Forge for Forges {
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

    async fn pull_state(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> Result<PullState, OpenPullRequestError> {
        match self.kind_of(&repo.remote).await.map_err(no_opening)? {
            Kind::GitHub => self.github.pull_state(repo, branch).await,
            Kind::GitLab => self.gitlab.pull_state(repo, branch).await,
        }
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
        Forge, MergeError, MergeMethod, OpenPullRequestError, PullState, ReadCiError,
        RemoteAddress, RepoSource, full_reason,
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
             config*|auth*) exit 1;;\n\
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
                let state = forges.pull_state(&repo(remote), &branch()).await.unwrap();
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
        let folder = forges
            .pull_state(&repo("/srv/git/widgets.git"), &branch())
            .await;
        let reason = full_reason(&folder.unwrap_err());
        assert!(
            reason.contains("/srv/git/widgets.git names no host"),
            "{reason}"
        );
    }
}
