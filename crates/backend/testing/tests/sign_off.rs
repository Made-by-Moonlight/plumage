#[cfg(test)]
mod sign_off {
    use std::collections::BTreeSet;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AddItem, AnswerInChat, AssignItem, ChatStore, ListBoard, ListSignOffs, ListSignOffsError,
        NewItem, PresenceStore, ReadProject, Reply, SayInProject, SignOffDesign,
        SignOffDesignError, TakeWork, UsageStore,
    };
    use plumage_backend_domain::{Assignee, Brief, DefaultChecks, Lease, Links, Task};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        ChatMessage, CheckCommand, Design, DesignWait, ItemLevel, ItemName, Line, Outcome,
        PlumeName, PlumePresence, PlumeRole, Project, ProjectId, Prose, RepoName, StepKind, Title,
        UnixMillis, Work, WorkId, WorkState,
    };

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn name(raw: &str) -> Line {
        Line::parse(raw).unwrap()
    }

    fn person(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn stocked() -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        block_on(store.add_project(&Project {
            id: project(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        }))
        .unwrap();
        let work = WorkId::parse("login").unwrap();
        block_on(store.add_work(&Work {
            id: work.clone(),
            project: project(),
            label: Title::parse("Login").unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }))
        .unwrap();
        for (at, pages) in [
            (10, ["login", "home"].as_slice()),
            (20, ["login"].as_slice()),
        ] {
            let designs: Vec<Design> = pages
                .iter()
                .map(|page| Design::parse(&name(page), "<p>x</p>").unwrap())
                .collect();
            block_on(store.file_designed_message(
                &project(),
                &ChatMessage {
                    work: work.clone(),
                    by: person("wren-for-sam"),
                    at: UnixMillis::new(at),
                    text: Prose::parse("Here.").unwrap(),
                    images: Vec::new(),
                    told: None,
                },
                &designs,
            ))
            .unwrap();
        }
        block_on(store.note_plume(&PlumePresence {
            plume: person("kite"),
            role: PlumeRole::Builder,
            repos: BTreeSet::new(),
            tags: BTreeSet::new(),
            asked_at: UnixMillis::new(5),
            craft: None,
        }))
        .unwrap();
        store
    }

    fn sign(
        store: &InMemoryItemStore,
        design: &str,
        version: Option<u32>,
        by: &str,
    ) -> Result<plumage_kernel::SignOff, SignOffDesignError> {
        block_on(
            SignOffDesign {
                store,
                clock: &FixedClock::at(UnixMillis::new(99)),
            }
            .run(&project(), &name(design), version, &person(by)),
        )
    }

    fn signed(store: &InMemoryItemStore) -> Vec<(String, u32, String)> {
        block_on(ListSignOffs { store }.run(&project()))
            .unwrap()
            .iter()
            .map(|s| {
                (
                    s.name.as_str().to_owned(),
                    s.version,
                    s.by.as_str().to_owned(),
                )
            })
            .collect()
    }

    #[test]
    fn a_person_signs_off_a_version_and_it_is_recorded_with_who_and_when() {
        let store = stocked();
        let made = sign(&store, "login", Some(1), "sam").unwrap();
        assert_eq!(made.at, UnixMillis::new(99));
        assert_eq!(signed(&store), [("login".into(), 1, "sam".into())]);
    }

    #[test]
    fn without_a_version_it_is_the_latest_and_a_later_pick_takes_its_place() {
        let store = stocked();
        sign(&store, "login", None, "sam").unwrap();
        assert_eq!(signed(&store), [("login".into(), 2, "sam".into())]);
        sign(&store, "login", Some(1), "ann").unwrap();
        assert_eq!(signed(&store), [("login".into(), 1, "ann".into())]);
        sign(&store, "home", None, "sam").unwrap();
        assert_eq!(signed(&store).len(), 2);
    }

    #[test]
    fn designers_and_plumes_are_refused() {
        let store = stocked();
        for by in ["wren-for-sam", "kite"] {
            assert!(matches!(
                sign(&store, "login", None, by),
                Err(SignOffDesignError::NotAPerson { .. })
            ));
        }
        assert_eq!(signed(&store).len(), 0);
    }

    #[test]
    fn says_what_is_not_there() {
        let store = stocked();
        assert!(matches!(
            sign(&store, "login", Some(3), "sam"),
            Err(SignOffDesignError::UnknownDesign)
        ));
        let elsewhere = ProjectId::parse("elsewhere").unwrap();
        assert!(matches!(
            block_on(
                SignOffDesign {
                    store: &store,
                    clock: &FixedClock::at(UnixMillis::new(1)),
                }
                .run(&elsewhere, &name("login"), None, &person("sam"))
            ),
            Err(SignOffDesignError::UnknownProject)
        ));
        assert!(matches!(
            block_on(ListSignOffs { store: &store }.run(&elsewhere)),
            Err(ListSignOffsError::UnknownProject)
        ));
    }

    #[test]
    fn says_so_when_the_store_is_unavailable() {
        let store = stocked();
        store.set_unavailable(true);
        assert!(matches!(
            sign(&store, "login", None, "sam"),
            Err(SignOffDesignError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(ListSignOffs { store: &store }.run(&project())),
            Err(ListSignOffsError::Unavailable(_))
        ));
    }

    #[test]
    fn words_in_the_chat_sign_off_and_other_words_do_nothing() {
        let store = stocked();
        let words = |text: &str, by: &str| {
            block_on(
                SignOffDesign {
                    store: &store,
                    clock: &FixedClock::at(UnixMillis::new(7)),
                }
                .run_words(&project(), &person(by), text),
            )
        };
        assert!(words("looks nice", "sam").unwrap().is_none());
        assert!(words("sign off nothing v1", "sam").unwrap().is_none());
        assert!(matches!(
            words("sign off login", "kite"),
            Err(SignOffDesignError::NotAPerson { .. })
        ));
        let made = words("Sign off login v1.", "sam").unwrap().unwrap();
        assert_eq!((made.version, made.at), (1, UnixMillis::new(7)));
        assert_eq!(signed(&store), [("login".into(), 1, "sam".into())]);
    }

    fn waiting_designs(store: &InMemoryItemStore) -> Vec<(String, u32)> {
        let view = block_on(
            ReadProject {
                store,
                clock: &FixedClock::at(UnixMillis::new(100)),
            }
            .run(&project(), None, false),
        )
        .unwrap();
        view.open
            .iter()
            .flat_map(|open| &open.awaiting_sign_off)
            .map(|version| (version.name.as_str().to_owned(), version.version))
            .collect()
    }

    #[test]
    fn a_thread_shows_each_design_awaiting_sign_off_until_a_person_signs_it_off() {
        let store = stocked();
        assert_eq!(
            waiting_designs(&store),
            [("home".to_owned(), 1), ("login".to_owned(), 2)]
        );
        sign(&store, "login", None, "sam").unwrap();
        assert_eq!(waiting_designs(&store), [("home".to_owned(), 1)]);
        sign(&store, "home", None, "sam").unwrap();
        assert_eq!(waiting_designs(&store), Vec::<(String, u32)>::new());
    }

    fn draw_again(store: &InMemoryItemStore, at: i64) {
        block_on(store.file_designed_message(
            &project(),
            &ChatMessage {
                work: WorkId::parse("login").unwrap(),
                by: person("wren-for-sam"),
                at: UnixMillis::new(at),
                text: Prose::parse("Again.").unwrap(),
                images: Vec::new(),
                told: None,
            },
            &[Design::parse(&name("login"), "<p>y</p>").unwrap()],
        ))
        .unwrap();
    }

    fn waiting_items(store: &InMemoryItemStore) -> Vec<String> {
        let clock = FixedClock::at(UnixMillis::new(300));
        block_on(
            ListBoard {
                store,
                clock: &clock,
            }
            .run(),
        )
        .unwrap()
        .awaiting_design
        .iter()
        .map(ToString::to_string)
        .collect()
    }

    #[test]
    fn a_new_version_of_a_signed_off_design_makes_work_on_it_wait_for_a_new_sign_off() {
        let store = stocked();
        let wait = DesignWait {
            project: project(),
            name: name("login"),
        };
        let add = AddItem {
            store: &store,
            clock: &FixedClock::at(UnixMillis::new(50)),
            default_checks: &DefaultChecks::default(),
        };
        block_on(add.run(NewItem {
            name: ItemName::parse("build-login").unwrap(),
            title: Title::parse("Build the login").unwrap(),
            task: Task::Work,
            level: ItemLevel::Standard,
            tags: BTreeSet::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("The login works as drawn.").unwrap()),
                ..Brief::default()
            },
            links: Links {
                design: Some(wait),
                ..Links::default()
            },
        }))
        .unwrap();
        assert_eq!(waiting_items(&store), ["build-login"]);

        sign(&store, "login", None, "sam").unwrap();
        assert_eq!(waiting_items(&store), Vec::<String>::new());

        draw_again(&store, 150);
        assert_eq!(waiting_items(&store), ["build-login"]);
        assert_eq!(signed(&store), [("login".to_owned(), 2, "sam".to_owned())]);

        let later = FixedClock::at(UnixMillis::new(200));
        block_on(
            SignOffDesign {
                store: &store,
                clock: &later,
            }
            .run(&project(), &name("login"), None, &person("sam")),
        )
        .unwrap();
        assert_eq!(waiting_items(&store), Vec::<String>::new());
        assert_eq!(signed(&store), [("login".to_owned(), 3, "sam".to_owned())]);
    }

    fn add_build_login(store: &InMemoryItemStore) {
        let add = AddItem {
            store,
            clock: &FixedClock::at(UnixMillis::new(50)),
            default_checks: &DefaultChecks::default(),
        };
        block_on(add.run(NewItem {
            name: ItemName::parse("build-login").unwrap(),
            title: Title::parse("Build the login").unwrap(),
            task: Task::Work,
            level: ItemLevel::Standard,
            tags: BTreeSet::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("The login works as drawn.").unwrap()),
                repo: Some(RepoName::parse("plumage").unwrap()),
                checks: vec![CheckCommand::parse("just test").unwrap()],
                ..Brief::default()
            },
            links: Links {
                design: Some(DesignWait {
                    project: project(),
                    name: name("login"),
                }),
                ..Links::default()
            },
        }))
        .unwrap();
    }

    fn designer_draws_again(store: &InMemoryItemStore, at: i64) {
        let clock = |at| FixedClock::at(UnixMillis::new(at));
        block_on(
            SayInProject {
                store,
                clock: &clock(at),
            }
            .run(
                &project(),
                Some(&WorkId::parse("login").unwrap()),
                &person("sam"),
                &Prose::parse("Draw it again.").unwrap(),
                Vec::new(),
            ),
        )
        .unwrap();
        let designer = Assignee {
            plume: person("wren-for-sam"),
            repos: BTreeSet::new(),
            tags: BTreeSet::new(),
            explains_questions: false,
            craft: None,
        };
        block_on(
            TakeWork {
                store,
                clock: &clock(at),
                lease: &Lease {
                    ttl: std::time::Duration::from_millis(1000),
                },
            }
            .run(&designer),
        )
        .unwrap();
        block_on(
            AnswerInChat {
                store,
                clock: &clock(at + 1),
            }
            .run_reply(
                &designer.plume,
                &project(),
                &WorkId::parse("login").unwrap(),
                &Reply {
                    text: &Prose::parse("Again.").unwrap(),
                    filing: None,
                    proposed: None,
                    designs: vec![Design::parse(&name("login"), "<p>y</p>").unwrap()],
                    settling: None,
                },
            ),
        )
        .unwrap();
    }

    fn builder_takes(store: &InMemoryItemStore, at: i64) -> Option<String> {
        let clock = FixedClock::at(UnixMillis::new(at));
        block_on(
            AssignItem {
                store,
                clock: &clock,
                lease: Lease {
                    ttl: std::time::Duration::from_millis(1000),
                },
            }
            .run(&Assignee {
                plume: person("kite"),
                repos: [RepoName::parse("plumage").unwrap()].into(),
                tags: BTreeSet::new(),
                explains_questions: false,
                craft: None,
            }),
        )
        .unwrap()
        .map(|item| item.name.to_string())
    }

    fn open_steps(store: &InMemoryItemStore) -> Vec<StepKind> {
        block_on(store.marked_steps(&ItemName::parse("build-login").unwrap()))
            .unwrap()
            .iter()
            .filter(|step| step.ended_at.is_none())
            .map(|step| step.kind)
            .collect()
    }

    #[test]
    fn a_designer_drawing_a_signed_off_design_again_takes_untaken_work_off_offer_until_signed() {
        let store = stocked();
        add_build_login(&store);
        sign(&store, "login", None, "sam").unwrap();
        assert_eq!(open_steps(&store), [StepKind::Waiting]);

        designer_draws_again(&store, 200);

        assert_eq!(open_steps(&store), [StepKind::WaitingForPerson]);
        assert_eq!(builder_takes(&store, 300), None);
        assert_eq!(signed(&store), [("login".to_owned(), 2, "sam".to_owned())]);

        block_on(
            SignOffDesign {
                store: &store,
                clock: &FixedClock::at(UnixMillis::new(400)),
            }
            .run(&project(), &name("login"), None, &person("sam")),
        )
        .unwrap();

        assert_eq!(open_steps(&store), [StepKind::Waiting]);
        assert_eq!(builder_takes(&store, 500).as_deref(), Some("build-login"));
    }
}
