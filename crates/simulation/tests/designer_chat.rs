#[cfg(test)]
mod designer_chat {
    use std::time::Duration;

    use plumage_backend_app::ChatStore;
    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{ProjectApi, ProjectApiError};
    use plumage_kernel::{
        PlumeName, Project, ProjectId, Prose, Title, UnixMillis, Work, WorkId, WorkState,
    };
    use tonic::transport::server::TcpIncoming;

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    async fn served() -> GrpcBoardApi {
        let store = InMemoryItemStore::new();
        store
            .add_project(&Project {
                id: project(),
                title: Title::parse("Plumage").unwrap(),
                created_at: UnixMillis::new(1),
            })
            .await
            .unwrap();
        for raw in ["store", "tui"] {
            store
                .add_work(&Work {
                    id: work(raw),
                    project: project(),
                    label: Title::parse(&format!("The {raw}")).unwrap(),
                    state: WorkState::Open,
                    waiting: None,
                    archived: false,
                    awaited: None,
                })
                .await
                .unwrap();
        }
        let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let api = GrpcBoardApi::new(&format!("http://{}", incoming.local_addr().unwrap())).unwrap();
        tokio::spawn(plumage_server::serve(
            incoming,
            store,
            FixedClock::at(UnixMillis::new(1_000_000)),
            plumage_server::UnconfiguredTracker,
            ClaimLimits {
                lease: Lease {
                    ttl: Duration::from_secs(60),
                },
                pause: PauseLimit::default(),
            },
            DefaultChecks::default(),
        ));
        api
    }

    #[tokio::test]
    async fn a_designer_takes_keeps_and_answers_a_chat_reply_over_the_wire() {
        let api = served().await;
        assert_eq!(api.take_chat_reply(&plume("kite")).await.unwrap(), None);
        api.say_in_project(&project(), &work("store"), &plume("sam"), &prose("hello"))
            .await
            .unwrap();

        let brief = api
            .take_chat_reply(&plume("kite"))
            .await
            .unwrap()
            .expect("the work waits");
        assert_eq!(brief.work.id, work("store"));
        assert_eq!(brief.messages.len(), 1);
        assert_eq!(brief.others.len(), 1);
        assert_eq!(brief.others[0].id, work("tui"));

        api.keep_chat_reply(&project(), &work("store"), &plume("kite"), false)
            .await
            .unwrap();
        assert!(matches!(
            api.keep_chat_reply(&project(), &work("store"), &plume("wren"), false)
                .await,
            Err(ProjectApiError::NotHeld { by: Some(by) }) if by == plume("kite")
        ));

        let answered = api
            .answer_chat_reply(&project(), &work("store"), &plume("kite"), &prose("Hi."))
            .await
            .unwrap();
        assert_eq!(answered.by, plume("kite"));
        assert!(matches!(
            api.answer_chat_reply(&project(), &work("store"), &plume("kite"), &prose("Again."))
                .await,
            Err(ProjectApiError::NotHeld { by: None })
        ));
        assert_eq!(api.take_chat_reply(&plume("kite")).await.unwrap(), None);
    }

    #[tokio::test]
    async fn letting_go_frees_the_work_for_another_designer() {
        let api = served().await;
        api.say_in_project(&project(), &work("tui"), &plume("sam"), &prose("hello"))
            .await
            .unwrap();
        api.take_chat_reply(&plume("kite")).await.unwrap().unwrap();
        api.keep_chat_reply(&project(), &work("tui"), &plume("kite"), true)
            .await
            .unwrap();
        let taken = api.take_chat_reply(&plume("wren")).await.unwrap().unwrap();
        assert_eq!(taken.work.id, work("tui"));
    }

    #[tokio::test]
    async fn a_brief_is_read_without_taking_and_unknowns_are_named() {
        let api = served().await;
        api.say_in_project(&project(), &work("store"), &plume("sam"), &prose("hello"))
            .await
            .unwrap();
        let brief = api
            .read_work_brief(&project(), &work("store"))
            .await
            .unwrap();
        assert_eq!(brief.project.id, project());
        assert_eq!(brief.messages.len(), 1);
        assert!(api.take_chat_reply(&plume("kite")).await.unwrap().is_some());
        assert!(matches!(
            api.read_work_brief(&ProjectId::parse("other").unwrap(), &work("store"))
                .await,
            Err(ProjectApiError::UnknownProject)
        ));
        assert!(matches!(
            api.read_work_brief(&project(), &work("nowhere")).await,
            Err(ProjectApiError::UnknownWork)
        ));
        assert!(matches!(
            api.answer_chat_reply(&project(), &work("nowhere"), &plume("kite"), &prose("x"))
                .await,
            Err(ProjectApiError::UnknownWork)
        ));
    }
}
