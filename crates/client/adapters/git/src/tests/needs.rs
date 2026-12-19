use std::path::PathBuf;
use std::time::Duration;

use plumage_client_app::{Needed, Prepared, SavedKind, StartFrom, WorkOrder, Workspaces};
use plumage_client_testing::workspace_contract::Hands;
use tokio::time::timeout;

use super::bench::{Bench, LIMITS, git, item, of_kind, only, status};
use crate::steps::Steps;
use crate::{GitWorkspaces, Identity};

const SOON: Duration = Duration::from_mins(1);
const MOST_STEPS: usize = 200;

async fn finished(bench: &Bench, name: &str, file: &str, text: &str) -> Needed {
    let path = bench.prepare(name).await.path;
    bench.write(&path, file, text);
    bench.commit(&path);
    let next = bench.prepare("between").await;
    Needed {
        item: item(name),
        commit: of_kind(only(&next.leftovers), &SavedKind::Work)
            .commit
            .clone(),
    }
}

fn needing(bench: &Bench, name: &str, needs: &[&Needed]) -> WorkOrder {
    WorkOrder {
        needs: needs.iter().map(|&need| need.clone()).collect(),
        ..bench.order(name)
    }
}

async fn prepare(workspaces: &GitWorkspaces, order: &WorkOrder) -> Prepared {
    Workspaces::prepare(workspaces, order).await.unwrap()
}

fn merges_of(prepared: &Prepared) -> String {
    git(&prepared.path, &["log", "--merges", "--format=%s"])
}

#[tokio::test]
async fn needed_work_that_is_not_in_the_default_branch_is_merged_in_by_name() {
    let bench = Bench::new();
    let one = finished(&bench, "one", "one", "1").await;
    let two = finished(&bench, "two", "two", "2").await;
    let prepared = prepare(&bench.workspaces, &needing(&bench, "joined", &[&one, &two])).await;
    assert_eq!(bench.read(&prepared.path, "one").as_deref(), Some("1"));
    assert_eq!(bench.read(&prepared.path, "two").as_deref(), Some("2"));
    assert_eq!(merges_of(&prepared), "Bring in the finished work of two");
    assert_eq!(status(&prepared.path), "");
    git(&prepared.path, &["fsck", "--strict"]);
}

#[tokio::test]
async fn needed_work_the_default_branch_already_has_is_not_applied_twice() {
    let bench = Bench::new();
    let one = finished(&bench, "one", "one", "1").await;
    let squashed = bench.land("one", "1");
    let prepared = prepare(&bench.workspaces, &needing(&bench, "after", &[&one])).await;
    assert_eq!(prepared.commit, squashed);
    assert_eq!(merges_of(&prepared), "");
}

#[tokio::test]
async fn the_rest_of_the_needed_work_can_be_merged_once_a_clash_is_resolved() {
    let bench = Bench::new();
    let ours = finished(&bench, "ours", "shared", "ours").await;
    let theirs = finished(&bench, "theirs", "shared", "theirs").await;
    let later = finished(&bench, "later", "later", "5").await;
    let order = needing(&bench, "joined", &[&ours, &theirs, &later]);
    let prepared = prepare(&bench.workspaces, &order).await;
    assert_eq!(prepared.conflicts, [PathBuf::from("shared")]);
    assert_eq!(prepared.unmerged, std::slice::from_ref(&later));
    assert_eq!(status(&prepared.path), "AA shared");
    bench.write(&prepared.path, "shared", "both");
    bench.commit(&prepared.path);
    git(&prepared.path, &["merge", "-q", later.commit.as_str()]);
    assert_eq!(bench.read(&prepared.path, "later").as_deref(), Some("5"));
}

#[tokio::test]
async fn preparing_with_needed_work_recovers_from_a_stop_at_any_step_and_a_restart() {
    for last in 0..MOST_STEPS {
        let bench = Bench::new();
        let path = bench.prepare("joined").await.path;
        bench.write(&path, "mine", "4");
        let next = bench.prepare("between").await;
        let saved = of_kind(only(&next.leftovers), &SavedKind::Work).clone();
        let ours = finished(&bench, "ours", "shared", "ours").await;
        let theirs = finished(&bench, "theirs", "shared", "theirs").await;
        let later = finished(&bench, "later", "later", "5").await;
        bench.land("landed", "3");
        let order = WorkOrder {
            start: StartFrom::Saved(saved.branch),
            ..needing(&bench, "joined", &[&ours, &theirs, &later])
        };

        let mut stopping = bench.workspaces.clone();
        let steps = Steps::stopping_after(last);
        stopping.git.steps = steps.clone();
        let watch = async {
            while !steps.stopped() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let finished = timeout(SOON, async {
            tokio::select! {
                done = Workspaces::prepare(&stopping, &order) => Some(done.unwrap()),
                () = watch => None,
            }
        })
        .await
        .unwrap();
        drop(stopping);

        let restarted = GitWorkspaces::new(
            &bench.folder.path().join("roost"),
            Identity::default(),
            LIMITS,
        )
        .unwrap();
        let prepared = prepare(&restarted, &order).await;
        assert_eq!(prepared.conflicts, [PathBuf::from("shared")]);
        assert_eq!(prepared.unmerged, std::slice::from_ref(&later));
        assert_eq!(status(&prepared.path), "AA shared");
        for (file, text) in [("mine", "4"), ("landed", "3")] {
            assert_eq!(bench.read(&prepared.path, file).as_deref(), Some(text));
        }
        assert_eq!(
            merges_of(&prepared),
            "Bring in the finished work of ours\nBring in the latest default branch"
        );
        if let Some(earlier) = finished {
            assert_eq!(earlier.conflicts, prepared.conflicts);
            return;
        }
    }
    panic!("it never finished");
}
