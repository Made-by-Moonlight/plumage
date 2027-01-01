#[cfg(test)]
mod designer_chat {
    use std::time::Duration;

    use plumage_backend_app::ChatStore;
    use plumage_backend_domain::{ClaimLimits, DefaultChecks, Lease, PauseLimit};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{
        AgentAnswer, AgentCall, AgentSession, Assignee, BoardApi, ProjectApi, ProjectApiError,
        Proposing, RemoteAddress, Reply, RepoSource, Seat, Standing,
    };
    use plumage_client_testing::FakeWorkspaces;
    use plumage_kernel::{
        ChatFiling, DraftItem, ItemName, Outcome, PlumeName, Project, ProjectId, Prose, RepoName,
        Ruling, Title, UnixMillis, Work, WorkId, WorkState,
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

    fn designer(raw: &str) -> Assignee {
        Assignee {
            plume: plume(raw),
            repos: Vec::new(),
            tags: Vec::new(),
            craft: None,
        }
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
                suspended: None,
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
        assert_eq!(api.take_chat_reply(&designer("kite")).await.unwrap(), None);
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &plume("sam"),
            &prose("hello"),
            &[],
        )
        .await
        .unwrap();

        let brief = api
            .take_chat_reply(&designer("kite"))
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
                &Proposing::default(),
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
                None,
                &Proposing::default(),
                None,
            )
            .await,
            Err(ProjectApiError::NotHeld { by: None })
        ));
        assert_eq!(api.take_chat_reply(&designer("kite")).await.unwrap(), None);
    }

    #[tokio::test]
    async fn letting_go_frees_the_work_for_another_designer() {
        let api = served().await;
        api.say_in_project(
            &project(),
            Some(&work("tui")),
            &plume("sam"),
            &prose("hello"),
            &[],
        )
        .await
        .unwrap();
        api.take_chat_reply(&designer("kite"))
            .await
            .unwrap()
            .unwrap();
        api.keep_chat_reply(&project(), &work("tui"), &plume("kite"), true)
            .await
            .unwrap();
        let taken = api
            .take_chat_reply(&designer("wren"))
            .await
            .unwrap()
            .unwrap();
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
            &[],
        )
        .await
        .unwrap();
        let brief = api
            .read_work_brief(&project(), &work("store"))
            .await
            .unwrap();
        assert_eq!(brief.project.id, project());
        assert_eq!(brief.messages.len(), 1);
        assert!(
            api.take_chat_reply(&designer("kite"))
                .await
                .unwrap()
                .is_some()
        );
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
                None,
                &Proposing::default(),
                None,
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
            .say_in_project(
                &started.id,
                None,
                &plume("sam"),
                &prose("Plant tomatoes?"),
                &[],
            )
            .await
            .unwrap();
        let kept = api.read_project(&started.id, None, false).await.unwrap();
        assert_eq!(kept.messages, vec![said.clone()]);

        let brief = api
            .take_chat_reply(&designer("kite"))
            .await
            .unwrap()
            .unwrap();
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
                filing: Some(ChatFiling::New(Title::parse("Tomatoes").unwrap())),
                settling: None,
            }))
            .await
        else {
            panic!("the answer is kept");
        };
        let Standing::Answered {
            work: unfiled,
            text,
            filing,
            proposing,
            settling: _,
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
                &proposing,
                None,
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
        assert_eq!(api.take_chat_reply(&designer("kite")).await.unwrap(), None);
    }

    #[tokio::test]
    async fn each_message_naming_no_work_starts_its_own_thread_that_the_designer_only_titles() {
        let api = served().await;
        let first = api
            .say_in_project(&project(), None, &plume("sam"), &prose("And the tui?"), &[])
            .await
            .unwrap();
        let second = api
            .say_in_project(&project(), None, &plume("sam"), &prose("And the gui?"), &[])
            .await
            .unwrap();
        assert_ne!(first.work, second.work);
        let brief = api
            .take_chat_reply(&designer("kite"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(brief.work.id, first.work);
        let answered = api
            .answer_chat_reply(
                &project(),
                &first.work,
                &plume("kite"),
                &prose("Soon."),
                Some(&ChatFiling::New(Title::parse("Tui talk").unwrap())),
                &Proposing::default(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(answered.work, work("tui-talk"));
        let thread = api
            .read_project(&project(), Some(&work("tui-talk")), false)
            .await
            .unwrap();
        let texts: Vec<&str> = thread
            .messages
            .iter()
            .map(|message| message.text.as_str())
            .collect();
        assert_eq!(texts, ["And the tui?", "Soon."]);
        let other = api
            .read_project(&project(), Some(&second.work), false)
            .await
            .unwrap();
        let texts: Vec<&str> = other
            .messages
            .iter()
            .map(|message| message.text.as_str())
            .collect();
        assert_eq!(texts, ["And the gui?"]);
    }

    #[tokio::test]
    async fn replies_and_the_designers_answer_stay_in_their_thread_and_are_counted() {
        let api = served().await;
        let first = api
            .say_in_project(&project(), None, &plume("sam"), &prose("And the tui?"), &[])
            .await
            .unwrap();
        let second = api
            .say_in_project(&project(), None, &plume("sam"), &prose("And the gui?"), &[])
            .await
            .unwrap();
        api.say_in_project(
            &project(),
            Some(&second.work),
            &plume("sam"),
            &prose("Also dark mode."),
            &[],
        )
        .await
        .unwrap();
        let brief = api
            .take_chat_reply(&designer("kite"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(brief.work.id, first.work);
        api.answer_chat_reply(
            &project(),
            &first.work,
            &plume("kite"),
            &prose("Soon."),
            Some(&ChatFiling::New(Title::parse("Tui talk").unwrap())),
            &Proposing::default(),
            None,
        )
        .await
        .unwrap();
        api.say_in_project(
            &project(),
            Some(&work("tui-talk")),
            &plume("sam"),
            &prose("Thanks."),
            &[],
        )
        .await
        .unwrap();

        let view = api.read_project(&project(), None, false).await.unwrap();
        let summary: Vec<(&str, u32, Option<&str>)> = view
            .open
            .iter()
            .filter(|open| open.work.id != work("store") && open.work.id != work("tui"))
            .map(|open| {
                (
                    open.work.id.as_str(),
                    open.replies,
                    open.latest_reply.as_ref().map(|reply| reply.text.as_str()),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (second.work.as_str(), 1, Some("Also dark mode.")),
                ("tui-talk", 2, Some("Thanks."))
            ]
        );
        let listed = api.list_projects(false).await.unwrap();
        let counted: Vec<u32> = listed.projects[0]
            .open
            .iter()
            .filter(|open| open.work.id == work("tui-talk"))
            .map(|open| open.replies)
            .collect();
        assert_eq!(counted, [2]);
    }

    #[tokio::test]
    async fn the_designer_cannot_file_a_message_under_other_work() {
        let api = served().await;
        let started = api
            .say_in_project(
                &project(),
                None,
                &plume("sam"),
                &prose("Is the tui done?"),
                &[],
            )
            .await
            .unwrap();
        api.take_chat_reply(&designer("kite"))
            .await
            .unwrap()
            .unwrap();
        let answered = api
            .answer_chat_reply(
                &project(),
                &started.work,
                &plume("kite"),
                &prose("Not yet."),
                Some(&ChatFiling::New(Title::parse("tui").unwrap())),
                &Proposing::default(),
                None,
            )
            .await
            .unwrap();
        assert_eq!(answered.work, work("tui-2"));
        let untouched = api
            .read_project(&project(), Some(&work("tui")), false)
            .await
            .unwrap();
        assert_eq!(untouched.messages.len(), 0);

        api.say_in_project(
            &project(),
            Some(&work("tui-2")),
            &plume("sam"),
            &prose("Why not?"),
            &[],
        )
        .await
        .unwrap();
        api.take_chat_reply(&designer("kite"))
            .await
            .unwrap()
            .unwrap();
        let moved = api
            .answer_chat_reply(
                &project(),
                &work("tui-2"),
                &plume("kite"),
                &prose("Soon."),
                Some(&ChatFiling::New(Title::parse("Store").unwrap())),
                &Proposing::default(),
                None,
            )
            .await;
        assert!(matches!(moved, Err(ProjectApiError::InvalidFields(_))));
        let thread = api
            .read_project(&project(), Some(&work("tui-2")), false)
            .await
            .unwrap();
        assert_eq!(thread.messages.len(), 3);
    }

    fn proposing(repo: Option<&str>) -> Proposing {
        let decision = "tomatoes-d1".parse().unwrap();
        Proposing {
            ruling: Some(Ruling {
                decided: "Plant tomatoes in May.".parse().unwrap(),
                why: "They frost over before.".parse().unwrap(),
                considered: Vec::new(),
            }),
            drafts: vec![DraftItem {
                name: ItemName::parse("plant-tomatoes").unwrap(),
                title: Title::parse("Plant the tomatoes").unwrap(),
                decision,
                tags: std::collections::BTreeSet::new(),
                outcome: Outcome::parse("The tomatoes are in the ground.").unwrap(),
                why: None,
                repo: repo.map(|raw| RepoName::parse(raw).unwrap()),
                checks: Vec::new(),
                paths: Vec::new(),
                out_of_scope: Vec::new(),
                judge: Vec::new(),
                reads: std::collections::BTreeSet::new(),
                needs: std::collections::BTreeSet::new(),
                issues: std::collections::BTreeSet::new(),
                priority: false,
            }],
        }
    }

    async fn proposed_in_new_chat(
        api: &GrpcBoardApi,
        proposing: &Proposing,
    ) -> (ProjectId, plumage_kernel::ProposalId) {
        let started = api
            .start_project(&Title::parse("Garden").unwrap())
            .await
            .unwrap();
        api.say_in_project(
            &started.id,
            None,
            &plume("sam"),
            &prose("Plant tomatoes?"),
            &[],
        )
        .await
        .unwrap();
        let brief = api
            .take_chat_reply(&designer("kite"))
            .await
            .unwrap()
            .unwrap();
        let mut session = AgentSession::chatting(
            api.clone(),
            FakeWorkspaces::new(),
            seat(),
            "/checks/kite/garden".into(),
            brief,
        );
        let AgentAnswer { text, .. } = session.answer(AgentCall::Whoami).await;
        assert!(
            text.contains("`decision`") && text.contains("`drafts`"),
            "{text}"
        );
        let AgentAnswer { failed: false, .. } = session
            .answer(AgentCall::Reply(Reply {
                text: prose("Yes, in May."),
                ruling: proposing.ruling.clone(),
                drafts: proposing.drafts.clone(),
                filing: Some(ChatFiling::New(Title::parse("Tomatoes").unwrap())),
                settling: None,
            }))
            .await
        else {
            panic!("the answer is kept");
        };
        let Standing::Answered {
            work: unfiled,
            text,
            filing,
            proposing,
            settling: _,
        } = session.standing()
        else {
            panic!("the session answered");
        };
        api.answer_chat_reply(
            &started.id,
            &unfiled,
            &plume("kite"),
            &text,
            filing.as_ref(),
            &proposing,
            None,
        )
        .await
        .unwrap();
        let chat = api.read_project(&started.id, None, false).await.unwrap();
        let [ideas] = chat.ideas.as_slice() else {
            panic!("one work has ideas");
        };
        assert_eq!(ideas.work, work("tomatoes"));
        let [proposal] = ideas.proposals.as_slice() else {
            panic!("the answer proposed once");
        };
        assert_eq!(proposal.drafts.len(), 1);
        assert!(proposal.handled.is_none() && ideas.decisions.is_empty());
        (started.id, proposal.id.clone())
    }

    #[tokio::test]
    async fn a_chat_started_project_gets_an_accepted_item_naming_the_works_decision() {
        let api = serve(InMemoryItemStore::new());
        let (project, id) = Box::pin(proposed_in_new_chat(&api, &proposing(Some("garden")))).await;

        let accepted = api
            .accept_chat_proposal(&project, &id, &plume("sam"))
            .await
            .unwrap();
        let decision = accepted.decision.expect("the ruling is recorded");
        assert_eq!(decision.id.to_string(), "tomatoes-d1");
        assert_eq!(decision.first.by, plume("sam"));
        assert_eq!(accepted.items, [ItemName::parse("plant-tomatoes").unwrap()]);

        let detail = api.detail(&accepted.items[0]).await.unwrap();
        assert_eq!(detail.links.decided_in, Some(decision.id.clone()));

        let again = api
            .accept_chat_proposal(&project, &id, &plume("sam"))
            .await
            .unwrap();
        assert!(again.decision.is_none() && again.items.is_empty());
        assert!(matches!(
            api.accept_chat_proposal(&project, &id, &plume("ana")).await,
            Err(ProjectApiError::ProposalHandled { by, accepted: true }) if by == plume("sam")
        ));
        let chat = api
            .read_project(&project, Some(&work("tomatoes")), false)
            .await
            .unwrap();
        assert_eq!(chat.ideas[0].decisions, [decision]);
        assert_eq!(chat.ideas[0].sent.len(), 1);
        let brief = api
            .read_work_brief(&project, &work("tomatoes"))
            .await
            .unwrap();
        assert_eq!(brief.decisions.len(), 1);
        assert_eq!(brief.items.len(), 1);
    }

    #[tokio::test]
    async fn a_person_puts_a_chat_proposal_aside_and_it_stays_off_the_board() {
        let api = serve(InMemoryItemStore::new());
        let (project, id) = Box::pin(proposed_in_new_chat(&api, &proposing(Some("garden")))).await;

        api.discard_chat_proposal(&project, &id, &plume("sam"))
            .await
            .unwrap();
        api.discard_chat_proposal(&project, &id, &plume("sam"))
            .await
            .unwrap();
        assert!(matches!(
            api.accept_chat_proposal(&project, &id, &plume("sam")).await,
            Err(ProjectApiError::ProposalHandled { by, accepted: false }) if by == plume("sam")
        ));
        let missing = plumage_kernel::ProposalId::parse("tomatoes-p9").unwrap();
        assert!(matches!(
            api.discard_chat_proposal(&project, &missing, &plume("sam"))
                .await,
            Err(ProjectApiError::ProposalNotFound)
        ));
        let chat = api.read_project(&project, None, false).await.unwrap();
        assert!(chat.ideas[0].decisions.is_empty() && chat.ideas[0].sent.is_empty());
    }

    #[tokio::test]
    async fn a_chat_answer_whose_draft_names_no_repo_is_refused() {
        let api = serve(InMemoryItemStore::new());
        let started = api
            .start_project(&Title::parse("Garden").unwrap())
            .await
            .unwrap();
        let said = api
            .say_in_project(
                &started.id,
                None,
                &plume("sam"),
                &prose("Plant tomatoes?"),
                &[],
            )
            .await
            .unwrap();
        api.take_chat_reply(&designer("kite"))
            .await
            .unwrap()
            .unwrap();
        let refused = api
            .answer_chat_reply(
                &started.id,
                &said.work,
                &plume("kite"),
                &prose("Yes."),
                Some(&ChatFiling::New(Title::parse("Tomatoes").unwrap())),
                &proposing(None),
                None,
            )
            .await;
        assert!(matches!(refused, Err(ProjectApiError::ProposalRefused(_))));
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
