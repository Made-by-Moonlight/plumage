#[cfg(test)]
mod board {
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_backend_app::{
        Clock, Detail, InsertError, ItemStore, ItemStoreError, Revision, Stored, UpdateError,
    };
    use plumage_backend_domain::{
        DefaultChecks, Item, Lease, ProgressEntry, ProgressNote, WorkResult,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{BoardActions, BoardApi, BoardApiError, ClaimAction, Draft};
    use plumage_client_domain::{Brief, CardState, ColumnKind, Links};
    use plumage_kernel::{
        CheckCommand, CommitId, ItemName, Outcome, PlumeName, Prose, RepoName, Title, UnixMillis,
    };
    use plumage_protocol::board::v1 as pb;
    use plumage_protocol::board::v1::board_service_client::BoardServiceClient;
    use plumage_protocol::errors::v1::ErrorReason;
    use tonic::transport::server::TcpIncoming;

    struct Shared<T>(Arc<T>);

    impl ItemStore for Shared<InMemoryItemStore> {
        async fn get(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
            self.0.get(name).await
        }
        async fn detail(&self, name: &ItemName) -> Result<Option<Detail>, ItemStoreError> {
            self.0.detail(name).await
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
        async fn append_progress(
            &self,
            name: &ItemName,
            entry: &ProgressEntry,
            expected: Revision,
        ) -> Result<(), UpdateError> {
            self.0.append_progress(name, entry, expected).await
        }
        async fn record_result(
            &self,
            name: &ItemName,
            result: &WorkResult,
            expected: Revision,
        ) -> Result<(), UpdateError> {
            self.0.record_result(name, result, expected).await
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

    fn draft(name: &str, verifies: Option<&str>) -> Draft {
        Draft {
            name: ItemName::parse(name).unwrap(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            verifies: verifies.map(|work| ItemName::parse(work).unwrap()),
            tags: Vec::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                ..Brief::default()
            },
            links: Links::default(),
        }
    }

    impl World {
        fn start() -> Self {
            let store = Arc::new(InMemoryItemStore::new());
            let clock = Arc::new(FixedClock::at(UnixMillis::new(1_000_000)));
            let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
            let url = format!("http://{}", incoming.local_addr().unwrap());
            let mut default_checks = DefaultChecks::default();
            for check in ["just check", "just test"] {
                default_checks.add("plumage".parse().unwrap(), check.parse().unwrap());
            }
            tokio::spawn(plumage_server::serve(
                incoming,
                Shared(Arc::clone(&store)),
                Shared(Arc::clone(&clock)),
                Lease {
                    ttl: Duration::from_secs(60),
                },
                default_checks,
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
            self.api.add(&draft(name, verifies)).await.map(|_| ())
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

    #[tokio::test]
    async fn an_item_reads_back_in_full() {
        let world = World::start();
        world.add("auth", None).await.unwrap();
        world.add("clock-port", None).await.unwrap();
        let auth = || ItemName::parse("auth").unwrap();
        let commit = CommitId::parse(&"a1".repeat(20)).unwrap();
        let sent = Draft {
            tags: vec!["sessions".parse().unwrap()],
            brief: Brief {
                why: Some("Tokens leak.\nShort lives limit it.".parse().unwrap()),
                repo: Some(RepoName::parse("plumage").unwrap()),
                base_commit: Some(commit.clone()),
                paths: vec!["crates/auth".parse().unwrap()],
                out_of_scope: vec!["The login page".parse().unwrap()],
                checks: vec!["make, then = check".parse().unwrap()],
                judge: vec!["Old tokens stop working".parse().unwrap()],
                ..draft("token-rotation", None).brief
            },
            links: Links {
                parent: Some(auth()),
                needs: vec![auth(), ItemName::parse("clock-port").unwrap()],
                reworks: Some(auth()),
                decision: Some("docs/repo-design.md".parse().unwrap()),
            },
            ..draft("token-rotation", None)
        };
        world.api.add(&sent).await.unwrap();
        let tawny = PlumeName::parse("tawny").unwrap();
        world.claim("token-rotation", "tawny").await.unwrap();
        let stored = world.store.get(&sent.name).await.unwrap().unwrap();
        let note = ProgressNote {
            done: Prose::parse("Wrote the job.").unwrap(),
            learned: Some(Prose::parse("The clock is injected.").unwrap()),
            left: None,
            branch: Some("plume/token-rotation".parse().unwrap()),
            commit: Some(commit.clone()),
        };
        let entry = stored.item.log(&tawny, world.clock.now(), note).unwrap();
        world
            .store
            .append_progress(&sent.name, &entry, stored.revision)
            .await
            .unwrap();
        let result = WorkResult {
            summary: Prose::parse("Tokens now rotate.").unwrap(),
            final_commit: Some(commit.clone()),
            check_output: Some("ok".parse().unwrap()),
        };
        world
            .store
            .record_result(&sent.name, &result, stored.revision.next())
            .await
            .unwrap();

        let actions = BoardActions { api: &world.api };
        let read = actions.show(&sent.name).await.unwrap();

        assert_eq!(read.brief, sent.brief);
        assert_eq!(read.links, sent.links);
        assert_eq!(read.card.tags, sent.tags);
        assert_eq!(read.progress.len(), 1);
        assert_eq!(read.progress[0].plume, tawny);
        assert_eq!(read.progress[0].done.as_str(), "Wrote the job.");
        assert_eq!(read.progress[0].left, None);
        assert_eq!(read.progress[0].commit, Some(commit.clone()));
        let read_result = read.result.unwrap();
        assert_eq!(read_result.summary, result.summary);
        assert_eq!(read_result.final_commit, Some(commit));
        assert_eq!(read_result.check_output, result.check_output);
    }

    #[tokio::test]
    async fn work_in_a_known_repo_gets_its_default_checks() {
        let world = World::start();
        let mut new = draft("token-rotation", None);
        new.brief.repo = Some(RepoName::parse("plumage").unwrap());
        world.api.add(&new).await.unwrap();

        let read = world.api.detail(&new.name).await.unwrap();

        let checks: Vec<&str> = read.brief.checks.iter().map(CheckCommand::as_str).collect();
        assert_eq!(checks, ["just check", "just test"]);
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
            ErrorReason::MissingOutcome => {
                let new = Draft {
                    brief: Brief::default(),
                    ..draft("vague", None)
                };
                world.api.add(&new).await.map(|_| ())
            }
            ErrorReason::UnknownLinkedItem => {
                let mut new = draft("orphan", None);
                new.links.parent = Some(ItemName::parse("missing").unwrap());
                world.api.add(&new).await.map(|_| ())
            }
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
                Err(BoardApiError::MissingOutcome) => "MissingOutcome".to_owned(),
                Err(BoardApiError::UnknownLinkedItem(item)) => format!("UnknownLinkedItem({item})"),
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
                "ERROR_REASON_MISSING_OUTCOME -> MissingOutcome",
                "ERROR_REASON_UNKNOWN_LINKED_ITEM -> UnknownLinkedItem(missing)",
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
