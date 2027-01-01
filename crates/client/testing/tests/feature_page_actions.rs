#[cfg(test)]
mod feature_page_actions {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::ProjectApi as _;
    use plumage_client_app::{
        BoardActions, BoardApiError, Draft, FeaturePageActions, LoadFeatureError,
    };
    use plumage_client_domain::{Brief, FeatureThread, Links, Pin, Speaker};
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeProjectApi, InjectedFault};
    use plumage_kernel::{
        Fault, ItemLevel, ItemName, Outcome, PlumeName, Project, ProjectId, Prose, Title,
        UnixMillis, Work, WorkId, WorkState,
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

        fn actions(&self) -> FeaturePageActions<'_, FakeBoardApi, FakeProjectApi> {
            FeaturePageActions {
                board: &self.board,
                projects: &self.projects,
            }
        }
    }

    fn tokens() -> ItemName {
        ItemName::parse("tokens").unwrap()
    }

    fn sam() -> PlumeName {
        PlumeName::parse("sam").unwrap()
    }

    #[test]
    fn work_put_on_the_board_directly_shows_its_own_thread_read_as_the_person() {
        let mut screen = Screen::new();
        let finch: ProjectId = "finch".parse().unwrap();
        let thread = WorkId::of_item(&tokens());
        screen.projects = screen
            .projects
            .with_project(Project {
                id: finch.clone(),
                title: Title::parse("Finch").unwrap(),
                created_at: NOW,
                suspended: None,
            })
            .with_work(Work {
                id: thread.clone(),
                project: finch.clone(),
                label: Title::parse("Rotate plume tokens daily").unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            });
        screen.add_in("tokens", Some(&finch));
        block_on(screen.projects.say_in_project(
            &finch,
            Some(&thread),
            &sam(),
            &Prose::parse("Why a day?").unwrap(),
            &[],
        ))
        .unwrap();

        let page = block_on(screen.actions().load(&tokens(), &sam())).unwrap();

        assert_eq!(
            page.talk.thread,
            Some(FeatureThread {
                project: finch,
                work: thread
            })
        );
        assert_eq!(page.talk.lines.len(), 1);
        assert_eq!(page.talk.lines[0].speaker, Speaker::Person);
        assert_eq!(page.talk.lines[0].paragraphs, ["Why a day?"]);
        assert_eq!(page.talk.pin, Pin::Calm);
        assert_eq!(page.judged, ["No token lives longer than a day."]);
        assert_eq!(page.judged_why, "It was put on the board without a spec");
    }

    #[test]
    fn a_feature_outside_any_project_shows_what_it_is_without_a_spec() {
        let screen = Screen::new();
        screen.add("tokens");
        let page = block_on(screen.actions().load(&tokens(), &sam())).unwrap();
        assert_eq!(page.title.as_str(), "Rotate plume tokens daily");
        assert_eq!(
            page.what.as_deref(),
            Some("No token lives longer than a day.")
        );
        assert!(page.project.is_none());
        assert!(!page.has_spec);
    }

    #[test]
    fn a_feature_without_a_decision_names_the_project_it_belongs_to() {
        let mut screen = Screen::new();
        let finch: ProjectId = "finch".parse().unwrap();
        screen.projects = screen.projects.with_project(Project {
            id: finch.clone(),
            title: Title::parse("Finch").unwrap(),
            created_at: NOW,
            suspended: None,
        });
        screen.add_in("tokens", Some(&finch));
        let page = block_on(screen.actions().load(&tokens(), &sam())).unwrap();
        assert_eq!(page.project.as_deref(), Some("Finch"));
        assert!(!page.has_spec);
    }

    #[test]
    fn a_name_that_is_not_on_the_board_has_no_page() {
        let screen = Screen::new();
        assert!(matches!(
            block_on(screen.actions().load(&tokens(), &sam())),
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
            block_on(screen.actions().load(&tokens(), &sam())),
            Err(LoadFeatureError::ServerUnreachable(_))
        ));
        screen.board.fail_next(BoardApiError::BoardUnavailable);
        assert!(matches!(
            block_on(screen.actions().load(&tokens(), &sam())),
            Err(LoadFeatureError::BoardUnavailable)
        ));
        screen
            .board
            .fail_next(BoardApiError::BadResponse(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(screen.actions().load(&tokens(), &sam())),
            Err(LoadFeatureError::ServerMisbehaved(Some(_)))
        ));
        screen.board.fail_next(BoardApiError::Contended);
        assert!(matches!(
            block_on(screen.actions().load(&tokens(), &sam())),
            Err(LoadFeatureError::ServerMisbehaved(None))
        ));
    }
}
