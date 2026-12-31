#[cfg(test)]
mod designer_keep {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        ChatStore, KeepChatReply, KeepChatReplyError, ReadWorkBrief, ReadWorkBriefError,
        SayInProject, TakeWork, WorkBrief,
    };
    use plumage_backend_domain::{Assignee, Lease};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        Awaited, PlumeName, Project, ProjectId, Prose, Title, UnixMillis, Work, WorkId, WorkState,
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

    fn stocked() -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        block_on(store.add_project(&Project {
            id: project(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        }))
        .unwrap();
        for raw in ["store", "tui"] {
            block_on(store.add_work(&Work {
                id: work_id(raw),
                project: project(),
                label: Title::parse(&format!("The {raw}")).unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            }))
            .unwrap();
        }
        store
    }

    fn say(store: &InMemoryItemStore, at: i64, work: &str) {
        block_on(
            SayInProject {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
            }
            .run(
                &project(),
                Some(&work_id(work)),
                &plume("sam"),
                &Prose::parse("hello").unwrap(),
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

    fn keep(
        store: &InMemoryItemStore,
        at: i64,
        by: &str,
        work: &str,
        let_go: bool,
    ) -> Result<(), KeepChatReplyError> {
        keep_in(store, at, by, &project(), &work_id(work), let_go)
    }

    fn keep_in(
        store: &InMemoryItemStore,
        at: i64,
        by: &str,
        project: &ProjectId,
        work: &WorkId,
        let_go: bool,
    ) -> Result<(), KeepChatReplyError> {
        block_on(
            KeepChatReply {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
                lease: &LEASE,
            }
            .run(&plume(by), project, work, let_go),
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
    fn keeping_moves_the_end_of_the_lease_on() {
        let store = stocked();
        say(&store, 5, "store");
        take(&store, 10, "kite").unwrap();
        keep(&store, 60, "kite", "store", false).unwrap();
        let hold = awaited(&store, "store").unwrap().hold.unwrap();
        assert_eq!(hold.since, UnixMillis::new(10));
        assert_eq!(hold.until, UnixMillis::new(160));
    }

    #[test]
    fn letting_go_frees_the_work_for_the_next_take() {
        let store = stocked();
        say(&store, 5, "store");
        take(&store, 10, "kite").unwrap();
        keep(&store, 20, "kite", "store", true).unwrap();
        assert_eq!(awaited(&store, "store").unwrap().hold, None);
        assert!(take(&store, 30, "wren").is_some());
    }

    #[test]
    fn nobody_keeps_what_nobody_waits_for() {
        let store = stocked();
        assert!(matches!(
            keep(&store, 20, "kite", "store", false),
            Err(KeepChatReplyError::NotAwaited)
        ));
    }

    #[test]
    fn nobody_keeps_what_nobody_holds() {
        let store = stocked();
        say(&store, 5, "store");
        assert!(matches!(
            keep(&store, 20, "kite", "store", false),
            Err(KeepChatReplyError::NotHeld)
        ));
    }

    #[test]
    fn another_designer_cannot_keep_it() {
        let store = stocked();
        say(&store, 5, "store");
        take(&store, 10, "kite").unwrap();
        match keep(&store, 20, "wren", "store", false) {
            Err(KeepChatReplyError::HeldByOther { by }) => assert_eq!(by, plume("kite")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn keeping_names_what_is_unknown() {
        let store = stocked();
        assert!(matches!(
            keep_in(
                &store,
                1,
                "kite",
                &ProjectId::parse("other").unwrap(),
                &work_id("store"),
                false
            ),
            Err(KeepChatReplyError::UnknownProject)
        ));
        assert!(matches!(
            keep(&store, 1, "kite", "nowhere", false),
            Err(KeepChatReplyError::UnknownWork)
        ));
    }

    #[test]
    fn a_brief_is_read_without_taking_the_work() {
        let store = stocked();
        say(&store, 5, "store");
        let brief =
            block_on(ReadWorkBrief { store: &store }.run(&project(), &work_id("store"))).unwrap();
        assert_eq!(brief.work.id, work_id("store"));
        assert_eq!(brief.messages.len(), 1);
        assert_eq!(brief.others.len(), 1);
        assert_eq!(awaited(&store, "store").unwrap().hold, None);
    }

    #[test]
    fn a_brief_names_what_is_unknown() {
        let store = stocked();
        assert!(matches!(
            block_on(
                ReadWorkBrief { store: &store }
                    .run(&ProjectId::parse("other").unwrap(), &work_id("store"))
            ),
            Err(ReadWorkBriefError::UnknownProject)
        ));
        assert!(matches!(
            block_on(ReadWorkBrief { store: &store }.run(&project(), &work_id("nowhere"))),
            Err(ReadWorkBriefError::UnknownWork)
        ));
    }

    #[test]
    fn contention_and_an_unavailable_store_are_reported() {
        let store = stocked();
        say(&store, 5, "store");
        take(&store, 10, "kite").unwrap();
        store.lose_next_updates(3);
        assert!(matches!(
            keep(&store, 20, "kite", "store", false),
            Err(KeepChatReplyError::Contended)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            keep(&store, 20, "kite", "store", false),
            Err(KeepChatReplyError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(ReadWorkBrief { store: &store }.run(&project(), &work_id("store"))),
            Err(ReadWorkBriefError::Unavailable(_))
        ));
    }
}
