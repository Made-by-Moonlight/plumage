use std::path::PathBuf;

use plumage_client_app::{Mergeability, MergeabilityError, PublishError, Workspaces};
use plumage_client_testing::workspace_contract::Hands;
use plumage_kernel::{BranchName, CommitId};

use super::bench::{Bench, git, item};

async fn submitted(bench: &Bench, file: &str, text: &str) -> CommitId {
    let path = bench.prepare("first").await.path;
    bench.write(&path, file, text);
    Workspaces::save(&bench.workspaces, &bench.place())
        .await
        .unwrap()
        .commit
        .unwrap()
}

#[tokio::test]
async fn the_submitted_commit_is_what_lands_on_the_remote_branch() {
    let bench = Bench::new();
    let commit = submitted(&bench, "feature", "x").await;

    let published =
        Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &commit)
            .await
            .unwrap();

    assert_eq!(published.commit, commit);
    let branch = BranchName::for_item(&item("first"));
    let there = git(
        &bench.remote(),
        &["rev-parse", &format!("refs/heads/{branch}")],
    );
    assert_eq!(there.trim(), commit.as_str());
}

#[tokio::test]
async fn a_later_submission_replaces_the_earlier_one_but_nothing_else() {
    let bench = Bench::new();
    let first = submitted(&bench, "feature", "x").await;
    Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &first)
        .await
        .unwrap();
    let path = bench.folder_of_tawny();
    bench.write(&path, "feature", "y");
    let second = Workspaces::save(&bench.workspaces, &bench.place())
        .await
        .unwrap()
        .commit
        .unwrap();

    Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &second)
        .await
        .unwrap();

    let branch = BranchName::for_item(&item("first"));
    let there = git(
        &bench.remote(),
        &["rev-parse", &format!("refs/heads/{branch}")],
    );
    assert_eq!(there.trim(), second.as_str());

    git(
        &bench.remote(),
        &[
            "update-ref",
            &format!("refs/heads/{branch}"),
            bench.land("other", "z").as_str(),
        ],
    );
    let moved =
        Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &first).await;
    assert!(matches!(moved, Err(PublishError::RemoteMoved)), "{moved:?}");
}

#[tokio::test]
async fn work_that_the_copy_does_not_have_is_not_published() {
    let bench = Bench::new();
    let unknown = CommitId::parse(&"d".repeat(40)).unwrap();

    let refused =
        Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &unknown).await;

    assert!(
        matches!(refused, Err(PublishError::Unavailable(_))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn work_that_merges_is_clean_and_work_that_does_not_names_its_files() {
    let bench = Bench::new();
    let commit = submitted(&bench, "feature", "mine").await;
    Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &commit)
        .await
        .unwrap();

    let clean = Workspaces::mergeability(&bench.workspaces, &bench.repo(), &commit).await;
    assert!(matches!(clean, Ok(Mergeability::Clean)), "{clean:?}");

    bench.land("feature", "theirs");
    let conflicting = Workspaces::mergeability(&bench.workspaces, &bench.repo(), &commit).await;
    assert!(
        matches!(&conflicting, Ok(Mergeability::Conflicts(files)) if *files == [PathBuf::from("feature")]),
        "{conflicting:?}"
    );
}

#[tokio::test]
async fn a_commit_the_copy_does_not_have_has_no_mergeability() {
    let bench = Bench::new();
    submitted(&bench, "feature", "mine").await;
    let unknown = CommitId::parse(&"d".repeat(40)).unwrap();

    let asked = Workspaces::mergeability(&bench.workspaces, &bench.repo(), &unknown).await;

    assert!(
        matches!(&asked, Err(MergeabilityError::UnknownCommit(commit)) if *commit == unknown),
        "{asked:?}"
    );
}

#[tokio::test]
async fn a_commit_names_the_files_it_changes_and_the_rules_it_carries() {
    let bench = Bench::new();
    let commit = submitted(
        &bench,
        "tools/rules.toml",
        "[guarded]\npaths = [\"tools/\"]\n",
    )
    .await;
    Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &commit)
        .await
        .unwrap();

    let changes = Workspaces::changes(&bench.workspaces, &bench.repo(), &commit)
        .await
        .unwrap();

    assert_eq!(changes.files, [PathBuf::from("tools/rules.toml")]);
    assert_eq!(
        changes.rules.as_deref(),
        Some("[guarded]\npaths = [\"tools/\"]")
    );
}

#[tokio::test]
async fn a_repo_without_rules_has_none_and_an_unknown_commit_has_no_changes() {
    let bench = Bench::new();
    let commit = submitted(&bench, "feature", "x").await;
    Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &commit)
        .await
        .unwrap();

    let changes = Workspaces::changes(&bench.workspaces, &bench.repo(), &commit)
        .await
        .unwrap();
    assert_eq!(changes.files, [PathBuf::from("feature")]);
    assert_eq!(changes.rules, None);

    let unknown = CommitId::parse(&"d".repeat(40)).unwrap();
    let asked = Workspaces::changes(&bench.workspaces, &bench.repo(), &unknown).await;
    assert!(
        matches!(&asked, Err(MergeabilityError::UnknownCommit(found)) if *found == unknown),
        "{asked:?}"
    );
}
