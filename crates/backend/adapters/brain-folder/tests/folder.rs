use plumage_backend_app::{BrainStore, Freshness};
use plumage_backend_brain_folder::FolderBrain;
use plumage_backend_domain::PageError;
use plumage_backend_testing::brain_store_contract::{self, edit, entry, name};

#[tokio::test]
async fn keeps_the_brain_store_contract() {
    let dir = tempfile::tempdir().unwrap();
    let store = FolderBrain::new(dir.path().join("brain"));
    assert_eq!(brain_store_contract::run(&store).await, Ok(()));
}

#[tokio::test]
async fn writes_a_page_a_wiki_renders() {
    let dir = tempfile::tempdir().unwrap();
    let store = FolderBrain::new(dir.path());
    let page = name("tokens-rotate").unwrap();
    store
        .write(&edit(&page, None, entry("Tokens rotate weekly.").unwrap()).unwrap())
        .await
        .unwrap();
    let written = std::fs::read_to_string(dir.path().join("tokens-rotate.md")).unwrap();
    assert!(written.starts_with("---\nkind: decision\nrepos:\n"));
    assert!(written.ends_with("---\n\nTokens rotate weekly.\n\nSee also: [[token-store]]\n"));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn lists_hand_edits_even_when_broken_and_ignores_other_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Home.md"), "# Wiki home").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "scratch").unwrap();
    std::fs::write(dir.path().join("broken.md"), "just words").unwrap();
    let store = FolderBrain::new(dir.path());
    let brain = store.brain().await.unwrap();
    assert_eq!(brain.freshness, Freshness::Local);
    assert_eq!(brain.entries.len(), 1);
    assert_eq!(brain.entries[0].name, name("broken").unwrap());
    assert_eq!(brain.entries[0].entry, Err(PageError::MissingFrontMatter));
}

#[tokio::test]
async fn a_write_over_a_broken_page_keeps_what_the_person_wrote() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("broken.md"), "just words").unwrap();
    let store = FolderBrain::new(dir.path());
    let page = name("broken").unwrap();
    store
        .write(&edit(&page, None, entry("Fixed.").unwrap()).unwrap())
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("broken.md.broken")).unwrap(),
        "just words"
    );
    assert!(store.brain().await.unwrap().entries[0].entry.is_ok());
}

#[tokio::test]
async fn an_unreadable_folder_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file");
    std::fs::write(&file, "").unwrap();
    let store = FolderBrain::new(file);
    assert!(matches!(
        store.brain().await,
        Err(plumage_backend_app::BrainStoreError::Unavailable(_))
    ));
}
