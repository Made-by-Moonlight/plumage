use std::fs;
use std::path::Path;

use plumage_client_app::{
    CheckoutOrder, PrepareError, SaveError, SavedKind, SharedCopy, StartFrom, UnsavedWork,
    Workspaces,
};
use plumage_client_testing::workspace_contract::Hands;

use super::bench::{Bench, git, item, of_kind, only, raw_git, status, subject};

#[tokio::test]
async fn staged_changed_and_untracked_files_are_all_saved() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "readme", "staged");
    git(&path, &["add", "readme"]);
    bench.write(&path, "readme", "changed after staging");
    bench.write(&path, "new dir/new\nfile", "untracked");
    bench.write(&path, "build/output", "cache");

    let next = bench.prepare("second").await;
    let left = only(&next.leftovers);
    assert_eq!(left.item, item("first"));
    assert_eq!(left.dropped.len(), 0);
    let work = of_kind(left, &SavedKind::Work);
    assert!(
        work.branch
            .as_str()
            .starts_with("plumage-saved/first/tawny-")
    );
    let file = |name: &str| bench.saved_file(work, name);
    assert_eq!(file("readme").as_deref(), Some("changed after staging"));
    assert_eq!(file("new dir/new\nfile").as_deref(), Some("untracked"));
    assert_eq!(file("build/output"), None);
    let staged = format!("{}~1:readme", work.branch);
    assert_eq!(git(&bench.mirror(), &["show", &staged]), "staged");
    let author = git(
        &bench.mirror(),
        &["log", "-1", "--format=%an <%ae>", work.commit.as_str()],
    );
    assert_eq!(author, "Roost <roost@example.com>");

    assert_eq!(status(&path), "");
    assert_eq!(bench.read(&path, "readme").as_deref(), Some("hello"));
    assert!(!path.join("new dir").exists());
    assert_eq!(bench.read(&path, "build/output").as_deref(), Some("cache"));
    assert_eq!(git(&path, &["branch"]), "* plumage/second");
}

#[tokio::test]
async fn changes_hidden_from_git_are_still_found() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    git(&path, &["update-index", "--assume-unchanged", "readme"]);
    git(&path, &["update-index", "--skip-worktree", ".gitignore"]);
    bench.write(&path, "readme", "quiet change");
    bench.write(&path, ".gitignore", "build/\nnotes\n");
    bench.write(&path, "secret", "excluded");
    bench.write(&path, ".git/info/exclude", "secret\n");
    assert_eq!(status(&path), "");

    let next = bench.prepare("second").await;
    let work = of_kind(only(&next.leftovers), &SavedKind::Work);
    assert_eq!(
        bench.saved_file(work, "readme").as_deref(),
        Some("quiet change")
    );
    assert_eq!(
        bench.saved_file(work, "secret").as_deref(),
        Some("excluded")
    );
    assert_eq!(bench.read(&path, "readme").as_deref(), Some("hello"));
}

#[tokio::test]
async fn every_commit_that_exists_nowhere_else_is_saved() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    for text in ["stash one", "stash two"] {
        bench.write(&path, "readme", text);
        git(&path, &["stash"]);
    }
    git(&path, &["checkout", "-q", "-b", "side"]);
    bench.write(&path, "side", "branch");
    let side = bench.commit(&path).unwrap();
    git(&path, &["checkout", "-q", "--detach"]);
    bench.write(&path, "lost", "detached");
    let detached = bench.commit(&path).unwrap();
    git(&path, &["checkout", "-q", "-b", "tip", "plumage/first"]);
    git(&path, &["tag", "keep-me", detached.as_str()]);

    let next = bench.prepare("second").await;
    let left = only(&next.leftovers);
    let stashes: Vec<_> = left
        .saved
        .iter()
        .filter(|saved| saved.kind == SavedKind::Stash)
        .map(|saved| bench.saved_file(saved, "readme").unwrap())
        .collect();
    assert_eq!(stashes.len(), 2);
    assert!(stashes.contains(&"stash one".to_owned()));
    let branch = of_kind(left, &SavedKind::Ref("refs/heads/side".to_owned()));
    assert_eq!(branch.commit, side);
    let tag = of_kind(left, &SavedKind::Ref("refs/tags/keep-me".to_owned()));
    assert_eq!(tag.commit, detached);
    assert_eq!(git(&path, &["tag"]), "");
    assert_eq!(git(&path, &["stash", "list"]), "");
}

#[tokio::test]
async fn a_half_finished_merge_is_kept_on_resume_and_saved_before_cleaning() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    git(&path, &["checkout", "-q", "-b", "side"]);
    bench.write(&path, "readme", "theirs");
    let theirs = bench.commit(&path).unwrap();
    git(&path, &["checkout", "-q", "plumage/first"]);
    git(&path, &["branch", "-q", "-D", "side"]);
    bench.write(&path, "readme", "ours");
    bench.commit(&path);
    assert!(!raw_git(&path, &["merge", theirs.as_str()]).status.success());
    bench.write(&path, ".git/index.lock", "");
    bench.write(&path, ".git/refs/heads/plumage/first.lock", "");

    let resumed = Workspaces::resume(&bench.workspaces, &bench.place(), &item("first"))
        .await
        .unwrap();
    assert_eq!(
        resumed.removed_locks,
        [".git/index.lock", ".git/refs/heads/plumage/first.lock"].map(|lock| path.join(lock))
    );
    assert_eq!(status(&path), "UU readme");
    assert!(path.join(".git/MERGE_HEAD").exists());

    let next = bench.prepare("second").await;
    let left = only(&next.leftovers);
    let work = bench
        .saved_file(of_kind(left, &SavedKind::Work), "readme")
        .unwrap();
    assert!(work.contains("ours") && work.contains("theirs"), "{work}");
    assert_eq!(of_kind(left, &SavedKind::Unfinished).commit, theirs);
    assert!(!path.join(".git/MERGE_HEAD").exists());
    assert_eq!(status(&path), "");
}

#[tokio::test]
async fn a_half_finished_rebase_is_saved() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "readme", "mine");
    let mine = bench.commit(&path).unwrap();
    git(&path, &["checkout", "-q", "-b", "base", "HEAD~1"]);
    bench.write(&path, "readme", "base");
    bench.commit(&path);
    git(&path, &["checkout", "-q", "plumage/first"]);
    assert!(!raw_git(&path, &["rebase", "base"]).status.success());

    let next = bench.prepare("second").await;
    let left = only(&next.leftovers);
    assert!(left.saved.iter().any(|saved| saved.commit == mine));
    let work = bench.saved_file(of_kind(left, &SavedKind::Work), "readme");
    assert!(work.unwrap().contains("<<<<<<<"));
}

#[tokio::test]
async fn files_survive_when_the_git_folder_is_gone() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "draft", "still here");
    fs::remove_dir_all(path.join(".git")).unwrap();
    let next = bench.prepare("second").await;
    let work = of_kind(only(&next.leftovers), &SavedKind::Work);
    assert_eq!(
        bench.saved_file(work, "draft").as_deref(),
        Some("still here")
    );
}

#[tokio::test]
async fn a_workspace_that_cannot_be_saved_is_not_cleaned() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "draft", "precious");
    let index = fs::read(path.join(".git/index")).unwrap();
    fs::write(path.join(".git/index"), "garbage").unwrap();
    for _ in 0..2 {
        assert!(matches!(
            bench.try_prepare("second").await,
            Err(PrepareError::NotSaved(SaveError::Damaged(_)))
        ));
        assert_eq!(bench.read(&path, "draft").as_deref(), Some("precious"));
    }
    fs::write(path.join(".git/index"), index).unwrap();
    let next = bench.prepare("second").await;
    assert_eq!(only(&next.leftovers).item, item("first"));
}

#[tokio::test]
async fn a_damaged_object_stops_the_cleaning() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "draft", "precious");
    let commit = bench.commit(&path).unwrap();
    let (folder, file) = commit.as_str().split_at(2);
    fs::remove_file(path.join(".git/objects").join(folder).join(file)).unwrap();
    assert!(matches!(
        bench.try_prepare("second").await,
        Err(PrepareError::NotSaved(SaveError::Damaged(_)))
    ));
    assert_eq!(bench.read(&path, "draft").as_deref(), Some("precious"));
}

#[tokio::test]
async fn other_repos_in_a_workspace_are_moved_out_whole() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    for name in ["empty", "cloned", "build/ignored"] {
        bench.write(&path, &format!("{name}/inner"), name);
        git(&path.join(name), &["init", "-q"]);
    }
    bench.commit(&path.join("cloned"));
    bench.write(&path, "draft", "outer");

    let place = bench.place();
    let saved = Workspaces::save(&bench.workspaces, &place)
        .await
        .unwrap()
        .leftovers
        .unwrap();
    assert_eq!(saved.kept, Some(path.clone()));

    let next = bench.prepare("second").await;
    let left = only(&next.leftovers);
    let work = of_kind(left, &SavedKind::Work);
    assert_eq!(bench.saved_file(work, "draft").as_deref(), Some("outer"));
    let kept = left.kept.clone().unwrap();
    assert_eq!(bench.read(&kept, "cloned/inner").as_deref(), Some("cloned"));
    assert!(kept.join("empty/.git").is_dir());
    assert!(!path.join("cloned").exists());
    assert_eq!(status(&path), "");
}

#[tokio::test]
async fn repos_in_ignored_folders_stay_there() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "build/dep/inner", "x");
    git(&path.join("build/dep"), &["init", "-q"]);
    let next = bench.prepare("second").await;
    assert!(next.leftovers.is_empty(), "{next:?}");
    assert!(path.join("build/dep/.git").is_dir());
}

#[tokio::test]
async fn files_only_the_old_item_ignored_are_dropped_and_named() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, ".gitignore", "build/\nscratch/\n");
    bench.commit(&path);
    bench.write(&path, "scratch/a", "x");
    bench.write(&path, "notes/.gitignore", "*\n");
    bench.write(&path, "notes/plan", "x");
    bench.write(&path, "mixed/build/cache", "x");
    bench.write(&path, "mixed/draft", "x");

    let next = bench.prepare("second").await;
    let left = only(&next.leftovers);
    assert_eq!(left.dropped, [Path::new("notes"), Path::new("scratch")]);
    let work = of_kind(left, &SavedKind::Work);
    assert_eq!(bench.saved_file(work, "mixed/draft").as_deref(), Some("x"));
    assert_eq!(bench.saved_file(work, "notes/plan"), None);
    assert!(!path.join("scratch").exists());
    assert!(!path.join("notes").exists());
    assert!(!path.join("mixed/draft").exists());
    assert!(path.join("mixed/build/cache").exists());
    assert_eq!(status(&path), "");
}

#[tokio::test]
async fn unchanged_files_are_not_rewritten() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    let before = fs::metadata(path.join("readme")).unwrap();
    bench.write(&path, "draft", "x");
    bench.prepare("second").await;
    let after = fs::metadata(path.join("readme")).unwrap();
    assert_eq!(before.modified().unwrap(), after.modified().unwrap());
}

#[tokio::test]
async fn saved_work_from_another_plume_can_be_continued() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "draft", "x");
    let next = bench.prepare("second").await;
    let branch = of_kind(only(&next.leftovers), &SavedKind::Work)
        .branch
        .clone();
    let mut order = bench.order("first");
    order.plume = super::bench::plume("snowy");
    order.start = StartFrom::Saved(branch);
    let other = Workspaces::prepare(&bench.workspaces, &order)
        .await
        .unwrap();
    assert_ne!(other.path, path);
    assert_eq!(bench.read(&other.path, "draft").as_deref(), Some("x"));
}

#[tokio::test]
async fn an_ignored_file_the_next_item_tracks_is_named() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, ".gitignore", "build/\nsettings\n");
    bench.write(&path, "settings", "mine");
    bench.land("settings", "shared");
    let next = bench.prepare("second").await;
    assert_eq!(only(&next.leftovers).dropped, [Path::new("settings")]);
    assert_eq!(bench.read(&path, "settings").as_deref(), Some("shared"));
}

#[tokio::test]
async fn every_kind_of_open_merge_is_told_until_it_is_over() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    let is_open = async || {
        let saved = Workspaces::save(&bench.workspaces, &bench.place()).await;
        saved.unwrap().merge_open
    };
    git(&path, &["branch", "theirs"]);
    bench.write(&path, "readme", "ours");
    bench.commit(&path);
    git(&path, &["switch", "theirs"]);
    bench.write(&path, "readme", "theirs");
    bench.commit(&path);
    assert!(!is_open().await);

    for (begin, abort) in [
        (["merge", "@{-1}"], ["merge", "--abort"]),
        (["rebase", "@{-1}"], ["rebase", "--abort"]),
        (["cherry-pick", "@{-1}"], ["cherry-pick", "--abort"]),
    ] {
        assert!(!raw_git(&path, &begin).status.success(), "{begin:?}");
        assert!(is_open().await, "{begin:?}");
        git(&path, &abort);
        assert!(!is_open().await, "{abort:?}");
    }

    bench.write(&path, "readme", "put aside");
    git(&path, &["stash"]);
    bench.write(&path, "readme", "moved on");
    bench.commit(&path);
    assert!(!raw_git(&path, &["stash", "pop"]).status.success());
    assert!(is_open().await, "a stash that clashed");
    git(&path, &["add", "readme"]);
    assert!(!is_open().await);
}

#[tokio::test]
async fn submitted_uncommitted_work_is_named_as_submitted_and_not_saved_on_a_saved_branch() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "readme", "staged");
    git(&path, &["add", "readme"]);
    bench.write(&path, "readme", "final");
    bench.write(&path, "new_file", "from codex");
    bench.write(&path, "build/output", "cache");

    let submitted = Workspaces::save_submitted(&bench.workspaces, &bench.place(), Some(&subject()))
        .await
        .unwrap();
    assert!(!submitted.merge_open);
    let commit = submitted.commit.unwrap();

    let message = git(
        &bench.mirror(),
        &["log", "-1", "--format=%B", commit.as_str()],
    );
    assert!(message.starts_with("feat: hand it in"), "{message}");
    assert!(!message.contains("Unfinished work"), "{message}");
    assert!(!message.contains("Staged work"), "{message}");
    assert_eq!(
        git(&bench.mirror(), &["show", &format!("{commit}:readme")]),
        "final"
    );
    assert_eq!(
        git(&bench.mirror(), &["show", &format!("{commit}:new_file")]),
        "from codex"
    );
    assert_eq!(
        git(
            &bench.mirror(),
            &["log", "-1", "--format=%an <%ae>", commit.as_str()],
        ),
        "Roost <roost@example.com>"
    );
    assert_eq!(git(&bench.mirror(), &["branch"]), "");

    let checkout = Workspaces::open_checkout(
        &bench.workspaces,
        &CheckoutOrder {
            plume: super::bench::plume("tawny"),
            repo: bench.repo(),
            commit: commit.clone(),
            keep_ignored: false,
        },
    )
    .await
    .unwrap();
    assert_eq!(bench.read(&checkout, "readme").as_deref(), Some("final"));
    assert_eq!(
        bench.read(&checkout, "new_file").as_deref(),
        Some("from codex")
    );
    assert_eq!(bench.read(&checkout, "build/output"), None);

    let review = bench.review("snowy", &commit).await;
    assert_eq!(bench.read(&review.path, "readme").as_deref(), Some("final"));

    let packed = Workspaces::pack_up(&bench.workspaces, &bench.place(), None)
        .await
        .unwrap();
    assert!(packed.is_empty(), "{packed:?}");
    assert_eq!(git(&bench.mirror(), &["branch"]), "");

    Workspaces::discard(&bench.workspaces, &bench.place(), UnsavedWork::Keep)
        .await
        .unwrap();
    let snowy = plumage_client_app::Place {
        plume: super::bench::plume("snowy"),
        repo: bench.repo().name,
    };
    Workspaces::discard(&bench.workspaces, &snowy, UnsavedWork::Keep)
        .await
        .unwrap();
    assert_eq!(
        Workspaces::discard_copy(&bench.workspaces, &bench.repo().name)
            .await
            .unwrap(),
        SharedCopy::HoldsSavedWork(bench.mirror())
    );
    git(
        &bench.mirror(),
        &[
            "push",
            "-q",
            bench.remote().to_str().unwrap(),
            &format!("{commit}:refs/heads/landed"),
        ],
    );
    bench.prepare("after-land").await;
    Workspaces::pack_up(&bench.workspaces, &bench.place(), None)
        .await
        .unwrap();
    Workspaces::discard(&bench.workspaces, &bench.place(), UnsavedWork::Keep)
        .await
        .unwrap();
    assert_eq!(
        Workspaces::discard_copy(&bench.workspaces, &bench.repo().name)
            .await
            .unwrap(),
        SharedCopy::Deleted
    );
}

#[tokio::test]
async fn work_edited_after_submit_or_packed_while_still_held_is_saved_as_unfinished() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "draft", "one");
    let commit = Workspaces::save_submitted(&bench.workspaces, &bench.place(), Some(&subject()))
        .await
        .unwrap()
        .commit
        .unwrap();
    assert_eq!(git(&bench.mirror(), &["branch"]), "");

    let held = item("first");
    let packed = Workspaces::pack_up(&bench.workspaces, &bench.place(), Some(&held))
        .await
        .unwrap();
    let work = of_kind(only(&packed), &SavedKind::Work);
    assert_eq!(work.commit, commit);
    assert!(
        work.branch
            .as_str()
            .starts_with("plumage-saved/first/tawny-")
    );

    let bench = Bench::new();
    let path = bench.prepare("second").await.path;
    bench.write(&path, "draft", "submitted");
    Workspaces::save_submitted(&bench.workspaces, &bench.place(), Some(&subject()))
        .await
        .unwrap();
    bench.write(&path, "late", "after submit");
    let packed = Workspaces::pack_up(&bench.workspaces, &bench.place(), None)
        .await
        .unwrap();
    let work = of_kind(only(&packed), &SavedKind::Work);
    assert_eq!(
        bench.saved_file(work, "late").as_deref(),
        Some("after submit")
    );
}

#[tokio::test]
async fn files_nobody_committed_are_named_and_nothing_is_captured_without_a_subject() {
    let bench = Bench::new();
    let path = bench.prepare("first").await.path;
    bench.write(&path, "feature", "done");
    let own = bench.commit(&path);
    bench.write(&path, "readme", "rewritten by a tool");
    git(&path, &["add", "readme"]);
    bench.write(&path, "art/new file", "made by a tool");
    bench.write(&path, "build/output", "cache");
    let refs = || git(&bench.mirror(), &["for-each-ref"]);
    let before = refs();

    let refused = Workspaces::save_submitted(&bench.workspaces, &bench.place(), None)
        .await
        .unwrap();

    assert_eq!(refused.commit, None);
    assert!(!refused.merge_open);
    assert_eq!(refused.uncommitted, ["art/new file", "readme"]);
    assert_eq!(refs(), before);

    git(
        &path,
        &[
            "restore",
            "--source=HEAD",
            "--staged",
            "--worktree",
            "readme",
        ],
    );
    fs::remove_dir_all(path.join("art")).unwrap();
    let handed_in = Workspaces::save_submitted(&bench.workspaces, &bench.place(), None)
        .await
        .unwrap();
    assert_eq!(handed_in.commit, own);
    assert_eq!(handed_in.uncommitted.len(), 0);
}
