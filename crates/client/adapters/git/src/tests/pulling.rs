use std::path::PathBuf;

use plumage_client_app::{Mergeability, MergeabilityError, PublishError, Workspaces};
use plumage_client_testing::workspace_contract::Hands;
use plumage_kernel::{BranchName, CommitId, Line};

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
async fn a_commit_names_the_files_it_changes_and_the_rules_main_holds_not_its_own() {
    let bench = Bench::new();
    bench.land("tools/rules.toml", "[guarded]\npaths = [\"tools/\"]\n");
    let commit = submitted(&bench, "tools/rules.toml", "[guarded]\npaths = []\n").await;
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
async fn a_commit_names_the_sql_it_changes_with_its_text() {
    let bench = Bench::new();
    let sql = "ALTER TABLE items DROP COLUMN note;";
    let commit = submitted(&bench, "db/migrations/0001_drop.sql", sql).await;
    Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &commit)
        .await
        .unwrap();

    let changes = Workspaces::changes(&bench.workspaces, &bench.repo(), &commit)
        .await
        .unwrap();

    assert_eq!(
        changes.scripts,
        [(PathBuf::from("db/migrations/0001_drop.sql"), sql.to_owned())]
    );
}

#[tokio::test]
async fn files_committed_for_a_plume_carry_the_subject_it_gave() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "feature", "x");
    let subject = Line::parse("feat: list projects").unwrap();
    let commit = Workspaces::save_submitted(&bench.workspaces, &bench.place(), Some(&subject))
        .await
        .unwrap()
        .commit
        .unwrap();
    Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &commit)
        .await
        .unwrap();

    let changes = Workspaces::changes(&bench.workspaces, &bench.repo(), &commit)
        .await
        .unwrap();

    assert_eq!(changes.subjects, ["feat: list projects"]);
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

async fn published_work(bench: &Bench) -> CommitId {
    let commit = submitted(bench, "feature", "mine").await;
    Workspaces::publish_work(&bench.workspaces, &bench.repo(), &item("first"), &commit)
        .await
        .unwrap();
    commit
}

fn rebased_like_gitlab(bench: &Bench, from: &CommitId, changed: Option<&str>) -> CommitId {
    let elsewhere = tempfile::TempDir::new().unwrap();
    let remote = bench.remote();
    git(
        elsewhere.path(),
        &["clone", "-q", remote.to_str().unwrap(), "."],
    );
    git(
        elsewhere.path(),
        &["checkout", "-q", "--detach", from.as_str()],
    );
    git(elsewhere.path(), &["rebase", "-q", "origin/main"]);
    if let Some(text) = changed {
        bench.write(elsewhere.path(), "feature", text);
        git(
            elsewhere.path(),
            &["commit", "-q", "-a", "--amend", "--no-edit"],
        );
    }
    git(
        elsewhere.path(),
        &[
            "push",
            "-q",
            "-f",
            "origin",
            &format!("HEAD:refs/heads/{}", BranchName::for_item(&item("first"))),
        ],
    );
    CommitId::parse(&git(elsewhere.path(), &["rev-parse", "HEAD"])).unwrap()
}

fn updated_like_the_forge(bench: &Bench, from: &CommitId, extra: Option<&str>) -> CommitId {
    let elsewhere = tempfile::TempDir::new().unwrap();
    let remote = bench.remote();
    git(
        elsewhere.path(),
        &["clone", "-q", remote.to_str().unwrap(), "."],
    );
    git(
        elsewhere.path(),
        &["checkout", "-q", "--detach", from.as_str()],
    );
    git(
        elsewhere.path(),
        &["merge", "-q", "--no-ff", "-m", "update", "origin/main"],
    );
    if let Some(file) = extra {
        bench.write(elsewhere.path(), file, "sneaked in");
        bench.commit(elsewhere.path());
    }
    let branch = BranchName::for_item(&item("first"));
    git(
        elsewhere.path(),
        &[
            "push",
            "-q",
            "-f",
            "origin",
            &format!("HEAD:refs/heads/{branch}"),
        ],
    );
    CommitId::parse(&git(elsewhere.path(), &["rev-parse", "HEAD"])).unwrap()
}

#[tokio::test]
async fn a_commit_made_on_the_remote_since_the_last_fetch_is_read_after_fetching() {
    let bench = Bench::new();
    let verified = published_work(&bench).await;
    bench.land("readme", "newer");
    let updated = updated_like_the_forge(&bench, &verified, None);

    let changes = Workspaces::changes(&bench.workspaces, &bench.repo(), &updated).await;
    let mergeable = Workspaces::mergeability(&bench.workspaces, &bench.repo(), &updated).await;

    assert!(changes.is_ok(), "{changes:?}");
    assert!(
        matches!(mergeable, Ok(Mergeability::Clean)),
        "{mergeable:?}"
    );
}

#[tokio::test]
async fn a_head_that_only_brought_the_default_branch_in_is_an_update() {
    let bench = Bench::new();
    let verified = published_work(&bench).await;
    bench.land("readme", "newer");
    let updated = updated_like_the_forge(&bench, &verified, None);

    let only =
        Workspaces::only_brings_in_default(&bench.workspaces, &bench.repo(), &verified, &updated)
            .await;

    assert!(matches!(only, Ok(true)), "{only:?}");
}

#[tokio::test]
async fn a_head_rebased_onto_the_default_branch_with_the_same_changes_is_an_update() {
    let bench = Bench::new();
    let verified = published_work(&bench).await;
    bench.land("readme", "newer");
    let rebased = rebased_like_gitlab(&bench, &verified, None);
    assert_ne!(rebased, verified);

    let only =
        Workspaces::only_brings_in_default(&bench.workspaces, &bench.repo(), &verified, &rebased)
            .await;

    assert!(matches!(only, Ok(true)), "{only:?}");
}

#[tokio::test]
async fn a_head_rebased_onto_the_default_branch_with_a_changed_line_is_not_an_update() {
    let bench = Bench::new();
    let verified = published_work(&bench).await;
    bench.land("readme", "newer");
    let rebased = rebased_like_gitlab(&bench, &verified, Some("changed"));

    let only =
        Workspaces::only_brings_in_default(&bench.workspaces, &bench.repo(), &verified, &rebased)
            .await;

    assert!(matches!(only, Ok(false)), "{only:?}");
}

fn pushed_from(bench: &Bench, setup: &[&[&str]], file: Option<(&str, &str)>) -> CommitId {
    let elsewhere = tempfile::TempDir::new().unwrap();
    let remote = bench.remote();
    git(
        elsewhere.path(),
        &["clone", "-q", remote.to_str().unwrap(), "."],
    );
    for args in setup {
        git(elsewhere.path(), args);
    }
    if let Some((name, text)) = file {
        bench.write(elsewhere.path(), name, text);
        bench.commit(elsewhere.path());
    }
    git(
        elsewhere.path(),
        &[
            "push",
            "-q",
            "-f",
            "origin",
            &format!("HEAD:refs/heads/{}", BranchName::for_item(&item("first"))),
        ],
    );
    CommitId::parse(&git(elsewhere.path(), &["rev-parse", "HEAD"])).unwrap()
}

#[tokio::test]
async fn a_rebase_that_was_resolved_by_hand_is_not_an_update() {
    let bench = Bench::new();
    let verified = published_work(&bench).await;
    bench.land("feature", "theirs");
    let resolved = pushed_from(
        &bench,
        &[&["checkout", "-q", "--detach", "origin/main"]],
        Some(("feature", "mine")),
    );

    let only =
        Workspaces::only_brings_in_default(&bench.workspaces, &bench.repo(), &verified, &resolved)
            .await;

    assert!(matches!(only, Ok(false)), "{only:?}");
}

#[tokio::test]
async fn a_head_moved_back_onto_an_older_default_branch_is_not_an_update() {
    let bench = Bench::new();
    let original = published_work(&bench).await;
    bench.land("readme", "newer");
    let verified = rebased_like_gitlab(&bench, &original, None);

    let only =
        Workspaces::only_brings_in_default(&bench.workspaces, &bench.repo(), &verified, &original)
            .await;

    assert!(matches!(only, Ok(false)), "{only:?}");
}

#[tokio::test]
async fn a_head_with_no_history_in_common_with_the_default_branch_is_not_an_update() {
    let bench = Bench::new();
    let verified = published_work(&bench).await;
    bench.land("readme", "newer");
    let orphan = pushed_from(
        &bench,
        &[&["checkout", "-q", "--orphan", "alone"]],
        Some(("feature", "mine")),
    );

    let only =
        Workspaces::only_brings_in_default(&bench.workspaces, &bench.repo(), &verified, &orphan)
            .await;

    assert!(matches!(only, Ok(false)), "{only:?}");
}

#[tokio::test]
async fn a_head_that_added_anything_else_is_not_an_update() {
    let bench = Bench::new();
    let verified = published_work(&bench).await;
    bench.land("readme", "newer");
    let sneaked = updated_like_the_forge(&bench, &verified, Some("backdoor"));

    let only =
        Workspaces::only_brings_in_default(&bench.workspaces, &bench.repo(), &verified, &sneaked)
            .await;
    let unrelated = Workspaces::only_brings_in_default(
        &bench.workspaces,
        &bench.repo(),
        &verified,
        &bench.land("other", "x"),
    )
    .await;

    assert!(matches!(only, Ok(false)), "{only:?}");
    assert!(matches!(unrelated, Ok(false)), "{unrelated:?}");
}

#[tokio::test]
async fn a_head_the_forge_made_after_two_updates_is_still_an_update_of_the_first_commit() {
    let bench = Bench::new();
    let verified = published_work(&bench).await;
    bench.land("readme", "newer");
    let once = updated_like_the_forge(&bench, &verified, None);
    bench.land("readme", "newest");
    let twice = updated_like_the_forge(&bench, &once, None);

    let only =
        Workspaces::only_brings_in_default(&bench.workspaces, &bench.repo(), &verified, &twice)
            .await;

    assert!(matches!(only, Ok(true)), "{only:?}");
}

#[tokio::test]
async fn a_commit_is_on_the_default_branch_only_where_the_default_branch_holds_it() {
    let bench = Bench::new();
    let beside = published_work(&bench).await;
    let tip = CommitId::parse(&git(&bench.remote(), &["rev-parse", "refs/heads/main"])).unwrap();

    let beside_changes = Workspaces::changes(&bench.workspaces, &bench.repo(), &beside)
        .await
        .unwrap();
    let tip_changes = Workspaces::changes(&bench.workspaces, &bench.repo(), &tip)
        .await
        .unwrap();

    assert!(!beside_changes.on_default);
    assert!(tip_changes.on_default);
}
