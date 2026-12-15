#[cfg(test)]
mod board {
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_backend_app::{
        Clock, InsertError, ItemStore, ItemStoreError, Revision, Stored, UpdateError,
    };
    use plumage_backend_domain::{Item, Lease};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{BoardActions, BoardApi, BoardApiError, ClaimAction, Draft};
    use plumage_client_domain::{CardState, ColumnKind};
    use plumage_kernel::{ItemName, PlumeName, Title, UnixMillis};
    use plumage_protocol::board::v1 as pb;
    use plumage_protocol::board::v1::board_service_client::BoardServiceClient;
    use plumage_protocol::errors::v1::ErrorReason;
    use tonic::transport::server::TcpIncoming;

    struct Shared<T>(Arc<T>);

    impl ItemStore for Shared<InMemoryItemStore> {
        async fn get(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
            self.0.get(name).await
        }
        async fn list(&self) -> Result<Vec<Stored>, ItemStoreError> {
            self.0.list().await
        }
        async fn insert(&self, item: &Item) -> Result<(), InsertError> {
            self.0.insert(item).await
        }
        async fn update(&self, item: &Item, expected: Revision) -> Result<(), UpdateError> {
            self.0.update(item, expected).await
        }
    }

    impl Clock for Shared<FixedClock> {
        fn now(&self) -> UnixMillis {
            self.0.now()
        }
    }

    struct World {
        store: Arc<InMemoryItemStore>,
        clock: Arc<FixedClock>,
        api: GrpcBoardApi,
        url: String,
    }

    impl World {
        fn start() -> Self {
            let store = Arc::new(InMemoryItemStore::new());
            let clock = Arc::new(FixedClock::at(UnixMillis::new(1_000_000)));
            let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
            let url = format!("http://{}", incoming.local_addr().unwrap());
            tokio::spawn(plumage_server::serve(
                incoming,
                Shared(Arc::clone(&store)),
                Shared(Arc::clone(&clock)),
                Lease {
                    ttl: Duration::from_secs(60),
                },
            ));
            let api = GrpcBoardApi::new(&url).unwrap();
            Self {
                store,
                clock,
                api,
                url,
            }
        }

        async fn add(&self, name: &str, verifies: Option<&str>) -> Result<(), BoardApiError> {
            self.api
                .add(&Draft {
                    name: ItemName::parse(name).unwrap(),
                    title: Title::parse("Rotate plume tokens daily").unwrap(),
                    verifies: verifies.map(|work| ItemName::parse(work).unwrap()),
                    tags: Vec::new(),
                })
                .await
                .map(|_| ())
        }

        async fn claim(&self, name: &str, plume: &str) -> Result<(), BoardApiError> {
            self.api
                .claim(
                    &ItemName::parse(name).unwrap(),
                    &PlumeName::parse(plume).unwrap(),
                )
                .await
                .map(|_| ())
        }

        async fn act(
            &self,
            name: &str,
            plume: &str,
            action: ClaimAction,
        ) -> Result<(), BoardApiError> {
            self.api
                .act(
                    &ItemName::parse(name).unwrap(),
                    &PlumeName::parse(plume).unwrap(),
                    action,
                )
                .await
                .map(|_| ())
        }
    }

    #[tokio::test]
    async fn a_plume_takes_work_from_open_to_done() {
        let world = World::start();
        world.add("token-rotation", None).await.unwrap();
        world
            .add("verify-token-rotation", Some("token-rotation"))
            .await
            .unwrap();
        world.claim("token-rotation", "tawny").await.unwrap();
        world.clock.advance(Duration::from_secs(20));

        let view = BoardActions { api: &world.api }.load().await.unwrap();
        assert_eq!(view.columns[0].kind, ColumnKind::InProgress);
        assert_eq!(view.columns[0].cards[0].name.as_str(), "token-rotation");
        assert_eq!(view.columns[0].cards[0].when(view.now), "renewed 20 s ago");
        assert_eq!(view.columns[1].cards[0].subtitle(), "Checks token-rotation");

        world
            .act("token-rotation", "tawny", ClaimAction::Renew)
            .await
            .unwrap();
        world
            .act("token-rotation", "tawny", ClaimAction::Complete)
            .await
            .unwrap();
        world.claim("verify-token-rotation", "snowy").await.unwrap();
        world
            .act("verify-token-rotation", "snowy", ClaimAction::Complete)
            .await
            .unwrap();

        let view = BoardActions { api: &world.api }.load().await.unwrap();
        assert_eq!(view.columns[2].cards.len(), 2);
        assert!(
            view.columns[2]
                .cards
                .iter()
                .all(|card| matches!(card.state, CardState::Done { .. }))
        );
    }

    async fn trigger(world: &World, reason: ErrorReason) -> Result<(), BoardApiError> {
        world.add("work", None).await.unwrap_or(());
        match reason {
            ErrorReason::Unspecified => Err(BoardApiError::NotFound),
            ErrorReason::InvalidField => {
                let mut raw = BoardServiceClient::connect(world.url.clone())
                    .await
                    .unwrap();
                let status = raw
                    .claim_item(pb::ClaimItemRequest {
                        name: "work".to_owned(),
                        plume: String::new(),
                    })
                    .await
                    .unwrap_err();
                Err(plumage_client_api::status_to_api_error(status))
            }
            ErrorReason::ItemNotFound => world.claim("missing", "tawny").await,
            ErrorReason::ItemAlreadyExists => world.add("work", None).await,
            ErrorReason::UnknownVerifiedItem => world.add("verify-missing", Some("missing")).await,
            ErrorReason::VerifiesAVerification => {
                world.add("verify-work", Some("work")).await.unwrap();
                world.add("verify-verify-work", Some("verify-work")).await
            }
            ErrorReason::ClaimedByOther => {
                world.claim("work", "tawny").await.unwrap();
                world.claim("work", "snowy").await
            }
            ErrorReason::ItemDone => {
                world.claim("work", "tawny").await.unwrap();
                world
                    .act("work", "tawny", ClaimAction::Complete)
                    .await
                    .unwrap();
                world.claim("work", "snowy").await
            }
            ErrorReason::OwnWork => {
                world.add("verify-work", Some("work")).await.unwrap();
                world.claim("work", "tawny").await.unwrap();
                world.claim("verify-work", "tawny").await
            }
            ErrorReason::NotClaimed => world.act("work", "tawny", ClaimAction::Release).await,
            ErrorReason::LeaseExpired => {
                world.claim("work", "tawny").await.unwrap();
                world.clock.advance(Duration::from_secs(61));
                world.act("work", "tawny", ClaimAction::Renew).await
            }
            ErrorReason::Contended => {
                world.store.lose_next_updates(3);
                world.claim("work", "tawny").await
            }
            ErrorReason::BoardUnavailable => {
                world.store.set_unavailable(true);
                world.claim("work", "tawny").await
            }
        }
    }

    #[tokio::test]
    async fn every_error_reason_survives_the_trip_from_server_to_client() {
        let mut outcomes = Vec::new();
        for value in 1..=i32::MAX {
            let Ok(reason) = ErrorReason::try_from(value) else {
                break;
            };
            let world = World::start();
            let outcome = match trigger(&world, reason).await {
                Err(BoardApiError::InvalidFields(fields)) => format!("InvalidFields({fields:?})"),
                Err(BoardApiError::NotFound) => "NotFound".to_owned(),
                Err(BoardApiError::AlreadyExists) => "AlreadyExists".to_owned(),
                Err(BoardApiError::UnknownVerifiedItem) => "UnknownVerifiedItem".to_owned(),
                Err(BoardApiError::VerifiesAVerification) => "VerifiesAVerification".to_owned(),
                Err(BoardApiError::ClaimedByOther { by }) => format!("ClaimedByOther({by})"),
                Err(BoardApiError::ItemDone) => "ItemDone".to_owned(),
                Err(BoardApiError::OwnWork) => "OwnWork".to_owned(),
                Err(BoardApiError::NotClaimed) => "NotClaimed".to_owned(),
                Err(BoardApiError::LeaseExpired) => "LeaseExpired".to_owned(),
                Err(BoardApiError::Contended) => "Contended".to_owned(),
                Err(BoardApiError::BoardUnavailable) => "BoardUnavailable".to_owned(),
                Err(BoardApiError::Unreachable(fault)) => format!("Unreachable({fault:?})"),
                Err(BoardApiError::BadResponse(fault)) => format!("BadResponse({fault:?})"),
                Ok(()) => "Ok".to_owned(),
            };
            outcomes.push(format!("{} -> {outcome}", reason.as_str_name()));
        }

        assert_eq!(
            outcomes,
            [
                "ERROR_REASON_INVALID_FIELD -> InvalidFields([\"plume\"])",
                "ERROR_REASON_ITEM_NOT_FOUND -> NotFound",
                "ERROR_REASON_ITEM_ALREADY_EXISTS -> AlreadyExists",
                "ERROR_REASON_UNKNOWN_VERIFIED_ITEM -> UnknownVerifiedItem",
                "ERROR_REASON_VERIFIES_A_VERIFICATION -> VerifiesAVerification",
                "ERROR_REASON_CLAIMED_BY_OTHER -> ClaimedByOther(tawny)",
                "ERROR_REASON_ITEM_DONE -> ItemDone",
                "ERROR_REASON_OWN_WORK -> OwnWork",
                "ERROR_REASON_NOT_CLAIMED -> NotClaimed",
                "ERROR_REASON_LEASE_EXPIRED -> LeaseExpired",
                "ERROR_REASON_CONTENDED -> Contended",
                "ERROR_REASON_BOARD_UNAVAILABLE -> BoardUnavailable",
            ]
        );
    }

    #[tokio::test]
    async fn a_stopped_server_is_unreachable() {
        let api = GrpcBoardApi::new("http://127.0.0.1:1").unwrap();
        assert!(matches!(
            api.snapshot().await,
            Err(BoardApiError::Unreachable(_))
        ));
    }
}
