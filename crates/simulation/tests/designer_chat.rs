#[cfg(test)]
mod designer_chat {
    use std::time::Duration;

    use plumage_backend_app::ChatStore;
    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{
        AgentAnswer, AgentCall, AgentSession, ProjectApi, ProjectApiError, RemoteAddress, Reply,
        RepoSource, Seat, Standing,
    };
    use plumage_client_testing::FakeWorkspaces;
    use plumage_kernel::{
        ChatFiling, PlumeName, Project, ProjectId, Prose, RepoName, Title, UnixMillis, Work,
        WorkId, WorkState,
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

    fn serve(store: InMemoryItemStore) -> GrpcBoardApi {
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
        serve(store)
    }

    #[tokio::test]
    async fn a_designer_takes_keeps_and_answers_a_chat_reply_over_the_wire() {
        let api = served().await;
        assert_eq!(api.take_chat_reply(&plume("kite")).await.unwrap(), None);
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &plume("sam"),
            &prose("hello"),
        )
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
            .answer_chat_reply(
                &project(),
                &work("store"),
                &plume("kite"),
                &prose("Hi."),
                None,
            )
            .await
            .unwrap();
        assert_eq!(answered.by, plume("kite"));
        assert!(matches!(
            api.answer_chat_reply(
                &project(),
                &work("store"),
                &plume("kite"),
                &prose("Again."),
                None
            )
            .await,
            Err(ProjectApiError::NotHeld { by: None })
        ));
        assert_eq!(api.take_chat_reply(&plume("kite")).await.unwrap(), None);
    }

    #[tokio::test]
    async fn letting_go_frees_the_work_for_another_designer() {
        let api = served().await;
        api.say_in_project(
            &project(),
            Some(&work("tui")),
            &plume("sam"),
            &prose("hello"),
        )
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
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &plume("sam"),
            &prose("hello"),
        )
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
            api.answer_chat_reply(
                &project(),
                &work("nowhere"),
                &plume("kite"),
                &prose("x"),
                None
            )
            .await,
            Err(ProjectApiError::UnknownWork)
        ));
    }

    #[tokio::test]
    async fn a_new_idea_in_an_empty_project_is_answered_under_the_work_the_designer_names() {
        let api = serve(InMemoryItemStore::new());
        let started = api
            .start_project(&Title::parse("Garden").unwrap())
            .await
            .unwrap();
        let empty = api.read_project(&started.id, None, false).await.unwrap();
        assert!(empty.open.is_empty() && empty.messages.is_empty());

        let said = api
            .say_in_project(&started.id, None, &plume("sam"), &prose("Plant tomatoes?"))
            .await
            .unwrap();
        let kept = api.read_project(&started.id, None, false).await.unwrap();
        assert_eq!(kept.messages, vec![said.clone()]);

        let brief = api.take_chat_reply(&plume("kite")).await.unwrap().unwrap();
        assert_eq!(brief.work.id, said.work);
        assert!(brief.work.id.is_unfiled() && brief.others.is_empty());
        let mut session = AgentSession::chatting(
            api.clone(),
            FakeWorkspaces::new(),
            seat(),
            "/checks/kite/garden".into(),
            brief,
        );
        let AgentAnswer { text, .. } = session.answer(AgentCall::Whoami).await;
        assert!(
            text.contains("Plant tomatoes?") && text.contains("file_under"),
            "{text}"
        );
        let AgentAnswer { failed: false, .. } = session
            .answer(AgentCall::Reply(Reply {
                text: prose("Yes, in May."),
                ruling: None,
                drafts: Vec::new(),
                threads: Vec::new(),
                repos: Vec::new(),
                filing: Some(ChatFiling::New(Title::parse("Tomatoes").unwrap())),
            }))
            .await
        else {
            panic!("the answer is kept");
        };
        let Standing::Answered {
            work: unfiled,
            text,
            filing,
        } = session.standing()
        else {
            panic!("the session answered");
        };
        let answered = api
            .answer_chat_reply(
                &started.id,
                &unfiled,
                &plume("kite"),
                &text,
                filing.as_ref(),
            )
            .await
            .unwrap();

        assert_eq!(answered.work, work("tomatoes"));
        let chat = api.read_project(&started.id, None, false).await.unwrap();
        let open: Vec<(&str, &str)> = chat
            .open
            .iter()
            .map(|open| (open.work.id.as_str(), open.work.label.as_str()))
            .collect();
        assert_eq!(open, [("tomatoes", "Tomatoes")]);
        let filed: Vec<(&str, &str)> = chat
            .messages
            .iter()
            .map(|message| (message.work.as_str(), message.text.as_str()))
            .collect();
        assert_eq!(
            filed,
            [
                ("tomatoes", "Plant tomatoes?"),
                ("tomatoes", "Yes, in May.")
            ]
        );
        assert_eq!(api.take_chat_reply(&plume("kite")).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_message_naming_no_work_is_filed_under_the_open_work_it_is_about() {
        let api = served().await;
        let said = api
            .say_in_project(&project(), None, &plume("sam"), &prose("And the tui?"))
            .await
            .unwrap();
        let brief = api.take_chat_reply(&plume("kite")).await.unwrap().unwrap();
        assert_eq!(brief.work.id, said.work);
        assert!(matches!(
            api.answer_chat_reply(
                &project(),
                &said.work,
                &plume("kite"),
                &prose("x"),
                Some(&ChatFiling::Into(work("nowhere"))),
            )
            .await,
            Err(ProjectApiError::UnknownWork)
        ));
        let answered = api
            .answer_chat_reply(
                &project(),
                &said.work,
                &plume("kite"),
                &prose("Soon."),
                Some(&ChatFiling::Into(work("tui"))),
            )
            .await
            .unwrap();
        assert_eq!(answered.work, work("tui"));
        let tui = api
            .read_project(&project(), Some(&work("tui")), false)
            .await
            .unwrap();
        let texts: Vec<&str> = tui
            .messages
            .iter()
            .map(|message| message.text.as_str())
            .collect();
        assert_eq!(texts, ["And the tui?", "Soon."]);
        let ids: Vec<&str> = tui.open.iter().map(|open| open.work.id.as_str()).collect();
        assert_eq!(ids, ["store", "tui"]);
    }

    fn seat() -> Seat {
        let repo = RepoSource {
            name: RepoName::parse("garden").unwrap(),
            remote: RemoteAddress::new("fake"),
            checks: Vec::new(),
        };
        Seat {
            craft: None,
            plume: plume("kite"),
            tags: Vec::new(),
            repo: repo.clone(),
            repos: vec![repo],
            model: None,
        }
    }
}
