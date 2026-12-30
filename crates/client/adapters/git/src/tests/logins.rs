use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumage_client_app::{PrepareError, RemoteAddress, RepoSource, Toolchain, Workspaces};
use plumage_client_testing::workspace_contract::Hands;

use super::bench::{Bench, LIMITS, identity, item, order_at, plume, repo_at};
use super::server::{Rules, Server};
use crate::GitWorkspaces;

pub const PASSWORD: &str = "sesame";
pub const KIT_WITH_SESAME: &str = "Basic a2l0OnNlc2FtZQ==";
const KIT_WITH_TREACLE: &str = "Basic a2l0OnRyZWFjbGU=";

pub struct Helpers {
    pub folder: PathBuf,
}

impl Helpers {
    pub fn new(bench: &Bench) -> Self {
        let folder = bench.folder.path().join("tools");
        fs::create_dir(&folder).unwrap();
        let helpers = Self { folder };
        helpers.logged_in("gh", "nowhere", PASSWORD);
        helpers.logged_in("glab", "nowhere", PASSWORD);
        helpers
    }

    pub fn logged_in(&self, program: &str, host: &str, password: &str) {
        let file = self.folder.join(program);
        let script = format!(
            "#!/bin/sh\necho \"{program} $* in $PWD\" >> '{log}'\n\
             env | grep TOKEN >> '{log}'\n\
             [ \"$*\" = 'auth git-credential get' ] || exit 1\n\
             grep -Fq 'host={host}' || exit 1\n\
             echo 'a word with {password} in it' >&2\n\
             echo username=kit\necho password={password}\n",
            log = self.log().display(),
        );
        fs::write(&file, script).unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o755)).unwrap();
    }

    fn log(&self) -> PathBuf {
        self.folder.join("log")
    }

    fn asked(&self) -> String {
        fs::read_to_string(self.log()).unwrap_or_default()
    }
}

fn private_server(bench: &Bench, accepts: &'static str) -> Server {
    super::bench::git(&bench.remote(), &["config", "http.receivepack", "true"]);
    Server::start(Rules {
        root: bench.folder.path().to_owned(),
        accepts: Some(accepts),
        ..Rules::default()
    })
}

pub fn workspaces_with(folder: &Path, tools: &Path) -> GitWorkspaces {
    let mut workspaces = GitWorkspaces::new(&folder.join("roost"), identity(), LIMITS).unwrap();
    workspaces.git.logins.scheme = "http";
    let toolchain = Toolchain::new([tools.to_owned()]).unwrap();
    Workspaces::use_toolchain(&workspaces, &toolchain);
    workspaces
}

fn files_holding(folder: &Path, word: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files_holding(&path, word));
        } else if path.is_file()
            && String::from_utf8_lossy(&fs::read(&path).unwrap()).contains(word)
        {
            found.push(path);
        }
    }
    found
}

async fn build_and_publish(workspaces: &GitWorkspaces, bench: &Bench, repo: &RepoSource) {
    let order = order_at(repo.clone(), "first");
    let path = Workspaces::prepare(workspaces, &order).await.unwrap().path;
    bench.write(&path, "feature", "done");
    let commit = bench.commit(&path).unwrap();
    Workspaces::publish(workspaces, &plume("tawny"), repo, &item("first"))
        .await
        .unwrap();
    assert_eq!(bench.on_remote(&repo.name, "plumage/first"), Some(commit));
}

#[tokio::test]
async fn a_private_repo_is_read_and_pushed_with_the_login_that_gh_or_glab_has() {
    for program in ["gh", "glab"] {
        let bench = Bench::new();
        let server = private_server(&bench, KIT_WITH_SESAME);
        let helpers = Helpers::new(&bench);
        helpers.logged_in(program, &server.host, PASSWORD);
        let workspaces = workspaces_with(bench.folder.path(), &helpers.folder);
        build_and_publish(&workspaces, &bench, &repo_at(&server.address())).await;

        assert!(
            helpers
                .asked()
                .contains(&format!("{program} auth git-credential get in /\n"))
        );
        let kept = files_holding(&bench.folder.path().join("roost"), PASSWORD);
        assert!(kept.is_empty(), "{kept:?}");
    }
}

#[tokio::test]
async fn work_that_stays_on_the_machine_never_asks_for_a_login() {
    let bench = Bench::new();
    let server = private_server(&bench, KIT_WITH_SESAME);
    let helpers = Helpers::new(&bench);
    helpers.logged_in("glab", &server.host, PASSWORD);
    let workspaces = workspaces_with(bench.folder.path(), &helpers.folder);
    let repo = repo_at(&server.address());
    let order = order_at(repo.clone(), "first");
    let path = Workspaces::prepare(&workspaces, &order).await.unwrap().path;
    assert_ne!(helpers.asked(), "");
    fs::remove_file(helpers.log()).unwrap();

    bench.write(&path, "draft", "x");
    Workspaces::save(&workspaces, &bench.place()).await.unwrap();
    Workspaces::resume(&workspaces, &bench.place(), &item("first"))
        .await
        .unwrap();
    assert_eq!(helpers.asked(), "");
    let config = fs::read_to_string(path.join(".git/config")).unwrap();
    assert!(!config.contains("credential"), "{config}");
}

#[tokio::test]
async fn a_login_is_not_given_to_another_host_that_the_remote_sends_git_on_to() {
    let bench = Bench::new();
    let other = private_server(&bench, KIT_WITH_SESAME);
    let first = Server::start(Rules {
        root: bench.folder.path().to_owned(),
        sends_on_to: Some(other.host.clone()),
        ..Rules::default()
    });
    let helpers = Helpers::new(&bench);
    helpers.logged_in("gh", "", PASSWORD);
    helpers.logged_in("glab", "", PASSWORD);
    let workspaces = workspaces_with(bench.folder.path(), &helpers.folder);
    let order = order_at(repo_at(&first.address()), "first");
    let refused = Workspaces::prepare(&workspaces, &order).await;
    assert!(
        matches!(refused, Err(PrepareError::RemoteUnreachable(_))),
        "{refused:?}"
    );
    assert_eq!(other.logins_seen(), [""; 0]);
    assert_eq!(helpers.asked(), "");
}

#[tokio::test]
async fn a_login_that_is_refused_or_missing_says_the_host_and_what_to_run_but_no_password() {
    let bench = Bench::new();
    let server = private_server(&bench, KIT_WITH_TREACLE);
    let helpers = Helpers::new(&bench);
    let workspaces = workspaces_with(bench.folder.path(), &helpers.folder);
    let order = order_at(repo_at(&server.address()), "first");
    for host in ["nowhere", server.host.as_str()] {
        helpers.logged_in("glab", host, PASSWORD);
        let refused = Workspaces::prepare(&workspaces, &order).await;
        let Err(PrepareError::RemoteUnreachable(why)) = refused else {
            panic!("{refused:?}");
        };
        let advice = format!("`glab auth login --hostname {}`", server.host);
        assert!(why.contains(&advice), "{why}");
        assert!(!why.contains(PASSWORD), "{why}");
    }
    assert!(server.logins_seen().contains(&KIT_WITH_SESAME.to_owned()));
}

const CHILD_FOLDER: &str = "PLUMAGE_TEST_LOGIN_FOLDER";
const CHILD_REMOTE: &str = "PLUMAGE_TEST_LOGIN_REMOTE";

#[tokio::test]
async fn child_login_check() {
    let Ok(folder) = std::env::var(CHILD_FOLDER) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let remote = std::env::var(CHILD_REMOTE).unwrap();
    let workspaces = workspaces_with(&folder, &folder.join("tools"));
    let mut order = order_at(repo_at(&remote), "first");
    order.repo.remote = RemoteAddress::new(remote);
    Workspaces::prepare(&workspaces, &order).await.unwrap();
}

fn prepare_with_own_settings(bench: &Bench, server: &Server, settings: &str) {
    let global = bench.folder.path().join("global.gitconfig");
    fs::write(&global, settings).unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::logins::child_login_check"])
        .env(CHILD_FOLDER, bench.folder.path())
        .env(CHILD_REMOTE, server.address())
        .env("GIT_CONFIG_GLOBAL", &global)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GH_TOKEN", "for-another-host")
        .env("GH_ENTERPRISE_TOKEN", "for-another-host")
        .env("GITLAB_TOKEN", "for-another-host")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[tokio::test]
async fn a_login_from_the_persons_own_settings_comes_first() {
    let bench = Bench::new();
    let server = private_server(&bench, KIT_WITH_TREACLE);
    let helpers = Helpers::new(&bench);
    helpers.logged_in("gh", &server.host, PASSWORD);
    let own =
        "[credential]\n\thelper = \"!f() { echo username=kit; echo password=treacle; }; f\"\n";
    prepare_with_own_settings(&bench, &server, own);
    assert_eq!(helpers.asked(), "");
    assert!(!server.logins_seen().contains(&KIT_WITH_SESAME.to_owned()));
}

#[tokio::test]
async fn a_borrowed_login_is_not_kept_by_the_persons_own_helper_and_no_other_hosts_token_is_used() {
    let bench = Bench::new();
    let server = private_server(&bench, KIT_WITH_SESAME);
    let helpers = Helpers::new(&bench);
    helpers.logged_in("glab", &server.host, PASSWORD);
    let store = bench.folder.path().join("stored");
    let own = format!(
        "[credential]\n\thelper = store --file {store}\n\
         [credential \"http://{host}\"]\n\thelper = store --file {store}\n",
        store = store.display(),
        host = server.host,
    );
    prepare_with_own_settings(&bench, &server, &own);
    assert!(helpers.asked().contains("glab auth git-credential get"));
    assert!(
        !helpers.asked().contains("for-another-host"),
        "{}",
        helpers.asked()
    );
    assert!(!store.exists());
}
