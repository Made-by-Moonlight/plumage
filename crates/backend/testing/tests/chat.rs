#[cfg(test)]
mod chat {
    use futures_executor::block_on;
    use plumage_backend_app::{ChatStore, ChatWriteError, ItemStoreError};
    use plumage_backend_testing::{InMemoryItemStore, chat_store_contract};
    use plumage_kernel::{
        ChatMessage, PlumeName, Project, ProjectId, Prose, Title, UnixMillis, Work, WorkId,
        WorkState,
    };

    #[test]
    fn the_fake_keeps_the_chat_store_contract() {
        let store = InMemoryItemStore::new();

        assert_eq!(block_on(chat_store_contract::run(&store)), Ok(()));
    }

    #[test]
    fn the_fake_fails_reads_and_writes_while_unavailable() {
        let store = InMemoryItemStore::new();
        store.set_unavailable(true);
        let project = Project {
            id: ProjectId::parse("plumage").unwrap(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        };

        assert!(matches!(
            block_on(store.projects()),
            Err(ItemStoreError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.add_project(&project)),
            Err(ChatWriteError::Unavailable(_))
        ));
    }

    #[test]
    fn the_fake_names_why_it_refuses_a_write() {
        let store = InMemoryItemStore::new();
        let id = ProjectId::parse("plumage").unwrap();
        let project = Project {
            id: id.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        };
        let work = Work {
            id: WorkId::parse("chat").unwrap(),
            project: id.clone(),
            label: Title::parse("Chat").unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        };
        let message = ChatMessage {
            work: work.id.clone(),
            by: PlumeName::parse("heron").unwrap(),
            at: UnixMillis::new(2),
            text: Prose::parse("hello").unwrap(),
            images: Vec::new(),
            told: None,
        };

        assert!(matches!(
            block_on(store.add_work(&work)),
            Err(ChatWriteError::UnknownProject)
        ));
        assert!(matches!(
            block_on(store.remove_project(&id)),
            Err(ChatWriteError::UnknownProject)
        ));
        block_on(store.add_project(&project)).unwrap();
        assert!(matches!(
            block_on(store.add_project(&project)),
            Err(ChatWriteError::AlreadyExists)
        ));
        assert!(matches!(
            block_on(store.file_message(&id, &message)),
            Err(ChatWriteError::UnknownWork)
        ));
        block_on(store.add_work(&work)).unwrap();
        assert!(matches!(
            block_on(store.add_work(&work)),
            Err(ChatWriteError::AlreadyExists)
        ));
        let waiting = plumage_kernel::Awaited {
            asked_at: UnixMillis::new(3),
            hold: None,
        };
        assert!(matches!(
            block_on(store.swap_awaited(&id, &work.id, Some(&waiting), None)),
            Err(ChatWriteError::Changed)
        ));
    }
}
