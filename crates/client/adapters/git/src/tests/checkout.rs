use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::time::Duration;

use plumage_client_app::{CheckoutOrder, Place, Workspaces};
use plumage_client_testing::workspace_contract::Hands;
use plumage_kernel::CommitId;
use tokio::time::timeout;

use super::bench::{Bench, git, plume, status, subject};
use crate::GitWorkspaces;
use crate::steps::Steps;

fn order(bench: &Bench, commit: &CommitId, keep_ignored: bool) -> CheckoutOrder {
    CheckoutOrder {
        plume: plume("tawny"),
        repo: bench.repo(),
        commit: commit.clone(),
        keep_ignored,
    }
}

async fn open(workspaces: &GitWorkspaces, order: &CheckoutOrder) -> PathBuf {
    Workspaces::open_checkout(workspaces, order).await.unwrap()
}

async fn submitted(bench: &Bench) -> CommitId {
    let work = bench.prepare("first").await.path;
    bench.write(&work, "feature", "committed");
    bench.commit(&work);
    bench.write(&work, "draft", "not committed");
    bench.write(&work, "build/stale", "from the agent");
    let place: Place = bench.place();
    let submitted = Workspaces::save_submitted(&bench.workspaces, &place, Some(&subject()))
        .await
        .unwrap();
    submitted.commit.unwrap()
}

#[tokio::test]
async fn holds_what_was_submitted_and_nothing_the_agent_left() {
    let bench = Bench::new();
    let commit = submitted(&bench).await;
    let checks = open(&bench.workspaces, &order(&bench, &commit, false)).await;
    assert_ne!(checks, bench.folder_of_tawny());
    assert_eq!(git(&checks, &["rev-parse", "HEAD"]), commit.as_str());
    assert_eq!(status(&checks), "");
    assert_eq!(bench.read(&checks, "draft").unwrap(), "not committed");
    assert_eq!(bench.read(&checks, "build/stale"), None);
    git(
        &checks,
        &["merge-base", "--is-ancestor", "origin/main", "HEAD"],
    );
}

#[tokio::test]
async fn a_check_leaves_only_what_it_built_to_the_next_one_and_nothing_to_the_next_submission() {
    let bench = Bench::new();
    let commit = submitted(&bench).await;
    let checks = open(&bench.workspaces, &order(&bench, &commit, false)).await;
    bench.write(&checks, "feature", "formatted by a check");
    bench.write(&checks, "report", "x");
    bench.write(&checks, "build/output", "slow to make");
    let hook = checks.join(".git/hooks/post-index-change");
    bench.write(
        &checks,
        ".git/hooks/post-index-change",
        "#!/bin/sh\ntouch sprung\n",
    );
    fs::set_permissions(&hook, Permissions::from_mode(0o755)).unwrap();
    git(&checks, &["config", "core.hooksPath", ".git/hooks"]);

    let again = open(&bench.workspaces, &order(&bench, &commit, true)).await;
    assert_eq!(again, checks);
    assert_eq!(bench.read(&checks, "feature").unwrap(), "committed");
    assert_eq!(bench.read(&checks, "report"), None);
    assert_eq!(bench.read(&checks, "build/output").unwrap(), "slow to make");
    assert!(!hook.exists() && !checks.join("sprung").exists());

    open(&bench.workspaces, &order(&bench, &commit, false)).await;
    assert_eq!(bench.read(&checks, "build/output"), None);
}

#[tokio::test]
async fn a_folder_swapped_for_a_link_is_not_followed() {
    let bench = Bench::new();
    let commit = submitted(&bench).await;
    let outside = bench.folder.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("precious"), "x").unwrap();
    let checks = open(&bench.workspaces, &order(&bench, &commit, false)).await;
    for keep_ignored in [false, true] {
        fs::remove_dir_all(&checks).unwrap();
        symlink(&outside, &checks).unwrap();
        open(&bench.workspaces, &order(&bench, &commit, keep_ignored)).await;
        assert!(!checks.is_symlink());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
    }
    fs::remove_dir_all(&checks).unwrap();
    symlink(&outside, &checks).unwrap();
    Workspaces::close_checkout(&bench.workspaces, &bench.place())
        .await
        .unwrap();
    assert!(outside.join("precious").exists() && !checks.exists());
}

#[tokio::test]
async fn recovers_from_a_stop_at_any_step() {
    for last in 0..200 {
        let bench = Bench::new();
        let commit = submitted(&bench).await;
        let first = order(&bench, &commit, false);
        let checks = open(&bench.workspaces, &first).await;
        bench.write(&checks, "build/stale", "from the run before");
        let steps = Steps::stopping_after(last);
        let mut workspaces = bench.workspaces.clone();
        workspaces.git.steps = steps.clone();
        let stopped = async {
            while !steps.stopped() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let finished = timeout(Duration::from_mins(1), async {
            tokio::select! {
                _ = open(&workspaces, &first) => true,
                () = stopped => false,
            }
        });
        let finished = finished.await.unwrap();
        open(&bench.workspaces, &first).await;
        assert_eq!(status(&checks), "", "after {last} steps");
        assert_eq!(bench.read(&checks, "feature").unwrap(), "committed");
        assert_eq!(bench.read(&checks, "build/stale"), None);
        let draft = bench.read(&bench.folder_of_tawny(), "draft");
        assert_eq!(draft.unwrap(), "not committed");
        if finished {
            assert!(last > 5, "only {last} steps");
            return;
        }
    }
    panic!("it never finished");
}
