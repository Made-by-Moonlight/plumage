#[cfg(test)]
mod under_way_actions {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        BoardActions, BoardApiError, Draft, LoadUnderWayError, UnderWayActions,
    };
    use plumage_client_domain::{Attention, Brief, Links};
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeProjectApi, InjectedFault};
    use plumage_kernel::{Fault, ItemLevel, ItemName, Outcome, Title, UnixMillis};

    const NOW: UnixMillis = UnixMillis::new(1_000_000);

    struct Screen {
        board: FakeBoardApi,
        projects: FakeProjectApi,
    }

    impl Screen {
        fn new() -> Self {
            let clock = FakeClock::at(NOW);
            let lease = Duration::from_mins(10);
            Self {
                board: FakeBoardApi::leasing(&clock, lease),
                projects: FakeProjectApi::new(&clock, lease),
            }
        }

        fn add(&self, raw: &str) {
            let draft = Draft {
                name: ItemName::parse(raw).unwrap(),
                title: Title::parse("Rotate plume tokens daily").unwrap(),
                verifies: None,
                level: ItemLevel::Standard,
                tags: Vec::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                    ..Brief::default()
                },
                links: Links::default(),
            };
            block_on(BoardActions { api: &self.board }.add(&draft)).unwrap();
        }

        fn actions(&self) -> UnderWayActions<'_, FakeBoardApi, FakeProjectApi> {
            UnderWayActions {
                board: &self.board,
                projects: &self.projects,
            }
        }
    }

    #[test]
    fn an_open_item_is_a_waiting_feature_outside_any_project() {
        let screen = Screen::new();
        screen.add("tokens");
        let shown = block_on(screen.actions().load()).unwrap();
        assert_eq!(shown.features(), 1);
        assert!(shown.projects[0].home.is_none());
        assert_eq!(shown.projects[0].features[0].attention, Attention::Waiting);
    }

    #[test]
    fn a_failing_board_fails_the_load() {
        let screen = Screen::new();
        screen
            .board
            .fail_next(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(screen.actions().load()),
            Err(LoadUnderWayError::ServerUnreachable(_))
        ));
        screen.board.fail_next(BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(screen.actions().load()),
            Err(LoadUnderWayError::BoardUnavailable)
        ));
        screen
            .board
            .fail_next(BoardApiError::BadResponse(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(screen.actions().load()),
            Err(LoadUnderWayError::ServerMisbehaved(Some(_)))
        ));
        screen.board.fail_next(BoardApiError::Contended);
        assert!(matches!(
            block_on(screen.actions().load()),
            Err(LoadUnderWayError::ServerMisbehaved(None))
        ));
    }
}
