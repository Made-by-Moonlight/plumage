use plumage_backend_app::{Cached, VectorCache, VectorCacheError};
use plumage_backend_brain_vectors::FolderVectors;
use plumage_kernel::EntryName;

fn cached(name: EntryName, text: &str, vector: &[f32]) -> Cached {
    Cached {
        name,
        text: text.to_owned(),
        vector: vector.to_vec(),
    }
}

#[tokio::test]
async fn vectors_come_back_exactly_as_saved() {
    let dir = tempfile::tempdir().unwrap();
    let cache = FolderVectors::new(dir.path().join("deep/vectors.txt"));
    let saved = vec![
        cached(
            EntryName::parse("one").unwrap(),
            "a line\nand a\ttab and a \\ slash",
            &[0.1, -2.5e-8, 3.0],
        ),
        cached(EntryName::parse("two").unwrap(), "plain", &[]),
    ];
    cache.save(&saved).await.unwrap();
    assert_eq!(cache.load().await.unwrap(), saved);
    cache.save(&saved[..1]).await.unwrap();
    assert_eq!(cache.load().await.unwrap(), saved[..1]);
}

#[tokio::test]
async fn a_cache_never_written_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let cache = FolderVectors::new(dir.path().join("vectors.txt"));
    assert_eq!(cache.load().await.unwrap(), Vec::new());
}

#[tokio::test]
async fn a_damaged_cache_is_unavailable_rather_than_wrong() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("vectors.txt");
    std::fs::write(&file, "one\ttext\t0.5 nope\n").unwrap();
    assert!(matches!(
        FolderVectors::new(file).load().await,
        Err(VectorCacheError::Unavailable(_))
    ));
}

#[tokio::test]
async fn a_cache_that_cannot_be_written_is_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("file");
    std::fs::write(&blocked, "x").unwrap();
    let cache = FolderVectors::new(blocked.join("vectors.txt"));
    assert!(matches!(
        cache.save(&[]).await,
        Err(VectorCacheError::Unavailable(_))
    ));
}
