use std::path::Path;
use std::process::Command;

use crate::{GitBrain, GitBrainPlace};
use plumage_backend_app::{BrainStore, BrainStoreError, Freshness};
use plumage_backend_testing::FixedClock;
use plumage_backend_testing::brain_store_contract::{self, edit, entry, name};
use plumage_kernel::UnixMillis;

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=seed",
            "-c",
            "user.email=seed@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

struct Wiki {
    root: tempfile::TempDir,
}

impl Wiki {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let remote = root.path().join("remote.git");
        git(root.path(), &["init", "--bare", "-b", "main", "remote.git"]);
        let seed = root.path().join("seed");
        git(root.path(), &["clone", remote.to_str().unwrap(), "seed"]);
        std::fs::write(seed.join("Home.md"), "# Brain").unwrap();
        git(&seed, &["add", "."]);
        git(&seed, &["commit", "-m", "Start the wiki"]);
        git(&seed, &["push", "origin", "HEAD:refs/heads/main"]);
        Self { root }
    }

    fn remote(&self) -> std::path::PathBuf {
        self.root.path().join("remote.git")
    }

    fn roost(&self, which: &str, at: i64) -> (GitBrain<FixedClock>, std::path::PathBuf) {
        let dir = self.root.path().join(which);
        let place = GitBrainPlace {
            dir: dir.clone(),
            remote: self.remote().to_string_lossy().into_owned(),
            branch: "main".to_owned(),
        };
        (
            GitBrain::new(place, FixedClock::at(UnixMillis::new(at))),
            dir,
        )
    }
}

#[tokio::test]
async fn keeps_the_brain_store_contract() {
    let wiki = Wiki::new();
    let (store, _) = wiki.roost("one", 1_000);
    assert_eq!(brain_store_contract::run(&store).await, Ok(()));
}

#[tokio::test]
async fn a_change_is_a_commit_naming_the_plume_item_and_model_with_a_readable_page() {
    let wiki = Wiki::new();
    let (store, _) = wiki.roost("one", 1_000);
    let page = name("tokens-rotate").unwrap();
    store
        .write(&edit(&page, None, entry("Tokens rotate weekly.").unwrap()).unwrap())
        .await
        .unwrap();
    let log = git(&wiki.remote(), &["log", "-1", "--format=%an%n%B"]);
    assert!(log.starts_with("wren\nWrite tokens-rotate\n"), "{log}");
    assert!(log.contains("Plume: wren") && log.contains("Item: brain-store"));
    assert!(log.contains("Model: claude-sonnet-5-5"));
    let file = git(&wiki.remote(), &["show", "main:tokens-rotate.md"]);
    assert!(file.starts_with("---\nkind: decision\n"));
    assert!(file.contains("\nTokens rotate weekly.\n"));
}

#[tokio::test]
async fn two_roosts_sharing_a_brain_rebase_and_reconcile_each_others_edits() {
    let wiki = Wiki::new();
    let (first, _) = wiki.roost("one", 1_000);
    let (second, _) = wiki.roost("two", 1_000);
    let page = name("shared").unwrap();
    let base = entry("Tokens rotate.").unwrap();
    first
        .write(&edit(&page, None, base.clone()).unwrap())
        .await
        .unwrap();
    second.sync().await.unwrap();
    let mut tagged = base.clone();
    tagged.tags.push(plumage_kernel::Tag::parse("ui").unwrap());
    first
        .write(&edit(&page, Some(&base), tagged).unwrap())
        .await
        .unwrap();
    let written = second
        .write(&edit(&page, Some(&base), entry("Tokens rotate daily.").unwrap()).unwrap())
        .await
        .unwrap();
    assert!(written.overlap.is_none());
    assert_eq!(written.entry.tags.len(), 2);
    assert_eq!(written.entry.text.as_str(), "Tokens rotate daily.");
    let clash = first
        .write(&edit(&page, Some(&base), entry("Tokens never rotate.").unwrap()).unwrap())
        .await
        .unwrap();
    assert!(clash.overlap.is_some());
    assert!(clash.entry.text.as_str().contains("Tokens rotate daily."));
    assert!(clash.entry.text.as_str().contains("Tokens never rotate."));
}

#[tokio::test]
async fn a_sync_brings_in_pages_people_edited_in_the_wiki() {
    let wiki = Wiki::new();
    let (store, _) = wiki.roost("one", 2_000);
    assert_eq!(
        store.sync().await.unwrap(),
        Freshness::Synced(UnixMillis::new(2_000))
    );
    let (editor, editor_dir) = wiki.roost("editor", 3_000);
    editor.sync().await.unwrap();
    std::fs::write(editor_dir.join("by-hand.md"), "no front matter").unwrap();
    git(&editor_dir, &["add", "."]);
    git(&editor_dir, &["commit", "-m", "Edit in the wiki"]);
    git(&editor_dir, &["push", "origin", "HEAD:refs/heads/main"]);
    assert_eq!(store.brain().await.unwrap().entries.len(), 0);
    store.sync().await.unwrap();
    let brain = store.brain().await.unwrap();
    assert_eq!(brain.entries.len(), 1);
    assert!(brain.entries[0].entry.is_err());
}

#[tokio::test]
async fn an_unreachable_remote_serves_the_local_copy_and_says_how_old_it_is() {
    let wiki = Wiki::new();
    let (store, _) = wiki.roost("one", 4_000);
    let page = name("kept").unwrap();
    store
        .write(&edit(&page, None, entry("Kept.").unwrap()).unwrap())
        .await
        .unwrap();
    std::fs::rename(wiki.remote(), wiki.root.path().join("gone.git")).unwrap();
    assert!(matches!(
        store.sync().await,
        Err(BrainStoreError::Unreachable(_))
    ));
    let lost = store
        .write(&edit(&name("lost").unwrap(), None, entry("Lost.").unwrap()).unwrap())
        .await;
    assert!(matches!(lost, Err(BrainStoreError::Unreachable(_))));
    let brain = store.brain().await.unwrap();
    assert_eq!(brain.entries.len(), 1);
    assert_eq!(brain.freshness, Freshness::Synced(UnixMillis::new(4_000)));
}

#[tokio::test]
async fn a_first_sync_with_no_remote_fails_and_reads_empty() {
    let wiki = Wiki::new();
    std::fs::remove_dir_all(wiki.remote()).unwrap();
    let (store, _) = wiki.roost("one", 1_000);
    assert!(matches!(
        store.sync().await,
        Err(BrainStoreError::Unreachable(_))
    ));
    let brain = store.brain().await.unwrap();
    assert_eq!(brain.entries.len(), 0);
    assert_eq!(brain.freshness, Freshness::NeverSynced);
}
