#[cfg(test)]
mod planned_actions {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        AimError, BoardActions, BoardApi, BoardApiError, Draft, EditItemError, IdeaLevelError,
        IdeaView, LoadPlannedError, PlannedActions, PlannedStanding, ProjectApi, ProjectApiError,
    };
    use plumage_client_domain::{Brief, Links};
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeProjectApi, InjectedFault};
    use plumage_kernel::{
        Fault, IdeaHost, IdeaLevel, ItemLevel, ItemName, Outcome, PlumeName, Project, ProjectId,
        Title, Told, TrackerName, UnixMillis,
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

        fn add(&self, raw: &str, needs: &[&str], level: ItemLevel) {
            let draft = Draft {
                name: ItemName::parse(raw).unwrap(),
                title: Title::parse(&format!("Title of {raw}")).unwrap(),
                verifies: None,
                level,
                tags: Vec::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse(&format!("{raw} is done.")).unwrap()),
                    ..Brief::default()
                },
                links: Links {
                    needs: needs
                        .iter()
                        .map(|one| ItemName::parse(one).unwrap())
                        .collect(),
                    ..Links::default()
                },
            };
            block_on(BoardActions { api: &self.board }.add(&draft)).unwrap();
        }

        fn actions(&self) -> PlannedActions<'_, FakeBoardApi, FakeProjectApi> {
            PlannedActions {
                board: &self.board,
                projects: &self.projects,
            }
        }
    }

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn person() -> PlumeName {
        PlumeName::parse("tawny").unwrap()
    }

    #[test]
    fn planned_work_is_laid_out_by_what_it_waits_on() {
        let screen = Screen::new();
        screen.add("first", &[], ItemLevel::Standard);
        screen.add("second", &["first"], ItemLevel::Standard);
        let planned = block_on(screen.actions().load(None, None)).unwrap();
        assert_eq!(planned.head, "2 features planned, 1 can start now");
        let second = planned
            .features
            .iter()
            .find(|feature| feature.name == name("second"))
            .unwrap();
        assert_eq!(second.column, 2);
        assert_eq!(second.what, "second is done.");
        assert_eq!(second.first[0].name, name("first"));
        assert_eq!(second.first[0].standing, PlannedStanding::CanStart);
    }

    #[test]
    fn a_small_fix_nothing_waits_on_is_listed_on_its_own() {
        let screen = Screen::new();
        screen.add("fix", &[], ItemLevel::Light);
        let planned = block_on(screen.actions().load(None, None)).unwrap();
        assert_eq!(planned.features, Vec::new());
        assert_eq!(planned.on_their_own[0].name, name("fix"));
    }

    #[test]
    fn ideas_of_a_connected_project_come_with_their_level_and_link() {
        let screen = Screen::new();
        let id = ProjectId::parse("plumage").unwrap();
        screen.projects.start(Project {
            id: id.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: NOW,
            suspended: None,
        });
        block_on(screen.projects.connect_ideas(
            &person(),
            &id,
            IdeaHost::GitHub,
            &TrackerName::parse("made").unwrap(),
            &TrackerName::parse("plumage").unwrap(),
            &[TrackerName::parse("slievr").unwrap()],
        ))
        .unwrap();
        let idea = |number: u64, title: &str, held: bool| IdeaView {
            number,
            level: IdeaLevel::WorkItOut,
            title: title.to_owned(),
            held,
            work: None,
            told: Told::Nothing,
            blocked_by: Vec::new(),
            url: format!("https://github.com/made/plumage/issues/{number}"),
        };
        screen
            .projects
            .add_idea(&id, idea(122, "A designer around", false));
        screen
            .projects
            .add_idea(&id, idea(9, "A stranger's text", true));
        let planned = block_on(screen.actions().load(None, None)).unwrap();
        assert_eq!(planned.ideas.len(), 1);
        assert_eq!(planned.ideas[0].title, "A designer around");
        assert_eq!(planned.ideas[0].level, IdeaLevel::WorkItOut);
        assert_eq!(planned.ideas[0].project, "Plumage");
        assert_eq!(
            planned.ideas[0].url,
            "https://github.com/made/plumage/issues/122"
        );
    }

    #[test]
    fn ideas_name_the_host_they_come_from() {
        for (host, owner, label) in [
            (IdeaHost::GitHub, "made", "GitHub made/plumage #5"),
            (IdeaHost::GitLab, "made/sub", "GitLab made/sub/plumage #5"),
            (IdeaHost::Linear, "plu", "Linear PLU-5"),
        ] {
            let screen = Screen::new();
            let id = ProjectId::parse("plumage").unwrap();
            screen.projects.start(Project {
                id: id.clone(),
                title: Title::parse("Plumage").unwrap(),
                created_at: NOW,
                suspended: None,
            });
            block_on(screen.projects.connect_ideas(
                &person(),
                &id,
                host,
                &TrackerName::parse_namespace(owner).unwrap(),
                &TrackerName::parse("plumage").unwrap(),
                &[TrackerName::parse("slievr").unwrap()],
            ))
            .unwrap();
            screen.projects.add_idea(
                &id,
                IdeaView {
                    number: 5,
                    level: IdeaLevel::Keep,
                    title: "An idea".to_owned(),
                    held: false,
                    work: None,
                    told: Told::Nothing,
                    blocked_by: Vec::new(),
                    url: "https://example.test/5".to_owned(),
                },
            );
            let planned = block_on(screen.actions().load(None, None)).unwrap();
            assert_eq!(planned.ideas[0].source, label);
        }
    }

    #[test]
    fn an_idea_level_is_set_for_a_person_only() {
        let screen = Screen::new();
        let id = ProjectId::parse("plumage").unwrap();
        screen.projects.start(Project {
            id: id.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: NOW,
            suspended: None,
        });
        screen.projects.add_idea(
            &id,
            IdeaView {
                number: 5,
                level: IdeaLevel::Keep,
                title: "Five".to_owned(),
                held: false,
                work: None,
                told: Told::Nothing,
                blocked_by: Vec::new(),
                url: String::new(),
            },
        );
        let actions = screen.actions();
        block_on(actions.set_level(&person(), &id, 5, IdeaLevel::BuildIt)).unwrap();
        assert!(matches!(
            block_on(actions.set_level(&person(), &id, 6, IdeaLevel::BuildIt)),
            Err(IdeaLevelError::NoSuchIdea)
        ));
        let designer = PlumeName::parse("kite").unwrap().acting_for(&person());
        assert!(matches!(
            block_on(actions.set_level(&designer, &id, 5, IdeaLevel::Keep)),
            Err(IdeaLevelError::NotAPerson)
        ));
    }

    #[test]
    fn a_failing_project_service_is_told_apart() {
        let _ = ProjectApiError::Unimplemented;
        let _ = IdeaLevelError::ServerUnreachable(Fault::new(InjectedFault));
        let _ = IdeaLevelError::ServerMisbehaved(None);
    }

    #[test]
    fn aiming_puts_the_work_leading_to_a_feature_first() {
        let screen = Screen::new();
        screen.add("first", &[], ItemLevel::Standard);
        screen.add("second", &["first"], ItemLevel::Standard);
        screen.add("other", &[], ItemLevel::Standard);
        block_on(screen.actions().aim(&name("second"), true, &person())).unwrap();
        let snapshot = block_on(screen.board.snapshot()).unwrap();
        let priority = |raw: &str| {
            snapshot
                .cards
                .iter()
                .find(|card| card.name == name(raw))
                .unwrap()
                .priority
        };
        assert!(priority("first"));
        assert!(priority("second"));
        assert!(!priority("other"));
        block_on(screen.actions().aim(&name("second"), false, &person())).unwrap();
        let snapshot = block_on(screen.board.snapshot()).unwrap();
        assert!(snapshot.cards.iter().all(|card| !card.priority));
    }

    #[test]
    fn aiming_at_something_not_planned_is_refused() {
        let screen = Screen::new();
        assert!(matches!(
            block_on(screen.actions().aim(&name("nothing"), true, &person())),
            Err(AimError::NoSuchFeature)
        ));
    }

    #[test]
    fn aiming_says_when_the_planned_work_could_not_be_read() {
        let screen = Screen::new();
        screen.board.fail_next(BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(screen.actions().aim(&name("first"), true, &person())),
            Err(AimError::NotLoaded(LoadPlannedError::BoardUnavailable))
        ));
    }

    #[test]
    fn aiming_says_when_work_could_not_be_put_first() {
        let screen = Screen::new();
        screen.add("first", &[], ItemLevel::Standard);
        screen.board.fail_after(2, BoardApiError::Contended);
        let refused = block_on(screen.actions().aim(&name("first"), true, &person()));
        assert!(matches!(
            refused,
            Err(AimError::NotPutFirst(EditItemError::Contended))
        ));
    }

    #[test]
    fn a_failing_board_fails_the_load() {
        let screen = Screen::new();
        screen
            .board
            .fail_next(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(screen.actions().load(None, None)),
            Err(LoadPlannedError::ServerUnreachable(_))
        ));
        screen.board.fail_next(BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(screen.actions().load(None, None)),
            Err(LoadPlannedError::BoardUnavailable)
        ));
        screen
            .board
            .fail_next(BoardApiError::BadResponse(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(screen.actions().load(None, None)),
            Err(LoadPlannedError::ServerMisbehaved(Some(_)))
        ));
        screen.board.fail_next(BoardApiError::Contended);
        assert!(matches!(
            block_on(screen.actions().load(None, None)),
            Err(LoadPlannedError::ServerMisbehaved(None))
        ));
    }
}
