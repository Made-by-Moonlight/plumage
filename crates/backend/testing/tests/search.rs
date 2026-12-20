use std::future::{Future, ready};

use futures_executor::block_on;
use plumage_backend_app::{
    Brain, BrainStore, BrainStoreError, Edit, Embedder, EmbedderError, Found, Freshness, Ranking,
    SearchBrain, SearchBrainError, VectorCache, Written,
};
use plumage_backend_domain::Match;
use plumage_backend_testing::brain_store_contract::{edit, entry, name};
use plumage_backend_testing::{
    ConceptEmbedder, FixedClock, InMemoryBrainStore, InMemoryVectorCache, InjectedFault,
};
use plumage_kernel::{Fault, UnixMillis};

macro_rules! store {
    () => {{
        let store = InMemoryBrainStore::new(FixedClock::at(UnixMillis::new(5_000)));
        for (raw, text) in [
            ("tokens", "Tokens rotate weekly."),
            ("cache", "The cache is flushed on deploy."),
        ] {
            let page = name(raw).unwrap();
            block_on(store.write(&edit(&page, None, entry(text).unwrap()).unwrap())).unwrap();
        }
        store
    }};
}

fn embedder() -> ConceptEmbedder {
    ConceptEmbedder::new(&[&["tokens", "credentials", "login"], &["cache", "memory"]])
}

fn found(
    store: &InMemoryBrainStore<FixedClock>,
    embedder: &ConceptEmbedder,
    vectors: &InMemoryVectorCache,
    query: &str,
) -> Result<Found, SearchBrainError> {
    let search = SearchBrain {
        brain: store,
        embedder,
        vectors,
    };
    block_on(search.run(query, 10))
}

#[test]
fn a_query_sharing_no_word_finds_the_entry_by_meaning() {
    let (store, embedder, vectors) = (store!(), embedder(), InMemoryVectorCache::default());
    let found = found(&store, &embedder, &vectors, "login problems").unwrap();
    assert_eq!(found.ranking, Ranking::Blended);
    assert_eq!(found.hits.len(), 1);
    assert_eq!(found.hits[0].name, name("tokens").unwrap());
    assert_eq!(found.hits[0].matched, Match::Ranked);
    assert_eq!(found.freshness, Freshness::Synced(UnixMillis::new(5_000)));
}

#[test]
fn the_tag_the_query_names_ranks_first() {
    let (store, embedder, vectors) = (store!(), embedder(), InMemoryVectorCache::default());
    let found = found(&store, &embedder, &vectors, "auth cache").unwrap();
    assert_eq!(found.hits[0].matched, Match::Exact);
    assert_eq!(found.hits.len(), 2);
}

#[test]
fn vectors_are_kept_and_only_changed_entries_are_embedded_again() {
    let (store, embedder, vectors) = (store!(), embedder(), InMemoryVectorCache::default());
    found(&store, &embedder, &vectors, "login").unwrap();
    assert_eq!(embedder.embedded(), 3);
    assert_eq!(vectors.held().len(), 2);
    found(&store, &embedder, &vectors, "login").unwrap();
    assert_eq!(embedder.embedded(), 4);
    let page = name("cache").unwrap();
    let before = block_on(store.brain()).unwrap().entries[0]
        .entry
        .clone()
        .unwrap();
    block_on(
        store.write(
            &edit(
                &page,
                Some(&before),
                entry("Caches live in memory.").unwrap(),
            )
            .unwrap(),
        ),
    )
    .unwrap();
    found(&store, &embedder, &vectors, "login").unwrap();
    assert_eq!(embedder.embedded(), 6);
}

#[test]
fn without_the_model_keywords_alone_rank() {
    let (store, embedder, vectors) = (store!(), embedder(), InMemoryVectorCache::default());
    embedder.set_unavailable(true);
    let found = found(&store, &embedder, &vectors, "cache flushed").unwrap();
    assert_eq!(found.ranking, Ranking::KeywordsOnly);
    assert_eq!(found.hits[0].name, name("cache").unwrap());
    assert_eq!(vectors.held().len(), 0);
}

#[test]
fn an_unavailable_vector_cache_does_not_stop_the_search() {
    let (store, embedder, vectors) = (store!(), embedder(), InMemoryVectorCache::default());
    vectors.set_unavailable(true);
    let found = found(&store, &embedder, &vectors, "login").unwrap();
    assert_eq!(found.ranking, Ranking::Blended);
    assert_eq!(found.hits[0].name, name("tokens").unwrap());
    assert!(block_on(vectors.load()).is_err());
}

#[test]
fn a_brain_that_cannot_be_read_fails_the_search() {
    struct Broken;
    impl BrainStore for Broken {
        fn brain(&self) -> impl Future<Output = Result<Brain, BrainStoreError>> + Send {
            ready(Err(BrainStoreError::Unavailable(Fault::new(InjectedFault))))
        }
        fn sync(&self) -> impl Future<Output = Result<Freshness, BrainStoreError>> + Send {
            ready(Ok(Freshness::Local))
        }
        fn write(&self, _: &Edit) -> impl Future<Output = Result<Written, BrainStoreError>> + Send {
            ready(Err(BrainStoreError::Unavailable(Fault::new(InjectedFault))))
        }
    }
    let (embedder, vectors) = (embedder(), InMemoryVectorCache::default());
    let search = SearchBrain {
        brain: &Broken,
        embedder: &embedder,
        vectors: &vectors,
    };
    assert!(matches!(
        block_on(search.run("x", 1)),
        Err(SearchBrainError::Unavailable(_))
    ));
}

#[test]
fn an_embedder_that_cannot_run_says_so() {
    let embedder = embedder();
    embedder.set_unavailable(true);
    assert!(matches!(
        block_on(embedder.embed(&["x".to_owned()])),
        Err(EmbedderError::Unavailable(_))
    ));
}
