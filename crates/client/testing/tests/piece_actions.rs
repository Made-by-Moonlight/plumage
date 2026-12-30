#[cfg(test)]
mod piece_actions {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{BoardActions, BoardApiError, Draft, LoadFeatureError, PieceActions};
    use plumage_client_domain::{Brief, ItemStep, Links};
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeProjectApi, InjectedFault};
    use plumage_kernel::{
        DecisionId, Fault, ItemLevel, ItemName, Outcome, StepKind, Title, UnixMillis, WorkId,
    };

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

        fn actions(&self) -> PieceActions<'_, FakeBoardApi, FakeProjectApi> {
            PieceActions {
                board: &self.board,
                projects: &self.projects,
            }
        }
    }

    fn tokens() -> ItemName {
        ItemName::parse("tokens").unwrap()
    }

    #[test]
    fn a_feature_with_one_item_has_that_item_as_its_one_piece() {
        let screen = Screen::new();
        screen.add("tokens");
        let pieces = block_on(screen.actions().pieces(&tokens())).unwrap();
        assert_eq!(pieces.rows.len(), 1);
        assert_eq!(pieces.rows[0].name, tokens());
        assert_eq!(pieces.summary, "None of one piece is in.");
    }

    #[test]
    fn a_piece_opens_into_its_steps() {
        let screen = Screen::new();
        screen.add("tokens");
        let piece = block_on(screen.actions().piece(&tokens(), &tokens())).unwrap();
        assert_eq!(piece.name, tokens());
        assert_eq!(piece.feature, Some(tokens()));
    }

    fn step(kind: StepKind, from: i64, to: Option<i64>) -> ItemStep {
        ItemStep {
            kind,
            started_at: UnixMillis::new(from),
            ended_at: to.map(UnixMillis::new),
        }
    }

    fn in_one_feature(screen: &Screen, raw: &str, steps: Vec<ItemStep>) -> ItemName {
        screen.add(raw);
        let name = ItemName::parse(raw).unwrap();
        let decision = DecisionId::of(&WorkId::parse("rotation").unwrap(), 1);
        screen
            .board
            .change_card(&name, |card| card.decided_in = Some(decision));
        screen.board.set_steps(&name, steps);
        name
    }

    #[test]
    fn a_piece_says_how_many_other_pieces_came_first() {
        let screen = Screen::new();
        let own = in_one_feature(
            &screen,
            "own",
            vec![
                step(StepKind::Waiting, 0, Some(10)),
                step(StepKind::Built, 10, Some(14)),
            ],
        );
        in_one_feature(&screen, "first", vec![step(StepKind::Built, 1, Some(5))]);
        in_one_feature(&screen, "second", vec![step(StepKind::Built, 2, Some(6))]);
        let piece = block_on(screen.actions().piece(&own, &own)).unwrap();
        assert_eq!(piece.steps[0].who, "two other pieces came first");
    }

    #[test]
    fn a_name_that_is_not_on_the_board_has_no_pieces() {
        let screen = Screen::new();
        assert!(matches!(
            block_on(screen.actions().pieces(&tokens())),
            Err(LoadFeatureError::NoSuchFeature)
        ));
        assert!(matches!(
            block_on(screen.actions().piece(&tokens(), &tokens())),
            Err(LoadFeatureError::NoSuchFeature)
        ));
    }

    #[test]
    fn a_failing_board_fails_the_load() {
        let screen = Screen::new();
        screen.add("tokens");
        screen
            .board
            .fail_next(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(screen.actions().pieces(&tokens())),
            Err(LoadFeatureError::ServerUnreachable(_))
        ));
        screen.board.fail_next(BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(screen.actions().piece(&tokens(), &tokens())),
            Err(LoadFeatureError::BoardUnavailable)
        ));
        screen
            .board
            .fail_next(BoardApiError::BadResponse(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(screen.actions().pieces(&tokens())),
            Err(LoadFeatureError::ServerMisbehaved(Some(_)))
        ));
        screen.board.fail_next(BoardApiError::Contended);
        assert!(matches!(
            block_on(screen.actions().pieces(&tokens())),
            Err(LoadFeatureError::ServerMisbehaved(None))
        ));
    }
}
