#[cfg(test)]
mod project_chat {
    use std::collections::BTreeSet;

    use futures_executor::block_on;
    use plumage_backend_app::{
        BrainStore, ChatStore, Keeping, NewThread, ReadProject, ReadProjectError, RecordDecision,
        RemoveProject, RemoveProjectError, RemoveWork, SayInProject, SayInProjectError,
        StartThread, WriteBrainError,
    };
    use plumage_backend_domain::EntryKind;
    use plumage_backend_testing::{FixedClock, InMemoryBrainStore, InMemoryItemStore};
    use plumage_kernel::{
        ChatMessage, CommitId, EntryName, ItemName, Line, PlumeName, Project, ProjectId, Prose,
        RepoName, Ruling, Title, UnixMillis, Work, WorkId, WorkState,
    };

    fn clock() -> FixedClock {
        FixedClock::at(UnixMillis::new(10))
    }

    fn project(raw: &str) -> ProjectId {
        ProjectId::parse(raw).unwrap()
    }

    fn work_id(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn plume() -> PlumeName {
        PlumeName::parse("wren").unwrap()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    fn keeping() -> Keeping {
        Keeping {
            repo: RepoName::parse("made-by-moonlight/plumage").unwrap(),
            commit: CommitId::parse(&"a".repeat(40)).unwrap(),
            author: plumage_backend_app::Author {
                plume: plume(),
                item: ItemName::parse("project-chat-use-cases").unwrap(),
                model: Line::parse("claude").unwrap(),
            },
        }
    }

    fn work(project: &ProjectId, raw: &str, state: WorkState) -> Work {
        Work {
            id: work_id(raw),
            project: project.clone(),
            label: Title::parse(raw).unwrap(),
            state,
            waiting: None,
        }
    }

    fn stocked(raw: &str) -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        let id = project(raw);
        block_on(store.add_project(&Project {
            id: id.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
        }))
        .unwrap();
        block_on(store.add_work(&work(&id, "store", WorkState::Open))).unwrap();
        block_on(store.add_work(&work(&id, "tui", WorkState::Done))).unwrap();
        store
    }

    fn say(store: &InMemoryItemStore, project: &ProjectId, work: &str, text: &str) {
        block_on(
            SayInProject {
                store,
                clock: &clock(),
            }
            .run(project, &work_id(work), &plume(), &prose(text)),
        )
        .unwrap();
    }

    fn brain() -> InMemoryBrainStore<FixedClock> {
        InMemoryBrainStore::new(clock())
    }

    fn kept_names(brain: &InMemoryBrainStore<FixedClock>) -> Vec<String> {
        block_on(brain.brain())
            .unwrap()
            .entries
            .iter()
            .map(|kept| kept.name.to_string())
            .collect()
    }

    #[test]
    fn saying_files_the_message_under_work_the_project_has() {
        let store = stocked("plumage");
        let id = project("plumage");
        let say_in = SayInProject {
            store: &store,
            clock: &clock(),
        };

        let said = block_on(say_in.run(&id, &work_id("store"), &plume(), &prose("hello"))).unwrap();

        assert_eq!(said.at, UnixMillis::new(10));
        assert_eq!(
            block_on(store.chat_messages(&id, None)).unwrap(),
            vec![said]
        );
        assert!(matches!(
            block_on(say_in.run(&id, &work_id("gui"), &plume(), &prose("x"))),
            Err(SayInProjectError::UnknownWork)
        ));
        assert!(matches!(
            block_on(say_in.run(&project("other"), &work_id("store"), &plume(), &prose("x"))),
            Err(SayInProjectError::UnknownProject)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(say_in.run(&id, &work_id("store"), &plume(), &prose("x"))),
            Err(SayInProjectError::Unavailable(_))
        ));
    }

    #[test]
    fn reading_lists_open_work_and_filters_the_chat_by_work() {
        let store = stocked("plumage");
        let id = project("plumage");
        say(&store, &id, "store", "one");
        say(&store, &id, "tui", "two");
        say(&store, &id, "store", "three");
        let read = ReadProject {
            store: &store,
            clock: &clock(),
        };

        let whole = block_on(read.run(&id, None)).unwrap();
        assert_eq!(whole.open.len(), 1);
        assert_eq!(whole.open[0].work.id, work_id("store"));
        assert_eq!(whole.open[0].asked, None);
        assert_eq!(whole.messages.len(), 3);

        let done = block_on(read.run(&id, Some(&work_id("tui")))).unwrap();
        assert_eq!(done.messages.len(), 1);
        assert_eq!(done.messages[0].text.as_str(), "two");

        assert!(matches!(
            block_on(read.run(&id, Some(&work_id("gui")))),
            Err(ReadProjectError::UnknownWork)
        ));
        assert!(matches!(
            block_on(read.run(&project("other"), None)),
            Err(ReadProjectError::UnknownProject)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(read.run(&id, None)),
            Err(ReadProjectError::Unavailable(_))
        ));
    }

    #[test]
    fn removing_work_keeps_a_summary_and_drops_its_messages() {
        let store = stocked("plumage");
        let id = project("plumage");
        say(&store, &id, "store", "one");
        say(&store, &id, "tui", "two");
        let brain = brain();
        let remove = RemoveWork {
            store: &store,
            brain: &brain,
            clock: &clock(),
        };

        block_on(remove.run(&id, &work_id("store"), &keeping())).unwrap();

        assert_eq!(kept_names(&brain), vec!["plumage-store-summary"]);
        let left: Vec<ChatMessage> = block_on(store.chat_messages(&id, None)).unwrap();
        assert_eq!(left.len(), 1);
        assert!(matches!(
            block_on(remove.run(&id, &work_id("store"), &keeping())),
            Err(RemoveProjectError::UnknownWork)
        ));
        assert!(matches!(
            block_on(remove.run(&project("other"), &work_id("store"), &keeping())),
            Err(RemoveProjectError::UnknownProject)
        ));
    }

    fn decide(store: &InMemoryItemStore, work: &str, why: &str) {
        let clock = clock();
        let thread = block_on(
            StartThread {
                store,
                clock: &clock,
            }
            .run(NewThread {
                title: Some(Title::parse(work).unwrap()),
                tags: BTreeSet::new(),
                repo: None,
                reads: BTreeSet::new(),
                by: plume(),
                first: None,
                follows: BTreeSet::new(),
            }),
        )
        .unwrap();
        let ruling = Ruling {
            decided: Line::parse("Chat by project").unwrap(),
            why: prose(why),
            considered: Vec::new(),
        };
        block_on(
            RecordDecision {
                store,
                clock: &clock,
            }
            .run(&thread.id, &plume(), &ruling),
        )
        .unwrap();
    }

    #[test]
    fn removing_a_project_keeps_its_decisions_and_a_summary() {
        let store = stocked("plumage");
        let id = project("plumage");
        say(&store, &id, "store", "one");
        decide(&store, "store", "One chat is easier to follow.");
        let brain = brain();

        block_on(
            RemoveProject {
                store: &store,
                brain: &brain,
                clock: &clock(),
            }
            .run(&id, &keeping()),
        )
        .unwrap();

        assert_eq!(kept_names(&brain), vec!["plumage-summary", "store-d1"]);
        let kept = block_on(brain.brain()).unwrap();
        let decision = kept.entries[1].entry.as_ref().unwrap();
        assert_eq!(decision.kind, EntryKind::Decision);
        assert!(decision.text.as_str().contains("One chat is easier"));
        assert_eq!(block_on(store.projects()).unwrap(), Vec::new());
        assert_eq!(
            block_on(store.chat_messages(&id, None)).unwrap(),
            Vec::new()
        );
    }

    #[test]
    fn removing_work_keeps_its_decisions_and_a_summary() {
        let store = stocked("plumage");
        let id = project("plumage");
        decide(&store, "store", "One chat is easier to follow.");
        let brain = brain();

        block_on(
            RemoveWork {
                store: &store,
                brain: &brain,
                clock: &clock(),
            }
            .run(&id, &work_id("store"), &keeping()),
        )
        .unwrap();

        assert_eq!(
            kept_names(&brain),
            vec!["plumage-store-summary", "store-d1"]
        );
    }

    #[test]
    fn a_project_without_a_decision_keeps_only_its_summary() {
        let store = stocked("plumage");
        let brain = brain();

        block_on(
            RemoveProject {
                store: &store,
                brain: &brain,
                clock: &clock(),
            }
            .run(&project("plumage"), &keeping()),
        )
        .unwrap();

        assert_eq!(kept_names(&brain), vec!["plumage-summary"]);
    }

    #[test]
    fn what_the_brain_refuses_leaves_the_project_in_place() {
        let store = stocked("plumage");
        decide(&store, "store", &"Long reasons. ".repeat(60));
        let brain = brain();
        let remove = RemoveProject {
            store: &store,
            brain: &brain,
            clock: &clock(),
        };

        assert!(matches!(
            block_on(remove.run(&project("plumage"), &keeping())),
            Err(RemoveProjectError::Brain(WriteBrainError::TooLong { .. }))
        ));
        assert_eq!(block_on(store.projects()).unwrap().len(), 1);
    }

    #[test]
    fn what_cannot_be_named_or_worded_is_refused() {
        let long = "a".repeat(63);
        let store = stocked(&long);
        let brain = brain();
        assert!(matches!(
            block_on(
                RemoveProject {
                    store: &store,
                    brain: &brain,
                    clock: &clock(),
                }
                .run(&project(&long), &keeping())
            ),
            Err(RemoveProjectError::Unnameable(_))
        ));

        let store = stocked("plumage");
        decide(&store, "store", &"w".repeat(9_999));
        assert!(matches!(
            block_on(
                RemoveProject {
                    store: &store,
                    brain: &brain,
                    clock: &clock(),
                }
                .run(&project("plumage"), &keeping())
            ),
            Err(RemoveProjectError::Unwordable(_))
        ));
    }

    #[test]
    fn removing_names_a_missing_project_and_an_unavailable_store() {
        let store = stocked("plumage");
        let brain = brain();
        let remove = RemoveProject {
            store: &store,
            brain: &brain,
            clock: &clock(),
        };

        assert!(matches!(
            block_on(remove.run(&project("other"), &keeping())),
            Err(RemoveProjectError::UnknownProject)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(remove.run(&project("plumage"), &keeping())),
            Err(RemoveProjectError::Unavailable(_))
        ));
    }

    #[test]
    fn a_project_names_its_summary_after_itself() {
        assert_eq!(
            EntryName::parse("plumage-summary").unwrap().as_str(),
            "plumage-summary"
        );
    }
}
