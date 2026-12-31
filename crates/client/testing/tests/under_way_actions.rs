#[cfg(test)]
mod under_way_actions {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        BoardActions, BoardApiError, Draft, LoadUnderWayError, UnderWayActions,
    };
    use plumage_client_domain::{Attention, Brief, Links};
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeProjectApi, InjectedFault};
    use plumage_kernel::{
        Fault, ItemLevel, ItemName, MergeGates, Outcome, Project, ProjectId, Title, UnixMillis,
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
            self.add_in(raw, None);
        }

        fn add_in(&self, raw: &str, project: Option<&ProjectId>) {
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
                links: Links {
                    project: project.cloned(),
                    ..Links::default()
                },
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
    fn work_without_a_decision_is_under_the_project_it_belongs_to() {
        let mut screen = Screen::new();
        let finch: ProjectId = "finch".parse().unwrap();
        screen.projects = screen.projects.with_project(Project {
            id: finch.clone(),
            title: Title::parse("Finch").unwrap(),
            created_at: NOW,
            suspended: None,
        });
        screen.add("loose");
        screen.add_in("tokens", Some(&finch));
        let shown = block_on(screen.actions().load()).unwrap();
        let groups: Vec<(Option<&str>, &str)> = shown
            .projects
            .iter()
            .map(|project| {
                let home = project.home.as_ref().map(|home| home.title.as_str());
                (home, project.features[0].name.as_str())
            })
            .collect();
        assert_eq!(groups, [(Some("Finch"), "tokens"), (None, "loose")]);
        assert_eq!(shown.projects[0].gates, Some(MergeGates::standard()));
    }

    #[test]
    fn a_project_with_nothing_under_way_says_what_is_planned_and_when_work_last_finished() {
        use plumage_client_app::{IdeaView, ProjectApi};
        use plumage_client_domain::CardState;
        use plumage_kernel::{IdeaHost, IdeaLevel, PlumeName, Told, TrackerName};

        let mut screen = Screen::new();
        let finch: ProjectId = "finch".parse().unwrap();
        screen.projects = screen.projects.with_project(Project {
            id: finch.clone(),
            title: Title::parse("Finch").unwrap(),
            created_at: NOW,
            suspended: None,
        });
        screen.add_in("tokens", Some(&finch));
        let finished_at = UnixMillis::new(NOW.get() - 3_600_000);
        screen
            .board
            .change_card(&ItemName::parse("tokens").unwrap(), |card| {
                card.state = CardState::Done {
                    plume: PlumeName::parse("wren").unwrap(),
                    at: finished_at,
                    verdict: None,
                    craft: None,
                };
            });
        block_on(screen.projects.connect_ideas(
            &PlumeName::parse("tawny").unwrap(),
            &finch,
            IdeaHost::GitHub,
            &TrackerName::parse("made").unwrap(),
            &TrackerName::parse("finch").unwrap(),
            &[TrackerName::parse("slievr").unwrap()],
        ))
        .unwrap();
        let idea = |number: u64, held: bool| IdeaView {
            number,
            level: IdeaLevel::WorkItOut,
            title: format!("Idea {number}"),
            held,
            work: None,
            told: Told::Nothing,
            blocked_by: Vec::new(),
            url: format!("https://github.com/made/finch/issues/{number}"),
        };
        screen.projects.add_idea(&finch, idea(1, false));
        screen.projects.add_idea(&finch, idea(2, true));

        let shown = block_on(screen.actions().load()).unwrap();
        assert_eq!(shown.projects.len(), 1);
        let row = &shown.projects[0];
        assert_eq!(row.features.len(), 0);
        assert_eq!(row.last_finished, Some(finished_at));
        assert_eq!(row.planned, Some(1));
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
            Decision, DecisionId, GateChange, GateKind, PlumeName, Recorded, Ruling, Work, WorkId,
            WorkState,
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
                suspended: None,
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
        screen.add_in("tokens", Some(&id));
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

    #[test]
    fn a_suspended_project_comes_last_says_since_when_and_resumes() {
        use plumage_client_app::ProjectApi;
        use plumage_kernel::PlumeName;

        let mut screen = Screen::new();
        let person = PlumeName::parse("tawny").unwrap();
        let finch: ProjectId = "finch".parse().unwrap();
        let plumage: ProjectId = "plumage".parse().unwrap();
        for (id, title) in [(&finch, "Finch"), (&plumage, "Plumage")] {
            screen.projects = screen.projects.with_project(Project {
                id: id.clone(),
                title: Title::parse(title).unwrap(),
                created_at: NOW,
                suspended: None,
            });
        }
        screen.add_in("song", Some(&finch));
        screen.add_in("tune", Some(&plumage));
        block_on(screen.projects.suspend_project(&finch, &person, false)).unwrap();

        let shown = block_on(screen.actions().load()).unwrap();
        let titles: Vec<&str> = shown
            .projects
            .iter()
            .filter_map(|project| project.home.as_ref())
            .map(|home| home.title.as_str())
            .collect();
        assert_eq!(titles, ["Plumage", "Finch"]);
        assert_eq!(
            shown.projects[1].home.as_ref().unwrap().suspended_at,
            Some(NOW)
        );
        assert!(shown.projects[1].is_suspended());
        assert!(!shown.projects[0].is_suspended());

        block_on(screen.projects.unsuspend_project(&finch, &person)).unwrap();
        let resumed = block_on(screen.actions().load()).unwrap();
        assert!(
            resumed
                .projects
                .iter()
                .all(|project| !project.is_suspended())
        );
    }

    #[test]
    fn each_projects_aerie_acts_and_switches_come_with_its_features() {
        use plumage_client_app::ProjectApi;
        use plumage_kernel::{AerieAct, AerieKind, Line, PlumeName};

        let mut screen = Screen::new();
        let finch: ProjectId = "finch".parse().unwrap();
        screen.projects = screen.projects.with_project(Project {
            id: finch.clone(),
            title: Title::parse("Finch").unwrap(),
            created_at: NOW,
            suspended: None,
        });
        screen.add_in("tokens", Some(&finch));
        let act = AerieAct {
            kind: AerieKind::AnswerQuestions,
            at: UnixMillis::new(NOW.get() - 120_000),
            woken_by: Line::parse("a question waited").unwrap(),
            did: Line::parse("answered it").unwrap(),
            why: Line::parse("the spec says so").unwrap(),
        };
        block_on(screen.projects.record_aerie_act(&finch, &act)).unwrap();
        block_on(screen.projects.set_aerie_allowed(
            &finch,
            AerieKind::PutFixesOnBoard,
            false,
            &PlumeName::parse("tawny").unwrap(),
        ))
        .unwrap();

        let shown = block_on(screen.actions().load()).unwrap();
        let aerie = shown.projects[0].aerie.as_ref().unwrap();
        assert_eq!(
            aerie.rows[0].line(),
            "2 min ago | Answer questions | woken by: a question waited | did: answered it | why: the spec says so"
        );
        let turned_off: Vec<AerieKind> = aerie
            .switches
            .iter()
            .filter(|switch| !switch.allowed)
            .map(|switch| switch.kind)
            .collect();
        assert_eq!(turned_off, [AerieKind::PutFixesOnBoard]);
    }
}
