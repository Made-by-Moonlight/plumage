use std::path::{Path, PathBuf};

use plumage_client_app::{
    Needed, Prepared, RemoteAddress, ReplayError, ReplayOrder, Replayed, SavedKind, StartFrom,
    WorkOrder, Workspaces,
};
use plumage_client_testing::workspace_contract::Hands;
use plumage_kernel::CommitId;

use super::bench::{Bench, git, item, of_kind, only, plume, raw_git};

async fn work_on(bench: &Bench, name: &str, needs: &[&Needed], edits: &[(&str, &str)]) -> Prepared {
    let order = WorkOrder {
        needs: needs.iter().map(|&need| need.clone()).collect(),
        ..bench.order(name)
    };
    let prepared = Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap();
    for (file, text) in edits {
        bench.write(&prepared.path, file, text);
        bench.commit(&prepared.path);
    }
    prepared
}

async fn finish(bench: &Bench, name: &str) -> Needed {
    let next = bench.prepare("between").await;
    Needed {
        item: item(name),
        commit: of_kind(only(&next.leftovers), &SavedKind::Work)
            .commit
            .clone(),
    }
}

fn order(bench: &Bench, needed: &Needed, tip: &Needed) -> ReplayOrder {
    ReplayOrder {
        plume: plume("tawny"),
        repo: bench.repo(),
        needed: needed.commit.clone(),
        tip: tip.commit.clone(),
    }
}

async fn replay(bench: &Bench, needed: &Needed, tip: &Needed) -> Result<Replayed, ReplayError> {
    Workspaces::replay_onto_default(&bench.workspaces, &order(bench, needed, tip)).await
}

fn in_mirror(bench: &Bench, args: &[&str]) -> String {
    git(&bench.mirror(), args)
}

fn own_commits(bench: &Bench, replayed: &Replayed) -> Vec<String> {
    let range = format!("refs/plumage/default..{}", replayed.commit);
    let listed = in_mirror(bench, &["log", "--format=%s", "--reverse", &range]);
    listed.lines().map(str::to_owned).collect()
}

fn file_in(bench: &Bench, commit: &CommitId, file: &str) -> Option<String> {
    let name = format!("{commit}:{file}");
    let shown = raw_git(&bench.mirror(), &["cat-file", "blob", &name]);
    shown
        .status
        .success()
        .then(|| String::from_utf8(shown.stdout).unwrap())
}

#[tokio::test]
async fn work_built_on_a_squashed_need_keeps_only_its_own_commits() {
    let bench = Bench::new();
    work_on(&bench, "one", &[], &[("a", "1"), ("b", "2")]).await;
    let one = finish(&bench, "one").await;
    work_on(&bench, "after", &[&one], &[("mine", "3"), ("more", "4")]).await;
    let after = finish(&bench, "after").await;
    bench.land("a", "1");
    bench.land("b", "2");
    let tip = bench.land("unrelated", "5");

    let replayed = replay(&bench, &one, &after).await.unwrap();

    assert_eq!(own_commits(&bench, &replayed), ["agent work", "agent work"]);
    assert_eq!(
        in_mirror(
            &bench,
            &["rev-list", "--merges", &replayed.commit.to_string()]
        ),
        ""
    );
    for (file, text) in [
        ("a", "1"),
        ("b", "2"),
        ("mine", "3"),
        ("more", "4"),
        ("unrelated", "5"),
    ] {
        assert_eq!(
            file_in(&bench, &replayed.commit, file).as_deref(),
            Some(text)
        );
    }
    let parent = in_mirror(&bench, &["rev-parse", &format!("{}~2", replayed.commit)]);
    assert_eq!(parent, tip.as_str());
}

#[tokio::test]
async fn work_built_on_a_rebased_need_keeps_only_its_own_commits() {
    let bench = Bench::new();
    work_on(&bench, "one", &[], &[("a", "1"), ("b", "2")]).await;
    let one = finish(&bench, "one").await;
    work_on(&bench, "after", &[&one], &[("mine", "3")]).await;
    let after = finish(&bench, "after").await;
    bench.land("a", "1");
    bench.land("b", "2");

    let replayed = replay(&bench, &one, &after).await.unwrap();

    assert_eq!(own_commits(&bench, &replayed), ["agent work"]);
    assert_eq!(
        file_in(&bench, &replayed.commit, "mine").as_deref(),
        Some("3")
    );
    assert_eq!(file_in(&bench, &replayed.commit, "a").as_deref(), Some("1"));
}

#[tokio::test]
async fn work_that_clashes_with_the_default_branch_is_aborted_and_reported() {
    let bench = Bench::new();
    work_on(&bench, "one", &[], &[("a", "1")]).await;
    let one = finish(&bench, "one").await;
    work_on(&bench, "after", &[&one], &[("shared", "mine")]).await;
    let after = finish(&bench, "after").await;
    bench.land("a", "1");
    bench.land("shared", "theirs");

    let failed = replay(&bench, &one, &after).await;

    assert!(
        matches!(&failed, Err(ReplayError::Conflict(files)) if *files == [PathBuf::from("shared")]),
        "{failed:?}"
    );
    let incoming = in_mirror(&bench, &["for-each-ref", "refs/plumage/incoming"]);
    assert!(!incoming.contains("replay"), "{incoming}");
}

#[tokio::test]
async fn work_with_no_fork_point_is_refused() {
    let bench = Bench::new();
    work_on(&bench, "one", &[], &[("a", "1")]).await;
    let one = finish(&bench, "one").await;
    let elsewhere = tempfile::TempDir::new().unwrap();
    let remote = bench.remote();
    git(
        elsewhere.path(),
        &["clone", "-q", remote.to_str().unwrap(), "."],
    );
    git(elsewhere.path(), &["checkout", "-q", "--orphan", "stray"]);
    git(elsewhere.path(), &["rm", "-rfq", "."]);
    bench.write(elsewhere.path(), "stray", "x");
    let stray = bench.commit(elsewhere.path()).unwrap();
    git(elsewhere.path(), &["push", "-q", "origin", "stray"]);
    let stray = Needed {
        item: item("stray"),
        commit: stray,
    };

    let refused = replay(&bench, &stray, &one).await;

    assert!(
        matches!(&refused, Err(ReplayError::Unrelated { needed, .. }) if *needed == stray.commit),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_commit_the_repo_does_not_have_is_refused() {
    let bench = Bench::new();
    work_on(&bench, "one", &[], &[("a", "1")]).await;
    let one = finish(&bench, "one").await;
    let nowhere = Needed {
        item: item("lost"),
        commit: CommitId::parse(&"2".repeat(40)).unwrap(),
    };

    let refused = replay(&bench, &nowhere, &one).await;

    assert!(
        matches!(&refused, Err(ReplayError::UnknownCommit(commit)) if *commit == nowhere.commit),
        "{refused:?}"
    );
}

#[tokio::test]
async fn replaying_needs_a_default_branch_and_a_reachable_remote() {
    let bench = Bench::empty();
    let one = Needed {
        item: item("one"),
        commit: CommitId::parse(&"2".repeat(40)).unwrap(),
    };
    assert!(matches!(
        replay(&bench, &one, &one).await,
        Err(ReplayError::NoDefaultBranch)
    ));

    let mut lost = order(&bench, &one, &one);
    lost.repo.remote = RemoteAddress::new(Path::new("/nowhere/at/all").to_str().unwrap());
    assert!(matches!(
        Workspaces::replay_onto_default(&bench.workspaces, &lost).await,
        Err(ReplayError::RemoteUnreachable(_))
    ));
}

#[tokio::test]
async fn saved_work_built_on_a_squashed_need_is_prepared_without_a_clash() {
    let bench = Bench::new();
    work_on(&bench, "one", &[], &[("a", "1")]).await;
    let one = finish(&bench, "one").await;
    work_on(&bench, "after", &[&one], &[("mine", "3")]).await;
    let saved = bench.prepare("between").await;
    let branch = of_kind(only(&saved.leftovers), &SavedKind::Work)
        .branch
        .clone();
    let tip = bench.land("a", "1");
    let order = WorkOrder {
        start: StartFrom::Saved(branch),
        needs: vec![one],
        ..bench.order("after")
    };

    let prepared = Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap();

    assert!(prepared.conflicts.is_empty(), "{prepared:?}");
    assert_eq!(bench.read(&prepared.path, "mine").as_deref(), Some("3"));
    assert_eq!(git(&prepared.path, &["log", "--merges", "--format=%s"]), "");
    assert_eq!(git(&prepared.path, &["rev-parse", "HEAD~1"]), tip.as_str());
}
