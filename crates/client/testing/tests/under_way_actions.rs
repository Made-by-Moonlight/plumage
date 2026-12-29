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

    #[test]
    fn each_projects_merge_gates_come_with_its_features() {
        use plumage_client_app::ProjectApi;
        use plumage_kernel::{
            Decision, DecisionId, GateChange, GateKind, MergeGates, PlumeName, Project, ProjectId,
            Recorded, Ruling, Work, WorkId, WorkState,
        };

        let mut screen = Screen::new();
        let id = ProjectId::parse("plumage").unwrap();
        let tokens = WorkId::parse("tokens").unwrap();
        let person = PlumeName::parse("tawny").unwrap();
        screen.projects = screen
            .projects
            .with_project(Project {
                id: id.clone(),
                title: Title::parse("Plumage").unwrap(),
                created_at: NOW,
            })
            .with_work(Work {
                id: tokens.clone(),
                project: id.clone(),
                label: Title::parse("Tokens").unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            });
        screen.add("tokens");
        screen.board.carry_out(
            &ItemName::parse("tokens").unwrap(),
            &Decision {
                id: DecisionId::of(&tokens, 1),
                answers: None,
                first: Recorded {
                    by: person.clone(),
                    at: NOW,
                    ruling: Ruling {
                        decided: "Tokens live a day.".parse().unwrap(),
                        why: "A leak lasts no longer.".parse().unwrap(),
                        considered: Vec::new(),
                    },
                },
                edits: Vec::new(),
            },
        );
        let standard = block_on(screen.actions().load()).unwrap();
        assert_eq!(standard.projects[0].gates, Some(MergeGates::standard()));
        block_on(screen.projects.change_merge_gates(
            &id,
            GateChange::Remove(GateKind::YourApproval),
            &person,
        ))
        .unwrap();
        let fewer = block_on(screen.actions().load()).unwrap();
        assert_eq!(
            fewer.projects[0].gates,
            Some(
                MergeGates::standard()
                    .changed(GateChange::Remove(GateKind::YourApproval))
                    .unwrap()
            )
        );
    }
}
