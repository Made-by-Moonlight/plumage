#[cfg(test)]
mod designer_chat {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AnswerInChat, AnswerInChatError, ChatStore, ReadProject, SayInProject, TakeWork,
        TakeWorkError, WorkBrief,
    };
    use plumage_backend_domain::{Assignee, Lease};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        Awaited, ChatFiling, PlumeName, Project, ProjectId, Prose, Title, UnixMillis, Work, WorkId,
        WorkState,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_millis(100),
    };

    fn designer(plume: PlumeName) -> Assignee {
        Assignee {
            plume,
            repos: std::collections::BTreeSet::new(),
            tags: std::collections::BTreeSet::new(),
            explains_questions: false,
            craft: None,
        }
    }
    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work_id(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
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
        for (raw, state) in [
            ("store", WorkState::Open),
            ("tui", WorkState::Open),
            ("gui", WorkState::Open),
            ("old", WorkState::Done),
        ] {
            block_on(store.add_work(&Work {
                id: work_id(raw),
                project: project(),
                label: Title::parse(&format!("The {raw}")).unwrap(),
                state,
                waiting: None,
                archived: false,
                awaited: None,
            }))
            .unwrap();
        }
        store
    }

    fn say(store: &InMemoryItemStore, at: i64, work: &str, text: &str) {
        block_on(
            SayInProject {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
            }
            .run(
                &project(),
                Some(&work_id(work)),
                &plume("sam"),
                &prose(text),
                Vec::new(),
            ),
        )
        .unwrap();
    }

    fn take(store: &InMemoryItemStore, at: i64, by: &str) -> Option<WorkBrief> {
        block_on(
            TakeWork {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
                lease: &LEASE,
            }
            .run(&designer(plume(by))),
        )
        .unwrap()
    }

    fn answer(
        store: &InMemoryItemStore,
        at: i64,
        by: &str,
        work: &str,
    ) -> Result<plumage_kernel::ChatMessage, AnswerInChatError> {
        block_on(
            AnswerInChat {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
            }
            .run(
                &plume(by),
                &project(),
                &work_id(work),
                &prose("Here you go."),
                None,
                None,
            ),
        )
    }

    fn awaited(store: &InMemoryItemStore, work: &str) -> Option<Awaited> {
        block_on(store.project_work(&project()))
            .unwrap()
            .into_iter()
            .find(|found| found.id == work_id(work))
            .unwrap()
            .awaited
    }

    #[test]
    fn a_message_marks_its_work_and_nothing_else() {
        let store = stocked();
        say(&store, 5, "store", "hello");
        assert_eq!(
            awaited(&store, "store").unwrap().asked_at,
            UnixMillis::new(5)
        );
        assert_eq!(awaited(&store, "tui"), None);
        say(&store, 8, "store", "again");
        assert_eq!(
            awaited(&store, "store").unwrap().asked_at,
            UnixMillis::new(8)
        );
        say(&store, 9, "old", "late");
        assert_eq!(awaited(&store, "old"), None);
    }

    #[test]
    fn the_oldest_waiting_work_is_taken_with_its_brief() {
        let store = stocked();
        say(&store, 5, "tui", "first words");
        say(&store, 6, "store", "second words");
        say(&store, 7, "tui", "more on tui");
        let brief = take(&store, 20, "wren").unwrap();
        assert_eq!(brief.work.id, work_id("store"));
        assert_eq!(brief.project.id, project());
        assert_eq!(brief.messages.len(), 1);
        assert_eq!(brief.messages[0].text.as_str(), "second words");
        let others: Vec<&str> = brief.others.iter().map(|other| other.id.as_str()).collect();
        assert_eq!(others, ["tui", "gui"]);
        assert_eq!(brief.others[0].label.as_str(), "The tui");
        assert_eq!(brief.decisions.len(), 0);
        assert_eq!(brief.items.len(), 0);
        assert_eq!(brief.questions.len(), 0);
        let hold = awaited(&store, "store").unwrap().hold.unwrap();
        assert_eq!(hold.by, plume("wren"));
        assert_eq!(hold.until, UnixMillis::new(120));
        assert_eq!(take(&store, 30, "wren").unwrap().work.id, work_id("store"));
        assert_eq!(take(&store, 30, "kite").unwrap().work.id, work_id("tui"));
        assert!(take(&store, 30, "lark").is_none());
        assert_eq!(take(&store, 200, "lark").unwrap().work.id, work_id("store"));
    }

    #[test]
    fn nothing_is_taken_when_nobody_waits() {
        let store = stocked();
        assert!(take(&store, 1, "wren").is_none());
    }

    #[test]
    fn the_holder_answers_and_the_mark_clears() {
        let store = stocked();
        say(&store, 5, "store", "hello");
        take(&store, 10, "wren").unwrap();
        let said = answer(&store, 12, "wren", "store").unwrap();
        assert_eq!(said.by, plume("wren"));
        assert_eq!(awaited(&store, "store"), None);
        assert_eq!(
            block_on(store.chat_messages(&project(), Some(&work_id("store"))))
                .unwrap()
                .len(),
            2
        );
        assert!(matches!(
            answer(&store, 13, "wren", "store"),
            Err(AnswerInChatError::NotAwaited)
        ));
    }

    fn writing(store: &InMemoryItemStore, at: i64) -> Option<PlumeName> {
        block_on(
            ReadProject {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
            }
            .run(&project(), None, false),
        )
        .unwrap()
        .open
        .into_iter()
        .find(|open| open.work.id == work_id("store"))
        .unwrap()
        .designer
    }

    #[test]
    fn a_designer_is_shown_writing_from_taking_the_work_until_answering() {
        let store = stocked();
        assert_eq!(writing(&store, 4), None);
        say(&store, 5, "store", "hello");
        assert_eq!(writing(&store, 6), None);
        take(&store, 10, "wren").unwrap();
        assert_eq!(writing(&store, 11), Some(plume("wren")));
        answer(&store, 12, "wren", "store").unwrap();
        assert_eq!(writing(&store, 13), None);
    }

    #[test]
    fn a_designer_whose_hold_lapsed_is_no_longer_shown_writing() {
        let store = stocked();
        say(&store, 5, "store", "hello");
        take(&store, 10, "wren").unwrap();
        assert_eq!(writing(&store, 109), Some(plume("wren")));
        assert_eq!(writing(&store, 110), None);
    }

    #[test]
    fn a_person_writing_meanwhile_keeps_the_work_waiting() {
        let store = stocked();
        say(&store, 5, "store", "hello");
        take(&store, 10, "wren").unwrap();
        say(&store, 11, "store", "one more thing");
        answer(&store, 12, "wren", "store").unwrap();
        let left = awaited(&store, "store").unwrap();
        assert_eq!((left.asked_at, left.hold), (UnixMillis::new(11), None));
        assert_eq!(take(&store, 13, "kite").unwrap().work.id, work_id("store"));
    }

    #[test]
    fn only_the_holder_answers_and_only_known_work() {
        let store = stocked();
        say(&store, 5, "store", "hello");
        assert!(matches!(
            answer(&store, 6, "wren", "store"),
            Err(AnswerInChatError::NotHeld)
        ));
        take(&store, 10, "wren").unwrap();
        assert!(matches!(
            answer(&store, 11, "kite", "store"),
            Err(AnswerInChatError::HeldByOther { by }) if by == plume("wren")
        ));
        assert!(matches!(
            answer(&store, 11, "wren", "nope"),
            Err(AnswerInChatError::UnknownWork)
        ));
        let elsewhere = block_on(
            AnswerInChat {
                store: &store,
                clock: &FixedClock::at(UnixMillis::new(11)),
            }
            .run(
                &plume("wren"),
                &ProjectId::parse("other").unwrap(),
                &work_id("store"),
                &prose("x"),
                None,
                None,
            ),
        );
        assert!(matches!(elsewhere, Err(AnswerInChatError::UnknownProject)));
    }

    #[test]
    fn contention_and_an_unavailable_store_are_reported() {
        let store = stocked();
        say(&store, 5, "store", "hello");
        store.lose_next_updates(3);
        let taking = block_on(
            TakeWork {
                store: &store,
                clock: &FixedClock::at(UnixMillis::new(10)),
                lease: &LEASE,
            }
            .run(&designer(plume("wren"))),
        );
        assert!(matches!(taking, Err(TakeWorkError::Contended)));
        take(&store, 10, "wren").unwrap();
        store.lose_next_updates(3);
        assert!(matches!(
            answer(&store, 12, "wren", "store"),
            Err(AnswerInChatError::Contended)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            answer(&store, 12, "wren", "store"),
            Err(AnswerInChatError::Unavailable(_))
        ));
        let taking = block_on(
            TakeWork {
                store: &store,
                clock: &FixedClock::at(UnixMillis::new(10)),
                lease: &LEASE,
            }
            .run(&designer(plume("wren"))),
        );
        assert!(matches!(taking, Err(TakeWorkError::Unavailable(_))));
    }

    fn say_unfiled(store: &InMemoryItemStore, at: i64, text: &str) -> WorkId {
        block_on(
            SayInProject {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
            }
            .run(&project(), None, &plume("sam"), &prose(text), Vec::new()),
        )
        .unwrap()
        .work
    }

    fn file(
        store: &InMemoryItemStore,
        work: &WorkId,
        filing: &ChatFiling,
    ) -> Result<plumage_kernel::ChatMessage, AnswerInChatError> {
        block_on(
            AnswerInChat {
                store,
                clock: &FixedClock::at(UnixMillis::new(30)),
            }
            .run(
                &plume("wren"),
                &project(),
                work,
                &prose("Filed it."),
                Some(filing),
                None,
            ),
        )
    }

    fn work_ids(store: &InMemoryItemStore) -> Vec<String> {
        block_on(store.project_work(&project()))
            .unwrap()
            .iter()
            .map(|found| found.id.to_string())
            .collect()
    }

    #[test]
    fn a_message_naming_no_work_is_kept_at_once_and_waits_for_the_designer() {
        let store = stocked();
        let first = say_unfiled(&store, 5, "a new idea");
        let second = say_unfiled(&store, 5, "another idea");
        assert!(first.is_unfiled() && second.is_unfiled());
        assert_ne!(first, second);
        assert_eq!(
            awaited(&store, first.as_str()).unwrap().asked_at,
            UnixMillis::new(5)
        );
        let brief = take(&store, 10, "wren").unwrap();
        assert_eq!(brief.work.id, first);
        assert_eq!(brief.messages[0].text.as_str(), "a new idea");
        let others: Vec<&str> = brief.others.iter().map(|other| other.id.as_str()).collect();
        assert_eq!(others, ["store", "tui", "gui"]);
    }

    #[test]
    fn the_designer_files_an_unfiled_message_under_new_work_and_answers_there() {
        let store = stocked();
        let unfiled = say_unfiled(&store, 5, "a new idea");
        take(&store, 10, "wren").unwrap();
        let said = file(
            &store,
            &unfiled,
            &ChatFiling::New(Title::parse("Dark mode").unwrap()),
        )
        .unwrap();
        assert_eq!(said.work, work_id("dark-mode"));
        assert_eq!(
            work_ids(&store),
            ["store", "tui", "gui", "old", "dark-mode"]
        );
        assert_eq!(awaited(&store, "dark-mode"), None);
        let texts: Vec<String> = block_on(store.chat_messages(&project(), Some(&said.work)))
            .unwrap()
            .iter()
            .map(|message| message.text.to_string())
            .collect();
        assert_eq!(texts, ["a new idea", "Filed it."]);
    }

    #[test]
    fn a_reply_in_a_thread_and_the_designers_answer_stay_in_it() {
        let store = stocked();
        let thread = say_unfiled(&store, 5, "about the tui");
        let other = say_unfiled(&store, 8, "about the gui");
        say(&store, 7, thread.as_str(), "and more");
        take(&store, 10, "wren").unwrap();
        let said = file(
            &store,
            &thread,
            &ChatFiling::New(Title::parse("Tui talk").unwrap()),
        )
        .unwrap();
        assert_eq!(said.work, work_id("tui-talk"));
        let texts = |work: &WorkId| -> Vec<String> {
            block_on(store.chat_messages(&project(), Some(work)))
                .unwrap()
                .iter()
                .map(|message| message.text.to_string())
                .collect()
        };
        assert_eq!(
            texts(&said.work),
            ["about the tui", "and more", "Filed it."]
        );
        assert_eq!(texts(&other), ["about the gui"]);
        assert_eq!(texts(&work_id("tui")), Vec::<String>::new());
    }

    #[test]
    fn the_designer_titles_a_thread_once_and_cannot_file_under_other_work() {
        let store = stocked();
        say(&store, 40, "tui", "more");
        take(&store, 41, "wren").unwrap();
        assert!(matches!(
            file(
                &store,
                &work_id("tui"),
                &ChatFiling::New(Title::parse("Gui").unwrap())
            ),
            Err(AnswerInChatError::AlreadyFiled)
        ));
        assert_eq!(work_ids(&store), ["store", "tui", "gui", "old"]);
    }
}
