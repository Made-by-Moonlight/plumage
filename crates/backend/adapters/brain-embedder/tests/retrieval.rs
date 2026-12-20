use std::path::PathBuf;

use plumage_backend_app::{BrainStore, Ranking, SearchBrain};
use plumage_backend_brain_embedder::{Model2VecEmbedder, fetch_model};
use plumage_backend_testing::brain_store_contract::edit;
use plumage_backend_testing::search_corpus::{QUESTIONS, corpus};
use plumage_backend_testing::{FixedClock, InMemoryBrainStore, InMemoryVectorCache};
use plumage_kernel::UnixMillis;

fn model_dir() -> PathBuf {
    match std::env::var_os("PLUMAGE_MODEL_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::temp_dir().join("plumage-models/potion-retrieval-32M"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_question_sharing_no_word_with_an_entry_still_finds_it() {
    let dir = model_dir();
    fetch_model(&dir).await.unwrap();
    let embedder = Model2VecEmbedder::load(&dir).unwrap();
    let store = InMemoryBrainStore::new(FixedClock::at(UnixMillis::new(1)));
    for (name, entry) in corpus().unwrap() {
        store
            .write(&edit(&name, None, entry).unwrap())
            .await
            .unwrap();
    }
    let vectors = InMemoryVectorCache::default();
    let search = SearchBrain {
        brain: &store,
        embedder: &embedder,
        vectors: &vectors,
    };
    let mut misses = Vec::new();
    for (question, answer) in QUESTIONS {
        let found = search.run(question, 3).await.unwrap();
        assert_eq!(found.ranking, Ranking::Blended);
        let names: Vec<&str> = found.hits.iter().map(|hit| hit.name.as_str()).collect();
        println!("{question:?} -> {names:?}");
        if !names.contains(&answer) {
            misses.push((question, answer));
        }
    }
    assert!(misses.is_empty(), "not in the top three: {misses:?}");
}
