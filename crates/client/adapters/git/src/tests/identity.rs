use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use plumage_client_app::{
    CheckoutOrder, Opening, PrepareError, ReadOrder, ReadingOrder, ResumeError, SaveError,
    SavedKind, StartFrom, WorkOrder, Workspaces,
};
use plumage_client_testing::workspace_contract::Hands;
use plumage_kernel::CommitId;

use super::bench::{Bench, LIMITS, git, item, of_kind, order_at, plume, repo_at};
use crate::{GitWorkspaces, Identity};
use plumage_client_app::GitIdentity;

fn workspaces_with(bench: &Bench, name: &str, email: &str) -> GitWorkspaces {
    GitWorkspaces::new(
        &bench.folder.path().join("roost"),
        Identity {
            name: name.to_owned(),
            email: email.to_owned(),
        },
        LIMITS,
    )
    .unwrap()
}

fn local_config_values(workspace: &Path, key: &str) -> Vec<String> {
    let output = Command::new("git")
        .args(["config", "--local", "--get-all", key])
        .current_dir(workspace)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git config --local --get-all {key}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn assert_local_identity(workspace: &Path, name: &str, email: &str) {
    assert_eq!(local_config_values(workspace, "user.name"), [name]);
    assert_eq!(local_config_values(workspace, "user.email"), [email]);
}

fn commit_without_identity_env(workspace: &Path, global_config: Option<&Path>) -> CommitId {
    let mut command = Command::new("git");
    command
        .args(["commit", "-q", "-m", "agent commit"])
        .current_dir(workspace)
        .env_remove("GIT_AUTHOR_NAME")
        .env_remove("GIT_AUTHOR_EMAIL")
        .env_remove("GIT_COMMITTER_NAME")
        .env_remove("GIT_COMMITTER_EMAIL")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_EDITOR", "true");
    match global_config {
        Some(path) => {
            command.env("GIT_CONFIG_GLOBAL", path);
        }
        None => {
            command.env("GIT_CONFIG_GLOBAL", "/dev/null");
        }
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "git commit: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    CommitId::parse(&git(workspace, &["rev-parse", "HEAD"])).unwrap()
}

fn commit_identities(repo: &Path, rev: &str) -> String {
    git(repo, &["log", "-1", "--format=%an <%ae> | %cn <%ce>", rev])
}

#[tokio::test]
async fn every_workspace_created_holds_the_configured_identity_in_local_config() {
    let bench = Bench::new();
    let workspaces = workspaces_with(&bench, "Finch", "finch@example.com");

    let opened = Workspaces::open(
        &workspaces,
        &Opening {
            plume: plume("tawny"),
            repo: bench.repo(),
            holding: None,
        },
    )
    .await
    .unwrap();
    assert_local_identity(&opened, "Finch", "finch@example.com");

    let prepared = Workspaces::prepare(&workspaces, &bench.order("first"))
        .await
        .unwrap();
    assert_local_identity(&prepared.path, "Finch", "finch@example.com");

    bench.write(&prepared.path, "feature", "done");
    git(&prepared.path, &["add", "feature"]);
    let commit = commit_without_identity_env(&prepared.path, None);
    assert_eq!(
        commit_identities(&prepared.path, commit.as_str()),
        "Finch <finch@example.com> | Finch <finch@example.com>"
    );

    let saved = Workspaces::save(&workspaces, &bench.place())
        .await
        .unwrap()
        .commit
        .unwrap();
    let review = Workspaces::open_review(
        &workspaces,
        &plumage_client_app::ReviewOrder {
            plume: plume("snowy"),
            repo: bench.repo(),
            item: item("verify"),
            commit: saved.clone(),
        },
    )
    .await
    .unwrap();
    assert_local_identity(&review.path, "Finch", "finch@example.com");

    let checkout = Workspaces::open_checkout(
        &workspaces,
        &CheckoutOrder {
            plume: plume("tawny"),
            repo: bench.repo(),
            commit: saved,
            keep_ignored: false,
        },
    )
    .await
    .unwrap();
    assert_local_identity(&checkout, "Finch", "finch@example.com");

    let reading = Workspaces::open_reading(
        &workspaces,
        &ReadingOrder {
            plume: plume("barn"),
            repo: bench.repo(),
            pictures: Vec::new(),
        },
    )
    .await
    .unwrap()
    .path;
    assert_local_identity(&reading, "Finch", "finch@example.com");

    let read = Workspaces::open_read(
        &workspaces,
        &ReadOrder {
            plume: plume("tawny"),
            beside: bench.repo().name,
            repo: bench.repo(),
        },
    )
    .await
    .unwrap();
    assert_local_identity(&read, "Finch", "finch@example.com");
}

#[tokio::test]
async fn reused_workspaces_refresh_their_local_identity_on_resume_open_and_prepare() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    assert_local_identity(&path, "Roost", "roost@example.com");

    git(&path, &["config", "--local", "--add", "user.name", "Other"]);
    git(
        &path,
        &["config", "--local", "user.email", "other@example.com"],
    );

    let finch = workspaces_with(&bench, "Finch", "finch@example.com");
    Workspaces::resume(&finch, &bench.place(), &item("first"))
        .await
        .unwrap();
    assert_local_identity(&path, "Finch", "finch@example.com");

    let wren = workspaces_with(&bench, "Wren", "wren@example.com");
    let opened = Workspaces::open(
        &wren,
        &Opening {
            plume: plume("tawny"),
            repo: bench.repo(),
            holding: Some(item("first")),
        },
    )
    .await
    .unwrap();
    assert_eq!(opened, path);
    assert_local_identity(&path, "Wren", "wren@example.com");

    let lark = workspaces_with(&bench, "Lark", "lark@example.com");
    let next = Workspaces::prepare(&lark, &bench.order("second"))
        .await
        .unwrap();
    assert_eq!(next.path, path);
    assert_local_identity(&path, "Lark", "lark@example.com");
}

#[tokio::test]
async fn a_linked_git_config_is_refused_on_reuse() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    let outside = bench.folder.path().join("outside-config");
    fs::write(&outside, "[user]\n\tname = Outside\n").unwrap();
    fs::remove_file(path.join(".git/config")).unwrap();
    symlink(&outside, path.join(".git/config")).unwrap();

    let finch = workspaces_with(&bench, "Finch", "finch@example.com");
    let resumed = Workspaces::resume(&finch, &bench.place(), &item("first")).await;
    assert!(
        matches!(resumed, Err(ResumeError::Damaged(_))),
        "{resumed:?}"
    );

    let opened = Workspaces::open(
        &finch,
        &Opening {
            plume: plume("tawny"),
            repo: bench.repo(),
            holding: Some(item("first")),
        },
    )
    .await;
    assert!(
        matches!(opened, Err(PrepareError::NotSaved(SaveError::Damaged(_)))),
        "{opened:?}"
    );
    assert_eq!(
        fs::read_to_string(&outside).unwrap(),
        "[user]\n\tname = Outside\n"
    );
}

#[tokio::test]
async fn saved_work_committed_during_a_pause_carries_the_configured_identity() {
    let bench = Bench::new();
    let workspaces = workspaces_with(&bench, "Finch", "finch@example.com");
    let path = Workspaces::prepare(&workspaces, &bench.order("first"))
        .await
        .unwrap()
        .path;

    bench.write(&path, "readme", "staged");
    git(&path, &["add", "readme"]);
    bench.write(&path, "readme", "paused");
    bench.write(&path, "draft", "notes");

    let saved = Workspaces::save(&workspaces, &bench.place()).await.unwrap();
    let work = of_kind(saved.leftovers.as_ref().unwrap(), &SavedKind::Work);
    let expected = "Finch <finch@example.com> | Finch <finch@example.com>";
    assert_eq!(
        commit_identities(&bench.mirror(), work.commit.as_str()),
        expected
    );
    let staged = format!("{}~1", work.commit);
    assert_eq!(commit_identities(&bench.mirror(), &staged), expected);

    bench.land("news", "from default");
    let continued = Workspaces::prepare(
        &workspaces,
        &WorkOrder {
            start: StartFrom::Saved(work.branch.clone()),
            ..bench.order("first")
        },
    )
    .await
    .unwrap();
    assert_eq!(
        commit_identities(&continued.path, continued.commit.as_str()),
        expected
    );
}

const CHILD_IDENTITY_FOLDER: &str = "PLUMAGE_TEST_IDENTITY_FOLDER";
const CHILD_IDENTITY_REMOTE: &str = "PLUMAGE_TEST_IDENTITY_REMOTE";
const CHILD_IDENTITY_GLOBAL: &str = "PLUMAGE_TEST_IDENTITY_GLOBAL";

#[tokio::test]
async fn child_identity_check() {
    let Ok(folder) = std::env::var(CHILD_IDENTITY_FOLDER) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let remote = std::env::var(CHILD_IDENTITY_REMOTE).unwrap();
    let global = PathBuf::from(std::env::var(CHILD_IDENTITY_GLOBAL).unwrap());
    let workspaces = GitWorkspaces::new(
        &folder.join("roost"),
        Identity {
            name: "Plumage".to_owned(),
            email: "plumage@localhost".to_owned(),
        },
        LIMITS,
    )
    .unwrap();
    assert_eq!(
        Workspaces::machine_identity(&workspaces).await,
        Some(GitIdentity::parse("Global Person", "global@example.com").unwrap())
    );
    let configured = GitIdentity::parse("Finch", "finch@example.com").unwrap();
    Workspaces::use_identity(&workspaces, &plume("tawny"), &configured);
    let repo = repo_at(&remote);
    let order = order_at(repo.clone(), "first");
    let place = plumage_client_app::Place {
        plume: plume("tawny"),
        repo: repo.name.clone(),
    };
    let prepared = Workspaces::prepare(&workspaces, &order).await.unwrap();
    assert_local_identity(&prepared.path, "Finch", "finch@example.com");

    fs::write(prepared.path.join("committed"), "work").unwrap();
    git(&prepared.path, &["add", "committed"]);
    let commit = commit_without_identity_env(&prepared.path, Some(&global));
    assert_eq!(
        commit_identities(&prepared.path, commit.as_str()),
        "Finch <finch@example.com> | Finch <finch@example.com>"
    );

    fs::write(prepared.path.join("paused"), "draft").unwrap();
    let saved = Workspaces::save(&workspaces, &place).await.unwrap();
    let saved_commit = saved.commit.unwrap();

    Workspaces::resume(&workspaces, &place, &item("first"))
        .await
        .unwrap();
    assert_local_identity(&prepared.path, "Finch", "finch@example.com");

    Workspaces::open(
        &workspaces,
        &Opening {
            plume: plume("tawny"),
            repo,
            holding: Some(item("first")),
        },
    )
    .await
    .unwrap();
    assert_local_identity(&prepared.path, "Finch", "finch@example.com");

    let mirror = fs::read_dir(folder.join("roost/mirrors"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|end| end == "git"))
        .unwrap();
    assert_eq!(
        commit_identities(&mirror, saved_commit.as_str()),
        "Finch <finch@example.com> | Finch <finch@example.com>"
    );
}

#[tokio::test]
async fn global_git_config_is_never_read_for_identity_or_written() {
    let bench = Bench::new();
    let fake_home = bench.folder.path().join("home");
    fs::create_dir(&fake_home).unwrap();
    let global_text = "[user]\n\tname = Global Person\n\temail = global@example.com\n";
    let global_config = bench.folder.path().join("global.gitconfig");
    let home_config = fake_home.join(".gitconfig");
    fs::write(&global_config, global_text).unwrap();
    fs::write(&home_config, global_text).unwrap();

    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "tests::identity::child_identity_check"])
        .env(CHILD_IDENTITY_FOLDER, bench.folder.path())
        .env(CHILD_IDENTITY_REMOTE, bench.remote())
        .env(CHILD_IDENTITY_GLOBAL, &global_config)
        .env("GIT_CONFIG_GLOBAL", &global_config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", &fake_home)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "child_identity_check failed:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::read_to_string(&global_config).unwrap(), global_text);
    assert_eq!(fs::read_to_string(&home_config).unwrap(), global_text);
}

#[tokio::test]
async fn a_plume_told_its_own_identity_commits_with_it_and_others_keep_the_roosts() {
    let bench = Bench::new();
    let workspaces = workspaces_with(&bench, "Finch", "finch@example.com");
    let own = GitIdentity::parse("Wren", "wren@example.com").unwrap();
    Workspaces::use_identity(&workspaces, &plume("tawny"), &own);

    let opened = Workspaces::open(
        &workspaces,
        &Opening {
            plume: plume("tawny"),
            repo: bench.repo(),
            holding: None,
        },
    )
    .await
    .unwrap();
    assert_local_identity(&opened, "Wren", "wren@example.com");
    let other = Workspaces::open(
        &workspaces,
        &Opening {
            plume: plume("snowy"),
            repo: bench.repo(),
            holding: None,
        },
    )
    .await
    .unwrap();
    assert_local_identity(&other, "Finch", "finch@example.com");

    let prepared = Workspaces::prepare(&workspaces, &bench.order("first"))
        .await
        .unwrap();
    bench.write(&prepared.path, "feature", "done");
    let saved = Workspaces::save(&workspaces, &bench.place())
        .await
        .unwrap()
        .commit
        .unwrap();
    assert_eq!(
        commit_identities(&bench.mirror(), saved.as_str()),
        "Wren <wren@example.com> | Wren <wren@example.com>"
    );

    let later = GitIdentity::parse("Kite", "kite@example.com").unwrap();
    Workspaces::use_identity(&workspaces, &plume("tawny"), &later);
    Workspaces::resume(&workspaces, &bench.place(), &item("first"))
        .await
        .unwrap();
    assert_local_identity(&prepared.path, "Kite", "kite@example.com");
}

#[tokio::test]
async fn the_machines_identity_is_what_its_git_settings_say_and_nothing_less() {
    let bench = Bench::new();
    let workspaces = workspaces_with(&bench, "Finch", "finch@example.com");
    let settings = bench.folder.path().join("gitconfig");
    let nowhere = Path::new("/dev/null");
    let git = &workspaces.git;
    let read = async |global: &Path| {
        let env = [
            ("GIT_CONFIG_GLOBAL", global),
            ("GIT_CONFIG_NOSYSTEM", Path::new("1")),
        ];
        git.identity_from_git(&env).await
    };

    assert_eq!(read(nowhere).await, None);
    fs::write(&settings, "[user]\n\tname = Kit Wren\n").unwrap();
    assert_eq!(read(&settings).await, None);
    fs::write(
        &settings,
        "[user]\n\tname = Kit Wren\n\temail = kit@example.com\n",
    )
    .unwrap();
    let found = read(&settings).await.unwrap();
    assert_eq!(
        (found.name.as_str(), found.email.as_str()),
        ("Kit Wren", "kit@example.com")
    );
}
