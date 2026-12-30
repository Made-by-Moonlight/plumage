use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::Duration;

use plumage_client_app::{
    Leftovers, Place, PrepareError, Prepared, RemoteAddress, RepoSource, Review, ReviewOrder,
    SavedKind, SavedWork, StartFrom, WorkOrder, Workspaces,
};
use plumage_client_testing::workspace_contract::{DEFAULT_BRANCH, Hands};
use plumage_kernel::{CommitId, ItemName, Line, PlumeName, RepoName};
use tempfile::TempDir;

use crate::{GitWorkspaces, Identity, Limits};

pub const LIMITS: Limits = Limits {
    first_answer: Duration::from_secs(20),
    network: Duration::from_secs(20),
    large_files: Duration::from_secs(60),
    local: Duration::from_secs(20),
    lock: Duration::from_secs(60),
    running_git: Duration::from_millis(300),
};

pub struct Bench {
    pub folder: TempDir,
    pub workspaces: GitWorkspaces,
}

pub fn identity() -> Identity {
    Identity {
        name: "Roost".to_owned(),
        email: "roost@example.com".to_owned(),
    }
}

pub fn plume(name: &str) -> PlumeName {
    PlumeName::parse(name).unwrap()
}

pub fn item(name: &str) -> ItemName {
    ItemName::parse(name).unwrap()
}

pub fn subject() -> Line {
    Line::parse("feat: hand it in").unwrap()
}

pub fn repo_at(address: &str) -> RepoSource {
    RepoSource {
        name: RepoName::parse("Made-by-Moonlight/plumage").unwrap(),
        remote: RemoteAddress::new(address),
        checks: Vec::new(),
    }
}

pub fn order_at(repo: RepoSource, name: &str) -> WorkOrder {
    WorkOrder {
        plume: plume("tawny"),
        repo,
        item: item(name),
        start: StartFrom::DefaultBranch,
        needs: Vec::new(),
    }
}

pub fn raw_git(folder: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args(args)
        .current_dir(folder)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Agent")
        .env("GIT_AUTHOR_EMAIL", "agent@example.com")
        .env("GIT_COMMITTER_NAME", "Agent")
        .env("GIT_COMMITTER_EMAIL", "agent@example.com")
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap()
}

pub fn git(folder: &Path, args: &[&str]) -> String {
    let output = raw_git(folder, args);
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Drop for Bench {
    fn drop(&mut self) {
        unlock(self.folder.path());
    }
}

fn unlock(path: &Path) {
    let Ok(about) = fs::symlink_metadata(path) else {
        return;
    };
    if about.is_symlink() || !about.is_dir() {
        return;
    }
    let mode = about.permissions().mode();
    if fs::set_permissions(path, fs::Permissions::from_mode(mode | 0o700)).is_err() {
        return;
    }
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            unlock(&entry.path());
        }
    }
}

impl Bench {
    pub fn empty() -> Self {
        Self::with_format("sha1")
    }

    pub fn with_format(format: &str) -> Self {
        let folder = TempDir::new().unwrap();
        let format = format!("--object-format={format}");
        git(
            folder.path(),
            &["init", "-q", "--bare", "-b", "main", &format, "remote.git"],
        );
        let workspaces =
            GitWorkspaces::new(&folder.path().join("roost"), identity(), LIMITS).unwrap();
        Self { folder, workspaces }
    }

    pub fn new() -> Self {
        let bench = Self::empty();
        bench.land("readme", "hello");
        bench.land(".gitignore", "build/\n");
        bench
    }

    pub fn remote(&self) -> PathBuf {
        self.folder.path().join("remote.git")
    }

    pub fn repo(&self) -> RepoSource {
        repo_at(self.remote().to_str().unwrap())
    }

    pub fn place(&self) -> Place {
        Place {
            plume: plume("tawny"),
            repo: self.repo().name,
        }
    }

    pub fn order(&self, name: &str) -> WorkOrder {
        order_at(self.repo(), name)
    }

    pub fn folder_of_tawny(&self) -> PathBuf {
        let plume = self.folder.path().join("roost/plumes/tawny");
        let repo = fs::read_dir(plume).unwrap().next().unwrap().unwrap();
        repo.path().join("tree")
    }

    pub async fn try_prepare(&self, name: &str) -> Result<Prepared, PrepareError> {
        Workspaces::prepare(&self.workspaces, &self.order(name)).await
    }

    pub async fn prepare(&self, name: &str) -> Prepared {
        self.try_prepare(name).await.unwrap()
    }

    pub async fn review(&self, name: &str, commit: &CommitId) -> Review {
        let order = ReviewOrder {
            plume: plume(name),
            repo: self.repo(),
            item: item("verify"),
            commit: commit.clone(),
        };
        Workspaces::open_review(&self.workspaces, &order)
            .await
            .unwrap()
    }

    pub fn land(&self, file: &str, text: &str) -> CommitId {
        self.push_from_elsewhere(&self.repo().name, DEFAULT_BRANCH, file, text)
            .unwrap()
    }

    pub fn mirror(&self) -> PathBuf {
        fs::read_dir(self.folder.path().join("roost/mirrors"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|end| end == "git"))
            .unwrap()
    }

    pub fn saved_file(&self, saved: &SavedWork, file: &str) -> Option<String> {
        let name = format!("{}:{file}", saved.branch);
        let tip = git(&self.mirror(), &["rev-parse", saved.branch.as_str()]);
        assert_eq!(tip, saved.commit.as_str());
        let shown = raw_git(&self.mirror(), &["cat-file", "blob", &name]);
        shown
            .status
            .success()
            .then(|| String::from_utf8(shown.stdout).unwrap())
    }
}

pub fn only(leftovers: &[Leftovers]) -> &Leftovers {
    assert_eq!(leftovers.len(), 1, "{leftovers:?}");
    &leftovers[0]
}

pub fn of_kind<'a>(leftovers: &'a Leftovers, kind: &SavedKind) -> &'a SavedWork {
    leftovers
        .saved
        .iter()
        .find(|saved| saved.kind == *kind)
        .unwrap_or_else(|| panic!("no {kind:?} in {leftovers:?}"))
}

pub fn status(workspace: &Path) -> String {
    git(workspace, &["status", "--porcelain"])
}

impl Hands for Bench {
    fn write(&self, workspace: &Path, file: &str, text: &str) {
        let path = workspace.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, workspace: &Path, file: &str) -> Option<String> {
        let path = workspace.join(file);
        path.is_file().then(|| fs::read_to_string(path).unwrap())
    }

    fn commit(&self, workspace: &Path) -> Option<CommitId> {
        git(workspace, &["add", "-A"]);
        git(workspace, &["commit", "-q", "-m", "agent work"]);
        Some(CommitId::parse(&git(workspace, &["rev-parse", "HEAD"])).unwrap())
    }

    fn push_from_elsewhere(
        &self,
        _repo: &RepoName,
        branch: &str,
        file: &str,
        text: &str,
    ) -> Option<CommitId> {
        let elsewhere = TempDir::new().unwrap();
        let remote = self.remote();
        let remote = remote.to_str().unwrap();
        git(elsewhere.path(), &["clone", "-q", remote, "."]);
        let name = format!("origin/{branch}");
        raw_git(elsewhere.path(), &["checkout", "-q", "--detach", &name]);
        self.write(elsewhere.path(), file, text);
        let commit = self.commit(elsewhere.path());
        let target = format!("HEAD:refs/heads/{branch}");
        git(elsewhere.path(), &["push", "-q", "origin", &target]);
        commit
    }

    fn on_remote(&self, _repo: &RepoName, branch: &str) -> Option<CommitId> {
        let name = format!("refs/heads/{branch}");
        let found = raw_git(&self.remote(), &["rev-parse", "--verify", "-q", &name]);
        found
            .status
            .success()
            .then(|| CommitId::parse(String::from_utf8(found.stdout).unwrap().trim()).unwrap())
    }
}
