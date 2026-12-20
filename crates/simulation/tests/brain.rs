#[cfg(test)]
mod brain {
    use std::future::Future;
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_backend_app::BrainStore;
    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PageError, PauseLimit};
    use plumage_backend_testing::brain_store_contract::{edit, entry, name};
    use plumage_backend_testing::{
        ConceptEmbedder, FixedClock, InMemoryBrainStore, InMemoryItemStore, InMemoryVectorCache,
    };
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{
        BrainActions, BrainApi, BrainFilter, BrainFreshness, BrainHow, EntryKind,
    };
    use plumage_kernel::UnixMillis;
    use plumage_server::BrainServices;
    use tonic::transport::server::TcpIncoming;

    fn limits() -> ClaimLimits {
        ClaimLimits {
            lease: Lease {
                ttl: Duration::from_secs(60),
            },
            pause: PauseLimit::default(),
        }
    }

    type Store = InMemoryBrainStore<FixedClock>;

    fn serve(store: Arc<Store>, embedder: ConceptEmbedder) -> GrpcBoardApi {
        let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let api = GrpcBoardApi::new(&format!("http://{}", incoming.local_addr().unwrap())).unwrap();
        tokio::spawn(plumage_server::serve_with_brain(
            incoming,
            InMemoryItemStore::new(),
            FixedClock::at(UnixMillis::new(1_000_000)),
            plumage_server::UnconfiguredTracker,
            limits(),
            DefaultChecks::default(),
            BrainServices {
                store: Shared(store),
                embedder,
                vectors: InMemoryVectorCache::default(),
            },
        ));
        api
    }

    struct Shared(Arc<Store>);

    impl BrainStore for Shared {
        fn brain(
            &self,
        ) -> impl Future<
            Output = Result<plumage_backend_app::Brain, plumage_backend_app::BrainStoreError>,
        > + Send {
            self.0.brain()
        }

        fn sync(
            &self,
        ) -> impl Future<
            Output = Result<plumage_backend_app::Freshness, plumage_backend_app::BrainStoreError>,
        > + Send {
            self.0.sync()
        }

        fn write(
            &self,
            edit: &plumage_backend_app::Edit,
        ) -> impl Future<
            Output = Result<plumage_backend_app::Written, plumage_backend_app::BrainStoreError>,
        > + Send {
            self.0.write(edit)
        }
    }

    async fn brain_of(entries: &[(&str, &str)]) -> Arc<Store> {
        let store = Arc::new(InMemoryBrainStore::new(FixedClock::at(UnixMillis::new(
            1_000_000,
        ))));
        for (raw, text) in entries {
            let page = name(raw).unwrap();
            store
                .write(&edit(&page, None, entry(text).unwrap()).unwrap())
                .await
                .unwrap();
        }
        store
    }

    fn no_concepts() -> ConceptEmbedder {
        let unavailable = ConceptEmbedder::new(&[]);
        unavailable.set_unavailable(true);
        unavailable
    }

    #[tokio::test]
    async fn the_brain_is_read_through_the_server() {
        let store = brain_of(&[
            ("tokens", "Tokens rotate weekly."),
            ("cache", "The cache is flushed on deploy."),
        ])
        .await;
        let api = serve(store, no_concepts());
        let view = BrainActions { api: &api }.load().await.unwrap();
        let names: Vec<_> = view.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["cache", "tokens"]);
        let tokens = view.entries.last().unwrap();
        assert_eq!(tokens.kind, EntryKind::Decision);
        assert_eq!(tokens.text, "Tokens rotate weekly.");
        assert_eq!(view.limit, 600);
        assert_eq!(
            view.freshness,
            BrainFreshness::Synced {
                ago: Duration::ZERO
            }
        );
        assert_eq!(view.count(BrainFilter::All), 2);
    }

    #[tokio::test]
    async fn a_page_that_will_not_read_is_listed_with_what_is_wrong() {
        let store = brain_of(&[("tokens", "Tokens rotate weekly.")]).await;
        store.put_broken(name("hand-edited").unwrap(), PageError::MissingFrontMatter);
        let api = serve(store, no_concepts());
        let view = BrainActions { api: &api }.load().await.unwrap();
        assert_eq!(view.entries.len(), 1);
        let page = view.broken.first().unwrap();
        assert_eq!(page.name.as_str(), "hand-edited");
        assert_eq!(page.problem, PageError::MissingFrontMatter.to_string());
    }

    #[tokio::test]
    async fn a_search_finds_what_names_the_query_and_falls_back_to_keywords() {
        let store = brain_of(&[
            ("tokens", "Tokens rotate weekly."),
            ("cache", "The cache is flushed on deploy."),
        ])
        .await;
        let api = serve(store, no_concepts());
        let found = BrainActions { api: &api }
            .search("auth")
            .await
            .unwrap()
            .unwrap();
        assert!(!found.by_meaning);
        assert_eq!(found.matches.len(), 2);
        assert!(
            found
                .matches
                .iter()
                .all(|hit| hit.how == BrainHow::NamesTheSearch)
        );
        let flushed = api.search_brain("flushed", 10).await.unwrap();
        let names: Vec<_> = flushed
            .hits
            .iter()
            .map(|hit| hit.entry.name.as_str())
            .collect();
        assert_eq!(names, ["cache"]);
    }

    #[tokio::test]
    async fn a_search_by_meaning_finds_what_shares_no_word() {
        let store = brain_of(&[
            ("tokens", "Tokens rotate weekly."),
            ("cache", "The cache is flushed on deploy."),
        ])
        .await;
        let embedder = ConceptEmbedder::new(&[&["tokens", "credentials", "login"], &["cache"]]);
        let api = serve(store, embedder);
        let found = api.search_brain("login problems", 5).await.unwrap();
        assert!(found.by_meaning);
        assert_eq!(
            found.hits.first().map(|hit| hit.entry.name.as_str()),
            Some("tokens")
        );
    }
}
