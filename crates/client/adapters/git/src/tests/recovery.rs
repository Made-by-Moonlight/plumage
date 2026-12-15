use std::fs::{self, Permissions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use plumage_client_app::{
    Leftovers, Opening, Prepared, ReviewOrder, SavedKind, StartFrom, WorkOrder, Workspaces,
};
use plumage_client_testing::workspace_contract::Hands;
use plumage_kernel::{BranchName, CommitId};
use tokio::time::timeout;

use super::bench::{Bench, LIMITS, git, item, of_kind, only, order_at, plume, repo_at, status};
use crate::steps::Steps;
use crate::{GitWorkspaces, Identity};

const SOON: Duration = Duration::from_mins(1);
const MOST_STEPS: usize = 200;

fn stopping_after(bench: &Bench, last: usize) -> (GitWorkspaces, Steps) {
    let steps = Steps::stopping_after(last);
    let mut workspaces = bench.workspaces.clone();
    workspaces.git.steps = steps.clone();
    (workspaces, steps)
}

async fn stopped_at<T>(steps: &Steps, work: impl Future<Output = T>) -> Option<T> {
    let watch = async {
        while !steps.stopped() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    };
    timeout(SOON, async {
        tokio::select! {
            done = work => Some(done),
            () = watch => None,
        }
    })
    .await
    .unwrap()
}

fn check_second(bench: &Bench, prepared: &Prepared) -> Leftovers {
    let left = only(&prepared.leftovers).clone();
    assert_eq!(left.item, item("first"));
    let work = of_kind(&left, &SavedKind::Work);
    assert_eq!(bench.saved_file(work, "draft").as_deref(), Some("precious"));
    assert_eq!(bench.saved_file(work, "done").as_deref(), Some("committed"));
    assert_eq!(
        bench
            .saved_file(of_kind(&left, &SavedKind::Stash), "readme")
            .as_deref(),
        Some("stashed")
    );
    assert_eq!(status(&prepared.path), "");
    assert!(!prepared.path.join("draft").exists());
    assert!(!prepared.path.join("hidden").exists());
    assert_eq!(left.dropped, [PathBuf::from("hidden")]);
    assert_eq!(
        git(&prepared.path, &["branch", "--show-current"]),
        "plumage/second"
    );
    git(&prepared.path, &["fsck", "--strict"]);
    left
}

async fn messy() -> Bench {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "done", "committed");
    bench.commit(&path);
    bench.write(&path, "readme", "stashed");
    git(&path, &["stash"]);
    bench.write(&path, "draft", "precious");
    bench.write(&path, "hidden/.gitignore", "*\n");
    bench
}

#[tokio::test]
async fn cleaning_a_workspace_recovers_from_a_stop_at_any_step() {
    for last in 0..MOST_STEPS {
        let bench = messy().await;
        let (workspaces, steps) = stopping_after(&bench, last);
        let order = bench.order("second");
        let finished = stopped_at(&steps, Workspaces::prepare(&workspaces, &order)).await;
        let finished = finished.map(Result::unwrap);
        let prepared = bench.prepare("second").await;
        check_second(&bench, &prepared);
        if finished.is_some() {
            assert_eq!(finished, Some(prepared));
            assert!(last > 20, "only {last} steps");
            return;
        }
    }
    panic!("it never finished");
}

#[tokio::test]
async fn moving_a_workspace_aside_recovers_from_a_stop_at_any_step() {
    for last in 0..MOST_STEPS {
        let bench = messy().await;
        let path = bench.prepare("first").await.path;
        bench.write(&path, "cloned/inner", "x");
        git(&path.join("cloned"), &["init", "-q"]);
        let (workspaces, steps) = stopping_after(&bench, last);
        let order = bench.order("second");
        let finished = stopped_at(&steps, Workspaces::prepare(&workspaces, &order)).await;
        let prepared = bench.prepare("second").await;
        let kept = only(&prepared.leftovers).kept.clone().unwrap();
        assert_eq!(bench.read(&kept, "cloned/inner").as_deref(), Some("x"));
        assert_eq!(status(&path), "");
        assert!(!path.join("cloned").exists());
        if finished.is_some() {
            return;
        }
    }
    panic!("it never finished");
}

#[tokio::test]
async fn the_first_clone_recovers_from_a_stop_at_any_step() {
    for last in 0..MOST_STEPS {
        let bench = Bench::new();
        let (workspaces, steps) = stopping_after(&bench, last);
        let order = bench.order("first");
        let finished = stopped_at(&steps, Workspaces::prepare(&workspaces, &order)).await;
        let prepared = bench.prepare("first").await;
        assert!(prepared.leftovers.is_empty(), "{prepared:?}");
        assert_eq!(
            bench.read(&prepared.path, "readme").as_deref(),
            Some("hello")
        );
        assert_eq!(status(&prepared.path), "");
        if finished.is_some() {
            return;
        }
    }
    panic!("it never finished");
}

async fn clashing() -> (Bench, BranchName, CommitId) {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "readme", "mine");
    let next = bench.prepare("second").await;
    let saved = of_kind(only(&next.leftovers), &SavedKind::Work).clone();
    bench.land("readme", "theirs");
    (bench, saved.branch, saved.commit)
}

#[tokio::test]
async fn continuing_recovers_from_a_stop_at_any_step() {
    for last in 0..MOST_STEPS {
        let (bench, branch, commit) = clashing().await;
        let order = WorkOrder {
            start: StartFrom::Saved(branch),
            ..bench.order("first")
        };
        let (workspaces, steps) = stopping_after(&bench, last);
        let finished = stopped_at(&steps, Workspaces::prepare(&workspaces, &order)).await;
        let finished = finished.map(Result::unwrap);
        if let Some(prepared) = finished {
            assert_eq!(prepared.conflicts, [PathBuf::from("readme")]);
            return;
        }
        let prepared = Workspaces::prepare(&bench.workspaces, &order)
            .await
            .unwrap();
        assert_eq!(prepared.conflicts, [PathBuf::from("readme")]);
        assert_eq!(prepared.commit, commit);
        assert_eq!(status(&prepared.path), "UU readme");
    }
    panic!("it never finished");
}

#[tokio::test]
async fn publishing_and_deleting_recover_from_a_stop_at_any_step() {
    for last in 0..MOST_STEPS {
        let bench = Bench::new();
        let path = bench.prepare("first").await.path;
        bench.write(&path, "feature", "x");
        let commit = bench.commit(&path).unwrap();
        let (plume, repo, first) = (plume("tawny"), bench.repo(), item("first"));
        let (workspaces, steps) = stopping_after(&bench, last);
        let finished = stopped_at(&steps, async {
            Workspaces::publish(&workspaces, &plume, &repo, &first)
                .await
                .unwrap();
            Workspaces::delete_branch(&workspaces, &repo, &first, &commit)
                .await
                .unwrap();
        })
        .await;
        if finished.is_none() {
            let published = Workspaces::publish(&bench.workspaces, &plume, &repo, &first)
                .await
                .unwrap();
            assert_eq!(published.commit, commit);
            Workspaces::delete_branch(&bench.workspaces, &repo, &first, &commit)
                .await
                .unwrap();
        }
        assert_eq!(bench.on_remote(&repo.name, "plumage/first"), None);
        let next = bench.prepare("second").await;
        assert!(next.leftovers.is_empty(), "{next:?}");
        if finished.is_some() {
            return;
        }
    }
    panic!("it never finished");
}

#[tokio::test]
async fn a_review_recovers_from_a_stop_at_any_step() {
    for last in 0..MOST_STEPS {
        let bench = messy().await;
        let path = bench.folder_of_tawny();
        bench.write(&path, "build/planted", "x");
        let commit = bench.land("news", "x");
        let order = ReviewOrder {
            plume: plume("tawny"),
            repo: bench.repo(),
            item: item("verify"),
            commit: commit.clone(),
        };
        let (workspaces, steps) = stopping_after(&bench, last);
        let finished = stopped_at(&steps, async {
            let review = Workspaces::open_review(&workspaces, &order).await.unwrap();
            bench.write(&review.path, "build/scribble", "x");
            Workspaces::open(&workspaces, &opening(&bench, None))
                .await
                .unwrap();
        })
        .await;
        let review = bench.review("tawny", &commit).await;
        assert_eq!(status(&review.path), "");
        assert!(!review.path.join("build").exists());
        if finished.is_some() {
            return;
        }
        if let [left] = review.leftovers.as_slice() {
            let work = of_kind(left, &SavedKind::Work);
            assert_eq!(bench.saved_file(work, "draft").as_deref(), Some("precious"));
            let dropped = ["build", "hidden"].map(PathBuf::from);
            assert!(dropped.iter().all(|path| left.dropped.contains(path)));
        } else {
            assert!(review.leftovers.is_empty(), "{review:?}");
        }
    }
    panic!("it never finished");
}

fn opening(bench: &Bench, holding: Option<&str>) -> Opening {
    Opening {
        plume: plume("tawny"),
        repo: bench.repo(),
        holding: holding.map(item),
    }
}

#[tokio::test]
async fn opening_recovers_from_a_stop_at_any_step() {
    for last in 0..MOST_STEPS {
        let bench = messy().await;
        let (workspaces, steps) = stopping_after(&bench, last);
        let opening = opening(&bench, None);
        let finished = stopped_at(&steps, Workspaces::open(&workspaces, &opening)).await;
        if finished.is_none() && last % 2 == 0 {
            Workspaces::open(&bench.workspaces, &opening).await.unwrap();
        }
        let prepared = bench.prepare("second").await;
        check_second(&bench, &prepared);
        if finished.is_some() {
            return;
        }
    }
    panic!("it never finished");
}

struct Waiting(Child);

impl Waiting {
    fn inside(folder: &Path) -> Self {
        let child = Command::new("sh")
            .args(["-c", "read go; cat readme news; git status --porcelain"])
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self(child)
    }

    fn sees(mut self) -> String {
        self.0.stdin.take().unwrap().write_all(b"go\n").unwrap();
        String::from_utf8(self.0.wait_with_output().unwrap().stdout).unwrap()
    }
}

#[tokio::test]
async fn a_process_started_before_the_item_is_known_sees_its_files() {
    let bench = messy().await;
    let path = bench.prepare("first").await.path;
    bench.write(&path, "cloned/inner", "x");
    git(&path.join("cloned"), &["init", "-q"]);
    let tip = bench.land("news", "+news");

    let held = Waiting::inside(&path);
    let opened = Workspaces::open(&bench.workspaces, &opening(&bench, None))
        .await
        .unwrap();
    assert_eq!(opened, path);
    assert_eq!(held.sees(), "hello+news");

    let builder = Waiting::inside(&path);
    let prepared = bench.prepare("second").await;
    assert!(only(&prepared.leftovers).kept.is_some());
    bench.write(&path, "extra", "x");
    assert_eq!(builder.sees(), "hello+news?? extra\n");

    let verifier = Waiting::inside(&path);
    bench.review("tawny", &tip).await;
    assert_eq!(verifier.sees(), "hello+news");
}

#[tokio::test]
async fn plumes_preparing_at_once_do_not_disturb_each_other() {
    let bench = Bench::new();
    let names = ["tawny", "snowy", "barn", "eagle"];
    for round in ["one", "two", "three"] {
        let orders = names.map(|name| WorkOrder {
            plume: plume(name),
            ..bench.order(&format!("{name}-{round}"))
        });
        let tasks = orders.map(|order| {
            let workspaces = bench.workspaces.clone();
            tokio::spawn(async move { Workspaces::prepare(&workspaces, &order).await })
        });
        for (task, name) in tasks.into_iter().zip(names) {
            let prepared = task.await.unwrap().unwrap();
            assert_eq!(status(&prepared.path), "");
            if round != "one" {
                let left = only(&prepared.leftovers);
                let work = of_kind(left, &SavedKind::Work);
                assert_eq!(bench.saved_file(work, "draft").as_deref(), Some(name));
            }
            bench.write(&prepared.path, "draft", name);
        }
    }
}

const CHILD_FOLDER: &str = "PLUMAGE_TEST_ROOST_FOLDER";
const CHILD_REMOTE: &str = "PLUMAGE_TEST_ROOST_REMOTE";

fn roost_process(bench: &Bench, remote: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "tests::recovery::child_roost"])
        .env(CHILD_FOLDER, bench.folder.path())
        .env(CHILD_REMOTE, remote)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[tokio::test]
async fn child_roost() {
    let Ok(folder) = std::env::var(CHILD_FOLDER) else {
        return;
    };
    let folder = PathBuf::from(folder);
    let workspaces =
        GitWorkspaces::new(&folder.join("roost"), Identity::default(), LIMITS).unwrap();
    let remote = std::env::var(CHILD_REMOTE).unwrap();
    let order = order_at(repo_at(&remote), "second");
    Workspaces::prepare(&workspaces, &order).await.unwrap();
}

#[tokio::test]
async fn a_killed_roost_recovers_while_its_git_is_still_running() {
    for delay in (0..300).step_by(12) {
        let bench = messy().await;
        let remote = bench.remote();
        let mut child = roost_process(&bench, remote.to_str().unwrap())
            .spawn()
            .unwrap();
        tokio::time::sleep(Duration::from_millis(delay)).await;
        child.kill().unwrap();
        child.wait().unwrap();
        let prepared = bench.prepare("second").await;
        check_second(&bench, &prepared);
    }
}

#[tokio::test]
async fn the_users_git_config_reaches_the_remote_and_changes_nothing_else() {
    let bench = messy().await;
    let trap = bench.folder.path().join("sprung");
    let config = bench.folder.path().join("user.gitconfig");
    let hooks = bench.folder.path().join("hooks");
    for hook in ["post-checkout", "reference-transaction", "pre-push"] {
        let hook = hooks.join(hook);
        bench.write(
            hook.parent().unwrap(),
            hook.file_name().unwrap().to_str().unwrap(),
            &format!("#!/bin/sh\ntouch '{}'\n", trap.display()),
        );
        fs::set_permissions(&hook, Permissions::from_mode(0o755)).unwrap();
    }
    let text = format!(
        "[url \"{}\"]\n\tinsteadOf = shortcut:\n[user]\n\tname = Someone\n[commit]\n\tgpgSign = true\n\
         [gpg]\n\tprogram = false\n[core]\n\thooksPath = {}\n[fetch]\n\tprune = false\n",
        bench.remote().display(),
        hooks.display()
    );
    fs::write(&config, text).unwrap();
    let status = roost_process(&bench, "shortcut:")
        .env("GIT_CONFIG_GLOBAL", &config)
        .env("GIT_DIR", "/nowhere")
        .env("GIT_INDEX_FILE", "/nowhere")
        .status()
        .unwrap();
    assert!(status.success());
    assert!(!trap.exists());
    let prepared = bench.prepare("second").await;
    let left = check_second(&bench, &prepared);
    let work = of_kind(&left, &SavedKind::Work);
    let names = ["log", "-1", "--format=%an %cn", work.commit.as_str()];
    assert_eq!(git(&bench.mirror(), &names), "Plumage Plumage");
}
