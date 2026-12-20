#[cfg(test)]
mod brain {
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_backend_app::BrainStore;
    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
    use plumage_backend_testing::brain_store_contract::{edit, entry, name};
    use plumage_backend_testing::{
        ConceptEmbedder, FixedClock, InMemoryBrainStore, InMemoryItemStore, InMemoryVectorCache,
    };
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{BrainActions, BrainApi, BrainApiError, LoadBrainError};
    use plumage_client_domain::{EntryKind, Filter, Freshness, How};
    use plumage_kernel::UnixMillis;
    use plumage_server::{BrainHandler, Meaning, NoBrain};
    use tonic::transport::server::TcpIncoming;

    fn limits() -> ClaimLimits {
        ClaimLimits {
            lease: Lease {
                ttl: Duration::from_secs(60),
            },
            pause: PauseLimit::default(),
        }
    }

    fn serve<G: plumage_protocol::brain::v1::brain_service_server::BrainService>(
        brain: Option<G>,
    ) -> GrpcBoardApi {
        let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let api = GrpcBoardApi::new(&format!("http://{}", incoming.local_addr().unwrap())).unwrap();
        tokio::spawn(plumage_server::serve_with_brain(
            incoming,
            InMemoryItemStore::new(),
            FixedClock::at(UnixMillis::new(1_000_000)),
            limits(),
            DefaultChecks::default(),
            brain,
        ));
        api
    }

    async fn brain_of(entries: &[(&str, &str)]) -> Arc<InMemoryBrainStore<FixedClock>> {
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

    fn handler(
        store: Arc<InMemoryBrainStore<FixedClock>>,
        meaning: Meaning,
    ) -> BrainHandler<InMemoryBrainStore<FixedClock>, Meaning, InMemoryVectorCache, FixedClock>
    {
        BrainHandler::new(
            store,
            meaning,
            InMemoryVectorCache::default(),
            Arc::new(FixedClock::at(UnixMillis::new(1_000_000))),
        )
    }

    #[tokio::test]
    async fn the_brain_is_read_through_the_server() {
        let store = brain_of(&[
            ("tokens", "Tokens rotate weekly."),
            ("cache", "The cache is flushed on deploy."),
        ])
        .await;
        let api = serve(Some(handler(store, Meaning::NoModel)));
        let view = BrainActions { api: &api }.load().await.unwrap();
        let names: Vec<_> = view.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["cache", "tokens"]);
        let tokens = view.entries.last().unwrap();
        assert_eq!(tokens.kind, EntryKind::Decision);
        assert_eq!(tokens.text, "Tokens rotate weekly.");
        assert_eq!(
            tokens.repos.first().map(ToString::to_string).as_deref(),
            Some("made-by-moonlight/plumage")
        );
        assert_eq!(view.limit, 600);
        assert_eq!(
            view.freshness,
            Freshness::Synced {
                ago: Duration::ZERO
            }
        );
        assert_eq!(view.count(Filter::All), 2);
    }

    #[tokio::test]
    async fn a_search_finds_what_names_the_query_and_falls_back_to_keywords() {
        let store = brain_of(&[
            ("tokens", "Tokens rotate weekly."),
            ("cache", "The cache is flushed on deploy."),
        ])
        .await;
        let api = serve(Some(handler(store, Meaning::NoModel)));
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
                .all(|hit| hit.how == How::NamesTheSearch)
        );
        let flushed = api.search("flushed", 10).await.unwrap();
        let names: Vec<_> = flushed
            .matches
            .iter()
            .map(|hit| hit.name.as_str())
            .collect();
        assert_eq!(names, ["cache"]);
    }

    #[tokio::test]
    async fn a_server_without_a_brain_says_so() {
        let api = serve(None::<NoBrain>);
        assert!(matches!(
            BrainActions { api: &api }.load().await,
            Err(LoadBrainError::NoBrain)
        ));
        assert!(matches!(
            api.search("tokens", 5).await,
            Err(BrainApiError::NotServed)
        ));
    }

    #[tokio::test]
    async fn a_search_by_meaning_finds_what_shares_no_word() {
        let store = brain_of(&[
            ("tokens", "Tokens rotate weekly."),
            ("cache", "The cache is flushed on deploy."),
        ])
        .await;
        let embedder = ConceptEmbedder::new(&[&["tokens", "credentials", "login"], &["cache"]]);
        let api = serve(Some(BrainHandler::new(
            store,
            embedder,
            InMemoryVectorCache::default(),
            Arc::new(FixedClock::at(UnixMillis::new(1_000_000))),
        )));
        let found = api.search("login problems", 5).await.unwrap();
        assert!(found.by_meaning);
        assert_eq!(
            found.matches.first().map(|hit| hit.name.as_str()),
            Some("tokens")
        );
    }
}
