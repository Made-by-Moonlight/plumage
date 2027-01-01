#[cfg(test)]
mod join_work {
    use futures_executor::block_on;
    use plumage_backend_app::{ChatStore, JoinWork, JoinWorkError};
    use plumage_backend_testing::InMemoryItemStore;
    use plumage_kernel::{
        ChatMessage, PlumeName, Project, ProjectId, Prose, QuestionId, Title, UnixMillis, Work,
        WorkId, WorkState,
    };

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work_id(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn work(raw: &str, waiting: Option<&str>) -> Work {
        Work {
            id: work_id(raw),
            project: project(),
            label: Title::parse("A thread").unwrap(),
            state: WorkState::Open,
            waiting: waiting.map(|raw| QuestionId::parse(raw).unwrap()),
            archived: false,
            awaited: None,
        }
    }

    fn stocked(north: Option<&str>, south: Option<&str>) -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        block_on(store.add_project(&Project {
            id: project(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        }))
        .unwrap();
        block_on(store.add_work(&work("north", north))).unwrap();
        block_on(store.add_work(&work("south", south))).unwrap();
        for (under, at) in [("north", 10), ("south", 20)] {
            block_on(store.file_message(
                &project(),
                &ChatMessage {
                    work: work_id(under),
                    by: PlumeName::parse("heron").unwrap(),
                    at: UnixMillis::new(at),
                    text: Prose::parse("hello").unwrap(),
                    images: Vec::new(),
                    told: None,
                },
            ))
            .unwrap();
        }
        store
    }

    fn join(store: &InMemoryItemStore, from: &str, into: &str) -> Result<(), JoinWorkError> {
        block_on(JoinWork { store }.run(&project(), &work_id(from), &work_id(into)))
    }

    #[test]
    fn two_threads_become_one_and_the_question_that_waited_moves_over() {
        let store = stocked(None, Some("south-q1"));

        join(&store, "south", "north").unwrap();

        let left = block_on(store.project_work(&project())).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].id, work_id("north"));
        assert_eq!(
            left[0].waiting,
            Some(QuestionId::parse("south-q1").unwrap())
        );
        let messages = block_on(store.chat_messages(&project(), Some(&work_id("north")))).unwrap();
        assert_eq!(messages.len(), 2);
    }

    #[test]
    fn refuses_what_cannot_be_joined_and_changes_nothing() {
        let store = stocked(Some("north-q1"), Some("south-q1"));

        assert!(matches!(
            join(&store, "south", "south"),
            Err(JoinWorkError::SameWork)
        ));
        assert!(matches!(
            join(&store, "south", "north"),
            Err(JoinWorkError::BothWaiting)
        ));
        assert!(matches!(
            join(&store, "south", "nowhere"),
            Err(JoinWorkError::UnknownWork)
        ));
        let other = block_on(JoinWork { store: &store }.run(
            &ProjectId::parse("other").unwrap(),
            &work_id("south"),
            &work_id("north"),
        ));
        assert!(matches!(other, Err(JoinWorkError::UnknownProject)));
        assert_eq!(block_on(store.project_work(&project())).unwrap().len(), 2);

        store.set_unavailable(true);
        assert!(matches!(
            join(&store, "south", "north"),
            Err(JoinWorkError::Unavailable(_))
        ));
    }
}
