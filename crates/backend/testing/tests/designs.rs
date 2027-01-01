#[cfg(test)]
mod designs {
    use futures_executor::block_on;
    use plumage_backend_app::{
        AnswerInChat, AnswerInChatError, ChatStore, KeepPreview, KeepPreviewError, ListDesigns,
        ListDesignsError, ListPreviewed, ListPreviewedError, ReadDesign, ReadDesignError,
        ReadPreview, ReadPreviewError, Reply, SayInProject, TakeWork,
    };
    use plumage_backend_domain::{Assignee, Lease};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        Design, DesignPreview, DesignVersion, Line, PlumeName, Preview, PreviewFailure, Project,
        ProjectId, Prose, Title, UnixMillis, Work, WorkId, WorkState,
    };

    const LEASE: Lease = Lease {
        ttl: std::time::Duration::from_millis(100),
    };

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work() -> WorkId {
        WorkId::parse("login").unwrap()
    }

    fn wren() -> PlumeName {
        PlumeName::parse("wren").unwrap()
    }

    fn name(raw: &str) -> Line {
        Line::parse(raw).unwrap()
    }

    fn page(raw: &str, html: &str) -> Design {
        Design::parse(&name(raw), html).unwrap()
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
        block_on(store.add_work(&Work {
            id: work(),
            project: project(),
            label: Title::parse("Login").unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }))
        .unwrap();
        store
    }

    fn answer(
        store: &InMemoryItemStore,
        at: i64,
        designs: Vec<Design>,
    ) -> Result<Vec<DesignVersion>, AnswerInChatError> {
        block_on(
            SayInProject {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
            }
            .run(
                &project(),
                Some(&work()),
                &PlumeName::parse("sam").unwrap(),
                &Prose::parse("draw it").unwrap(),
                Vec::new(),
            ),
        )
        .unwrap();
        block_on(
            TakeWork {
                store,
                clock: &FixedClock::at(UnixMillis::new(at)),
                lease: &LEASE,
            }
            .run(&Assignee {
                plume: wren(),
                repos: std::collections::BTreeSet::new(),
                tags: std::collections::BTreeSet::new(),
                explains_questions: false,
                craft: None,
            }),
        )
        .unwrap();
        let text = Prose::parse("Here it is.").unwrap();
        block_on(
            AnswerInChat {
                store,
                clock: &FixedClock::at(UnixMillis::new(at + 1)),
            }
            .run_reply(
                &wren(),
                &project(),
                &work(),
                &Reply {
                    text: &text,
                    filing: None,
                    proposed: None,
                    designs,
                    settling: None,
                },
            ),
        )
        .map(|answered| answered.designs)
    }

    fn read(
        store: &InMemoryItemStore,
        design: &str,
        version: Option<u32>,
    ) -> Result<plumage_kernel::KeptDesign, ReadDesignError> {
        block_on(ReadDesign { store }.run(&project(), &name(design), version))
    }

    #[test]
    fn an_answer_keeps_each_page_as_the_next_version_and_earlier_ones_stay() {
        let store = stocked();
        let first = answer(&store, 10, vec![page("login", "<p>one</p>")]).unwrap();
        let second = answer(
            &store,
            20,
            vec![page("login", "<p>two</p>"), page("home", "<p>home</p>")],
        )
        .unwrap();

        assert_eq!(first.iter().map(|v| v.version).collect::<Vec<_>>(), [1]);
        assert_eq!(second.iter().map(|v| v.version).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(read(&store, "login", None).unwrap().html, "<p>two</p>");
        assert_eq!(read(&store, "login", Some(1)).unwrap().html, "<p>one</p>");
        let kept = read(&store, "login", Some(2)).unwrap();
        assert_eq!(kept.version.by, wren());
        assert_eq!(kept.version.at, UnixMillis::new(21));
        assert_eq!(read(&store, "home", None).unwrap().html, "<p>home</p>");
    }

    #[test]
    fn lists_every_version_by_name() {
        let store = stocked();
        answer(&store, 10, vec![page("login", "<p>one</p>")]).unwrap();
        answer(&store, 20, vec![page("login", "<p>two</p>")]).unwrap();
        let listed = block_on(ListDesigns { store: &store }.run(&project())).unwrap();
        assert_eq!(
            listed
                .iter()
                .map(|v| (v.name.as_str(), v.version))
                .collect::<Vec<_>>(),
            [("login", 1), ("login", 2)]
        );
    }

    #[test]
    fn says_what_is_not_there() {
        let store = stocked();
        answer(&store, 10, vec![page("login", "<p>one</p>")]).unwrap();
        assert!(matches!(
            read(&store, "login", Some(2)),
            Err(ReadDesignError::UnknownDesign)
        ));
        assert!(matches!(
            read(&store, "nothing", None),
            Err(ReadDesignError::UnknownDesign)
        ));
        let elsewhere = ProjectId::parse("elsewhere").unwrap();
        assert!(matches!(
            block_on(ReadDesign { store: &store }.run(&elsewhere, &name("login"), None)),
            Err(ReadDesignError::UnknownProject)
        ));
        assert!(matches!(
            block_on(ListDesigns { store: &store }.run(&elsewhere)),
            Err(ListDesignsError::UnknownProject)
        ));
    }

    #[test]
    fn says_so_when_the_store_is_unavailable() {
        let store = stocked();
        store.set_unavailable(true);
        assert!(matches!(
            read(&store, "login", None),
            Err(ReadDesignError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(ListDesigns { store: &store }.run(&project())),
            Err(ListDesignsError::Unavailable(_))
        ));
    }

    fn failed(version: u32) -> DesignPreview {
        DesignPreview {
            name: name("login"),
            version,
            preview: Preview::Failed(PreviewFailure::new(
                &project(),
                &name("login"),
                version,
                "no browser",
            )),
        }
    }

    fn keep(store: &InMemoryItemStore, preview: &DesignPreview) -> Result<(), KeepPreviewError> {
        block_on(KeepPreview { store }.run(&project(), preview))
    }

    #[test]
    fn keeps_a_preview_of_a_version_and_lists_and_reads_it() {
        let store = stocked();
        answer(&store, 10, vec![page("login", "<p>one</p>")]).unwrap();
        keep(&store, &failed(1)).unwrap();
        let listed = block_on(ListPreviewed { store: &store }.run(&project())).unwrap();
        assert_eq!(listed.len(), 1);
        let read =
            block_on(ReadPreview { store: &store }.run(&project(), &name("login"), 1)).unwrap();
        assert_eq!(read, failed(1));
    }

    #[test]
    fn refuses_a_preview_of_a_version_that_is_not_there() {
        let store = stocked();
        answer(&store, 10, vec![page("login", "<p>one</p>")]).unwrap();
        assert!(matches!(
            keep(&store, &failed(2)),
            Err(KeepPreviewError::UnknownDesign)
        ));
        let elsewhere = ProjectId::parse("elsewhere").unwrap();
        assert!(matches!(
            block_on(KeepPreview { store: &store }.run(&elsewhere, &failed(1))),
            Err(KeepPreviewError::UnknownProject)
        ));
        assert!(matches!(
            block_on(ListPreviewed { store: &store }.run(&elsewhere)),
            Err(ListPreviewedError::UnknownProject)
        ));
        assert!(matches!(
            block_on(ReadPreview { store: &store }.run(&elsewhere, &name("login"), 1)),
            Err(ReadPreviewError::UnknownProject)
        ));
        assert!(matches!(
            block_on(ReadPreview { store: &store }.run(&project(), &name("login"), 1)),
            Err(ReadPreviewError::NoPreview)
        ));
    }

    #[test]
    fn says_so_when_the_store_is_unavailable_for_previews() {
        let store = stocked();
        store.set_unavailable(true);
        assert!(matches!(
            keep(&store, &failed(1)),
            Err(KeepPreviewError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(ListPreviewed { store: &store }.run(&project())),
            Err(ListPreviewedError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(ReadPreview { store: &store }.run(&project(), &name("login"), 1)),
            Err(ReadPreviewError::Unavailable(_))
        ));
    }
}
