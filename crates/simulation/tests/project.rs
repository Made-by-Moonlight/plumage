#[cfg(test)]
mod project {
    use std::time::Duration;

    use std::collections::BTreeSet;

    use plumage_backend_app::{
        AddItem, AskQuestion, ChatStore, ClaimItem, IdeasWrite, NewItem, ReportChecks, Submission,
        SubmitItem,
    };
    use plumage_backend_domain::{
        Asking, Brief, CheckRuns, ClaimLimits, DefaultChecks, Lease, Links, PauseLimit, Stage, Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_client_api::GrpcBoardApi;
    use plumage_client_app::{Archival, BoardApi, BrainApi, ProjectApi, ProjectApiError};
    use plumage_kernel::{
        ChatImage, ChatProposal, Choice, Choices, CommitId, Decision, DecisionId, DraftItem,
        Handled, IdeaHost, ItemLevel, ItemName, Line, Outcome, PlumeName, Project, ProjectId,
        ProposalId, Prose, QuestionText, Recorded, RepoName, Ruling, SentItem, Statement, Title,
        UnixMillis, Work, WorkId, WorkState,
    };
    use plumage_protocol::project::v1 as pb;
    use plumage_protocol::project::v1::project_service_client::ProjectServiceClient;
    use tonic::transport::server::TcpIncoming;

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn wren() -> PlumeName {
        PlumeName::parse("wren").unwrap()
    }

    async fn merged(store: &InMemoryItemStore) {
        let clock = FixedClock::at(UnixMillis::new(5));
        let item = ItemName::parse("project-chat").unwrap();
        let commit = CommitId::parse(&"a".repeat(40)).unwrap();
        AddItem {
            store,
            clock: &clock,
            default_checks: &DefaultChecks::default(),
        }
        .run(NewItem {
            name: item.clone(),
            title: Title::parse("Project chat").unwrap(),
            task: Task::Work,
            level: ItemLevel::Standard,
            tags: BTreeSet::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("It works.").unwrap()),
                repo: Some(RepoName::parse("made-by-moonlight/plumage").unwrap()),
                ..Brief::default()
            },
            links: Links::default(),
        })
        .await
        .unwrap();
        ClaimItem {
            store,
            clock: &clock,
            lease: Lease {
                ttl: Duration::from_secs(60),
            },
        }
        .run(&item, &wren())
        .await
        .unwrap();
        let submission = Submission {
            summary: prose("Done."),
            final_commit: Some(commit.clone()),
            verdict: None,
            results: None,
        };
        SubmitItem {
            store,
            clock: &clock,
        }
        .run(&item, &wren(), &submission)
        .await
        .unwrap();
        ReportChecks {
            store,
            clock: &clock,
        }
        .run(&item, &wren(), Some(&commit), &CheckRuns::default(), None)
        .await
        .unwrap();
    }

    async fn decided_in_chat(store: &InMemoryItemStore, from: &str, decided: &str) {
        let ruling = Ruling {
            decided: Line::parse(decided).unwrap(),
            why: prose("Simplicity."),
            considered: Vec::new(),
        };
        let proposal = ProposalId::of(&work(from), 1);
        let at = UnixMillis::new(2);
        store
            .write_ideas(
                &project(),
                &work(from),
                &IdeasWrite::Propose(ChatProposal {
                    id: proposal.clone(),
                    by: wren(),
                    at,
                    ruling: Some(ruling.clone()),
                    drafts: Vec::new(),
                    handled: None,
                }),
                &[],
            )
            .await
            .unwrap();
        store
            .write_ideas(
                &project(),
                &work(from),
                &IdeasWrite::Accept {
                    proposal,
                    decision: Some(Decision {
                        id: DecisionId::of(&work(from), 1),
                        answers: None,
                        first: Recorded {
                            by: wren(),
                            at,
                            ruling,
                        },
                        edits: Vec::new(),
                    }),
                    sent: Vec::new(),
                    handled: Handled {
                        by: PlumeName::parse("ana").unwrap(),
                        at,
                        accepted: true,
                    },
                },
                &[],
            )
            .await
            .unwrap();
    }

    fn serve(store: InMemoryItemStore) -> GrpcBoardApi {
        GrpcBoardApi::new(&serve_url(store)).unwrap()
    }

    fn serve_url(store: InMemoryItemStore) -> String {
        let incoming = TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let url = format!("http://{}", incoming.local_addr().unwrap());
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
        url
    }

    async fn served() -> GrpcBoardApi {
        serve(stocked().await)
    }

    async fn stocked() -> InMemoryItemStore {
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
        for (raw, state) in [("store", WorkState::Open), ("tui", WorkState::Done)] {
            store
                .add_work(&Work {
                    id: work(raw),
                    project: project(),
                    label: Title::parse(raw).unwrap(),
                    state,
                    waiting: None,
                    archived: false,
                    awaited: None,
                })
                .await
                .unwrap();
        }
        merged(&store).await;
        store
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    #[tokio::test]
    async fn saying_files_a_message_that_reading_returns_whole_or_by_work() {
        let api = served().await;
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("one"),
            &[],
        )
        .await
        .unwrap();
        let said = api
            .say_in_project(&project(), Some(&work("tui")), &wren(), &prose("two"), &[])
            .await
            .unwrap();
        assert_eq!(said.at, UnixMillis::new(1_000_000));

        let whole = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(whole.project.title.as_str(), "Plumage");
        assert_eq!(whole.open.len(), 1);
        assert_eq!(whole.open[0].work.id, work("store"));
        assert_eq!(whole.messages.len(), 2);

        let only = api
            .read_project(&project(), Some(&work("tui")), false)
            .await
            .unwrap();
        assert_eq!(only.messages.len(), 1);
        assert_eq!(only.messages[0].text.to_string(), "two");
    }

    #[tokio::test]
    async fn a_picture_said_with_a_message_is_read_back_whole() {
        let api = served().await;
        let picture = ChatImage::parse("mockup.png", b"\x89PNG\r\n\x1a\n pixels".to_vec()).unwrap();
        let said = api
            .say_in_project(
                &project(),
                Some(&work("store")),
                &wren(),
                &prose("like this?"),
                std::slice::from_ref(&picture),
            )
            .await
            .unwrap();
        assert_eq!(said.images, vec![picture.clone()]);

        let read = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(read.messages[0].images, vec![picture]);
    }

    #[tokio::test]
    async fn pictures_past_four_mebibytes_travel_whole() {
        let api = served().await;
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.resize(ChatImage::MAX_BYTES, 7);
        let pictures: Vec<ChatImage> = (0..2)
            .map(|n| ChatImage::parse(&format!("big{n}.png"), bytes.clone()).unwrap())
            .collect();
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("big ones"),
            &pictures,
        )
        .await
        .unwrap();

        let read = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(read.messages[0].images, pictures);
    }

    #[tokio::test]
    async fn unknown_projects_and_work_are_named() {
        let api = served().await;
        let other = ProjectId::parse("other").unwrap();
        assert!(matches!(
            api.read_project(&other, None, false).await,
            Err(ProjectApiError::UnknownProject)
        ));
        assert!(matches!(
            api.read_project(&project(), Some(&work("nothing")), false)
                .await,
            Err(ProjectApiError::UnknownWork)
        ));
        assert!(matches!(
            api.say_in_project(
                &project(),
                Some(&work("nothing")),
                &wren(),
                &prose("x"),
                &[]
            )
            .await,
            Err(ProjectApiError::UnknownWork)
        ));
    }

    #[tokio::test]
    async fn removing_work_and_then_the_project_deletes_them() {
        let store = stocked().await;
        decided_in_chat(&store, "store", "Tokens rotate daily").await;
        let api = serve(store);
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("one"),
            &[],
        )
        .await
        .unwrap();
        api.remove_work(&project(), &work("store")).await.unwrap();
        let view = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(view.open.len(), 0);
        assert_eq!(view.messages.len(), 0);

        api.remove_project(&project()).await.unwrap();
        assert!(matches!(
            api.read_project(&project(), None, false).await,
            Err(ProjectApiError::UnknownProject)
        ));

        let kept = api.list_brain().await.unwrap();
        let names: Vec<String> = kept
            .entries
            .iter()
            .map(|entry| entry.name.to_string())
            .collect();
        assert_eq!(
            names,
            ["plumage-store-summary", "plumage-summary", "store-d1"]
        );
        for entry in &kept.entries {
            assert_eq!(
                entry.repos,
                [RepoName::parse("made-by-moonlight/plumage").unwrap()]
            );
            assert_eq!(
                entry.confirmed_at,
                Some(CommitId::parse(&"a".repeat(40)).unwrap())
            );
        }
    }

    #[tokio::test]
    async fn archiving_work_over_the_wire_hides_it_and_restoring_brings_it_back() {
        let api = served().await;
        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("one"),
            &[],
        )
        .await
        .unwrap();

        let archived = api.archive_work(&project(), &[work("store")], false).await;
        assert_eq!(archived.unwrap(), Archival::Done);
        let hidden = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(hidden.open.len(), 0);
        assert_eq!(hidden.messages.len(), 0);
        let asked = api.read_project(&project(), None, true).await.unwrap();
        assert_eq!(asked.open.len(), 1);
        assert!(asked.open[0].work.archived);
        assert_eq!(asked.messages.len(), 1);
        assert_eq!(
            api.list_projects(false).await.unwrap().projects[0]
                .open
                .len(),
            0
        );
        assert_eq!(
            api.list_projects(true).await.unwrap().projects[0]
                .open
                .len(),
            1
        );
        assert!(matches!(
            api.say_in_project(
                &project(),
                Some(&work("store")),
                &wren(),
                &prose("two"),
                &[]
            )
            .await,
            Err(ProjectApiError::UnknownWork)
        ));
        assert!(matches!(
            api.archive_work(&project(), &[work("nothing")], false)
                .await,
            Err(ProjectApiError::UnknownWork)
        ));

        api.restore_work(&project(), &[work("store")])
            .await
            .unwrap();
        let back = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(back.open.len(), 1);
        assert_eq!(back.messages.len(), 1);
        assert!(matches!(
            api.restore_work(&project(), &[work("nothing")]).await,
            Err(ProjectApiError::UnknownWork)
        ));
    }

    #[tokio::test]
    async fn starting_a_project_adds_it_to_the_list_with_its_open_work() {
        let api = served().await;
        let started = api
            .start_project(&Title::parse("Second Project").unwrap())
            .await
            .unwrap();
        assert_eq!(started.id, ProjectId::parse("second-project").unwrap());

        let listed = api.list_projects(false).await.unwrap();
        let ids: Vec<String> = listed
            .projects
            .iter()
            .map(|listed| listed.project.id.to_string())
            .collect();
        assert_eq!(ids, ["plumage", "second-project"]);
        assert_eq!(listed.projects[0].open.len(), 1);
        assert_eq!(listed.projects[1].open.len(), 0);
    }

    #[tokio::test]
    async fn removing_with_no_repo_and_no_merged_work_still_removes_and_keeps_decisions_unfiled() {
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
        store
            .add_work(&Work {
                id: work("store"),
                project: project(),
                label: Title::parse("store").unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            })
            .await
            .unwrap();
        decided_in_chat(&store, "store", "Tokens rotate daily").await;
        let api = serve(store);
        api.remove_project(&project()).await.unwrap();
        assert_eq!(api.list_projects(false).await.unwrap().projects.len(), 0);

        let kept = api.list_brain().await.unwrap();
        assert_eq!(kept.entries.len(), 2);
        for entry in &kept.entries {
            assert_eq!(entry.repos, []);
            assert_eq!(entry.confirmed_at, None);
        }
        let found = api.search_brain("Tokens rotate daily", 5).await.unwrap();
        assert!(
            found
                .hits
                .iter()
                .any(|hit| hit.entry.name.as_str() == "store-d1" && hit.entry.repos.is_empty())
        );
    }

    async fn asked(store: &InMemoryItemStore, raw: &str, text: &str) {
        let clock = FixedClock::at(UnixMillis::new(6));
        let item = ItemName::parse(raw).unwrap();
        AddItem {
            store,
            clock: &clock,
            default_checks: &DefaultChecks::default(),
        }
        .run(NewItem {
            name: item.clone(),
            title: Title::parse("Rotate tokens").unwrap(),
            task: Task::Work,
            level: ItemLevel::Standard,
            tags: BTreeSet::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("It works.").unwrap()),
                repo: Some(RepoName::parse("made-by-moonlight/plumage").unwrap()),
                ..Brief::default()
            },
            links: Links::default(),
        })
        .await
        .unwrap();
        ClaimItem {
            store,
            clock: &clock,
            lease: Lease {
                ttl: Duration::from_secs(60),
            },
        }
        .run(&item, &wren())
        .await
        .unwrap();
        AskQuestion {
            store,
            clock: &clock,
        }
        .run(
            &item,
            &wren(),
            &Asking {
                statement: Statement {
                    question: QuestionText::parse(text).unwrap(),
                    why_it_matters: prose("Every token needs it."),
                    facts: prose("Both are used today."),
                    choices: Choices::new(vec![Choice {
                        text: Line::parse("Daily").unwrap(),
                        leads_to: Line::parse("Tokens rotate every day.").unwrap(),
                    }])
                    .unwrap(),
                },
                so_far: None,
                branch: None,
                commit: None,
            },
            None,
        )
        .await
        .unwrap();
    }

    async fn sent(store: &InMemoryItemStore, from: &str, raw: &str) {
        let proposal = ProposalId::of(&work(from), 1);
        store
            .write_ideas(
                &project(),
                &work(from),
                &IdeasWrite::Propose(ChatProposal {
                    id: proposal.clone(),
                    by: wren(),
                    at: UnixMillis::new(2),
                    ruling: Some(Ruling {
                        decided: Line::parse("Tokens rotate daily").unwrap(),
                        why: prose("Simplicity."),
                        considered: Vec::new(),
                    }),
                    drafts: Vec::new(),
                    handled: None,
                }),
                &[],
            )
            .await
            .unwrap();
        store
            .write_ideas(
                &project(),
                &work(from),
                &IdeasWrite::Accept {
                    proposal,
                    decision: None,
                    sent: vec![SentItem {
                        draft: DraftItem {
                            name: ItemName::parse(raw).unwrap(),
                            title: Title::parse("Rotate tokens").unwrap(),
                            decision: DecisionId::of(&work(from), 1),
                            tags: BTreeSet::new(),
                            outcome: Outcome::parse("It works.").unwrap(),
                            why: None,
                            repo: Some(RepoName::parse("made-by-moonlight/plumage").unwrap()),
                            checks: Vec::new(),
                            judge: Vec::new(),
                            paths: Vec::new(),
                            out_of_scope: Vec::new(),
                            reads: BTreeSet::new(),
                            needs: BTreeSet::new(),
                            issues: BTreeSet::new(),
                            priority: false,
                        },
                        by: wren(),
                        at: UnixMillis::new(3),
                    }],
                    handled: Handled {
                        by: PlumeName::parse("ana").unwrap(),
                        at: UnixMillis::new(4),
                        accepted: true,
                    },
                },
                &[],
            )
            .await
            .unwrap();
    }

    async fn waiting_for_a_person(api: &GrpcBoardApi) -> usize {
        api.questions()
            .await
            .unwrap()
            .asked
            .iter()
            .filter(|asked| matches!(asked.question.stage(), Stage::AwaitsPerson))
            .count()
    }

    async fn found_in_threads(api: &GrpcBoardApi) -> usize {
        api.list_projects(false)
            .await
            .unwrap()
            .projects
            .iter()
            .flat_map(|listed| &listed.open)
            .map(|open| open.asked.len())
            .sum()
    }

    #[tokio::test]
    async fn every_waiting_question_is_found_in_a_thread_and_a_reply_there_answers_it() {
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
        store
            .add_work(&Work {
                id: work("store"),
                project: project(),
                label: Title::parse("store").unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            })
            .await
            .unwrap();
        sent(&store, "store", "rotate").await;
        asked(&store, "rotate", "Daily or hourly?").await;
        asked(&store, "stray", "Which branch holds the fix?").await;
        let api = serve(store);

        assert_eq!(waiting_for_a_person(&api).await, 2);
        assert_eq!(found_in_threads(&api).await, 2);
        let view = api.read_project(&project(), None, false).await.unwrap();
        let asked_in = |id: &str| {
            view.open
                .iter()
                .find(|open| open.work.id == work(id))
                .map(|open| open.asked.clone())
                .unwrap_or_default()
        };
        let sent_question = asked_in("store");
        assert_eq!(sent_question.len(), 1);
        let statement = sent_question[0].question.statement();
        assert_eq!(statement.question.as_str(), "Daily or hourly?");
        assert_eq!(statement.facts.as_str(), "Both are used today.");
        assert_eq!(statement.choices.as_slice().len(), 1);
        assert_eq!(asked_in("other-questions").len(), 1);

        api.say_in_project(
            &project(),
            Some(&work("store")),
            &wren(),
            &prose("Daily."),
            &[],
        )
        .await
        .unwrap();
        assert_eq!(waiting_for_a_person(&api).await, 1);
        assert_eq!(found_in_threads(&api).await, 1);
        api.claim(
            &ItemName::parse("rotate").unwrap(),
            &PlumeName::parse("tern").unwrap(),
        )
        .await
        .unwrap();

        api.say_in_project(
            &project(),
            Some(&work("other-questions")),
            &wren(),
            &prose("The release branch."),
            &[],
        )
        .await
        .unwrap();
        assert_eq!(waiting_for_a_person(&api).await, 0);
        assert_eq!(found_in_threads(&api).await, 0);
    }

    #[tokio::test]
    async fn a_reply_naming_a_question_answers_that_one_against_the_real_server() {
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
        asked(&store, "stray", "Which branch holds the fix?").await;
        asked(&store, "loose", "Is a footer wanted?").await;
        let api = serve(store);
        let view = api.read_project(&project(), None, false).await.unwrap();
        let chosen = view.open[0]
            .asked
            .iter()
            .find(|asked| asked.question.statement().question.as_str() == "Is a footer wanted?")
            .unwrap()
            .question
            .id
            .clone();

        api.reply_in_project(
            &project(),
            &work("other-questions"),
            &wren(),
            &prose("Yes."),
            &[],
            Some(&chosen),
        )
        .await
        .unwrap();

        assert_eq!(waiting_for_a_person(&api).await, 1);
        assert_eq!(found_in_threads(&api).await, 1);
        let left = api.read_project(&project(), None, false).await.unwrap();
        assert_eq!(
            left.open[0].asked[0].question.statement().question.as_str(),
            "Which branch holds the fix?"
        );
    }

    #[tokio::test]
    async fn questions_are_found_in_a_thread_even_before_any_project_was_started() {
        let store = InMemoryItemStore::new();
        asked(&store, "stray", "Which branch holds the fix?").await;
        let api = serve(store);

        assert_eq!(waiting_for_a_person(&api).await, 1);
        assert_eq!(found_in_threads(&api).await, 1);
    }

    async fn designer_chat() -> (
        ProjectServiceClient<tonic::transport::Channel>,
        GrpcBoardApi,
    ) {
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
        store
            .add_work(&Work {
                id: work("login"),
                project: project(),
                label: Title::parse("Login").unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            })
            .await
            .unwrap();
        let url = serve_url(store);
        let api = GrpcBoardApi::new(&url).unwrap();
        let chat = ProjectServiceClient::connect(url).await.unwrap();
        (chat, api)
    }

    async fn wait_for_the_designer(
        chat: &mut ProjectServiceClient<tonic::transport::Channel>,
        api: &GrpcBoardApi,
    ) {
        api.say_in_project(
            &project(),
            Some(&work("login")),
            &PlumeName::parse("sam").unwrap(),
            &prose("draw the login"),
            &[],
        )
        .await
        .unwrap();
        chat.take_chat_reply(pb::TakeChatReplyRequest {
            plume: "wren".to_owned(),
            repos: Vec::new(),
            tags: Vec::new(),
            craft: None,
        })
        .await
        .unwrap();
    }

    fn reply(designs: Vec<pb::Design>) -> pb::AnswerChatReplyRequest {
        pb::AnswerChatReplyRequest {
            project: "plumage".to_owned(),
            work: "login".to_owned(),
            plume: "wren".to_owned(),
            text: "here".to_owned(),
            file_under: None,
            ruling: None,
            drafts: Vec::new(),
            designs,
        }
    }

    fn design(name: &str, html: &str) -> pb::Design {
        pb::Design {
            name: name.to_owned(),
            html: html.to_owned(),
        }
    }

    #[tokio::test]
    async fn designs_are_kept_by_version_and_unsafe_pages_are_refused_with_a_reason() {
        let (mut chat, api) = designer_chat().await;
        wait_for_the_designer(&mut chat, &api).await;

        let refused = chat
            .answer_chat_reply(reply(vec![
                design("login", "<p>fine</p>"),
                design("bad", "<p onclick=\"go()\">x</p>"),
            ]))
            .await
            .unwrap_err();
        let fields = plumage_client_api::status_to_project_error(refused);
        assert!(matches!(fields, ProjectApiError::InvalidFields(fields) if fields == ["designs"]));
        let none = chat
            .list_designs(pb::ListDesignsRequest {
                project: "plumage".to_owned(),
            })
            .await
            .unwrap()
            .into_inner();
        assert_eq!(none.designs.len(), 0);

        let first = chat
            .answer_chat_reply(reply(vec![design("login", "<p>one</p>")]))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(first.designs[0].version, 1);
        wait_for_the_designer(&mut chat, &api).await;
        let second = chat
            .answer_chat_reply(reply(vec![design("login", "<p>two</p>")]))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(second.designs[0].version, 2);

        let read = |version| pb::ReadDesignRequest {
            project: "plumage".to_owned(),
            name: "login".to_owned(),
            version,
        };
        assert_eq!(
            chat.read_design(read(1)).await.unwrap().into_inner().html,
            "<p>one</p>"
        );
        assert_eq!(
            chat.read_design(read(0)).await.unwrap().into_inner().html,
            "<p>two</p>"
        );
        assert!(chat.read_design(read(3)).await.is_err());
    }

    #[tokio::test]
    async fn a_person_signs_off_by_click_or_words_and_designers_and_plumes_are_refused() {
        let (mut chat, api) = designer_chat().await;
        wait_for_the_designer(&mut chat, &api).await;
        chat.answer_chat_reply(reply(vec![design("login", "<p>one</p>")]))
            .await
            .unwrap();
        wait_for_the_designer(&mut chat, &api).await;
        chat.answer_chat_reply(reply(vec![design("login", "<p>two</p>")]))
            .await
            .unwrap();
        let login = plumage_kernel::Line::parse("login").unwrap();

        for refused in ["wren", "wren-for-sam"] {
            let by = PlumeName::parse(refused).unwrap();
            let error = api
                .sign_off_design(&project(), &login, Some(1), &by)
                .await
                .unwrap_err();
            assert!(
                matches!(error, ProjectApiError::NotAPerson { by: named } if named == by),
                "{refused}"
            );
        }
        assert_eq!(api.list_sign_offs(&project()).await.unwrap().len(), 0);

        let sam = PlumeName::parse("sam").unwrap();
        let clicked = api
            .sign_off_design(&project(), &login, Some(1), &sam)
            .await
            .unwrap();
        assert_eq!((clicked.version, clicked.by.clone()), (1, sam.clone()));
        let signed = api.list_sign_offs(&project()).await.unwrap();
        assert_eq!(signed, [clicked]);

        api.say_in_project(
            &project(),
            Some(&work("login")),
            &sam,
            &prose("Sign off login v2."),
            &[],
        )
        .await
        .unwrap();
        let signed = api.list_sign_offs(&project()).await.unwrap();
        assert_eq!(signed.len(), 1);
        assert_eq!((signed[0].version, signed[0].by.clone()), (2, sam));
    }

    #[tokio::test]
    async fn an_item_waiting_for_a_design_is_offered_only_after_a_person_signs_it_off() {
        let (mut chat, api) = designer_chat().await;
        wait_for_the_designer(&mut chat, &api).await;
        chat.answer_chat_reply(reply(vec![design("login", "<p>one</p>")]))
            .await
            .unwrap();
        let login = Line::parse("login").unwrap();
        let waiting = plumage_client_app::Draft {
            name: ItemName::parse("build-login").unwrap(),
            title: Title::parse("Build the login").unwrap(),
            verifies: None,
            level: ItemLevel::Standard,
            tags: Vec::new(),
            brief: plumage_client_app::Brief {
                outcome: Some(Outcome::parse("The login works as drawn.").unwrap()),
                repo: Some(RepoName::parse("plumage").unwrap()),
                ..plumage_client_app::Brief::default()
            },
            links: plumage_client_app::Links {
                design: Some(plumage_kernel::DesignWait {
                    project: project(),
                    name: login.clone(),
                }),
                ..plumage_client_app::Links::default()
            },
        };
        api.add(&waiting).await.unwrap();
        let assignee = plumage_client_app::Assignee {
            plume: PlumeName::parse("tawny").unwrap(),
            repos: vec![RepoName::parse("plumage").unwrap()],
            tags: Vec::new(),
            craft: None,
        };

        assert!(api.assign_item(&assignee).await.unwrap().is_none());
        let board = api.snapshot().await.unwrap().cards;
        let shown = board[0].design.as_ref().unwrap();
        assert_eq!(shown.wait.name, login);
        assert!(!shown.signed_off);

        let sam = PlumeName::parse("sam").unwrap();
        api.sign_off_design(&project(), &login, Some(1), &sam)
            .await
            .unwrap();

        let offered = api.assign_item(&assignee).await.unwrap().unwrap();
        assert_eq!(offered.card.name.as_str(), "build-login");
    }

    #[tokio::test]
    async fn a_project_without_the_design_gate_offers_an_item_that_waits_for_a_design() {
        let (mut chat, api) = designer_chat().await;
        wait_for_the_designer(&mut chat, &api).await;
        chat.answer_chat_reply(reply(vec![design("login", "<p>one</p>")]))
            .await
            .unwrap();
        let login = Line::parse("login").unwrap();
        let waiting = plumage_client_app::Draft {
            name: ItemName::parse("build-login").unwrap(),
            title: Title::parse("Build the login").unwrap(),
            verifies: None,
            level: ItemLevel::Standard,
            tags: Vec::new(),
            brief: plumage_client_app::Brief {
                outcome: Some(Outcome::parse("The login works as drawn.").unwrap()),
                repo: Some(RepoName::parse("plumage").unwrap()),
                ..plumage_client_app::Brief::default()
            },
            links: plumage_client_app::Links {
                design: Some(plumage_kernel::DesignWait {
                    project: project(),
                    name: login.clone(),
                }),
                ..plumage_client_app::Links::default()
            },
        };
        api.add(&waiting).await.unwrap();
        let assignee = plumage_client_app::Assignee {
            plume: PlumeName::parse("tawny").unwrap(),
            repos: vec![RepoName::parse("plumage").unwrap()],
            tags: Vec::new(),
            craft: None,
        };

        assert!(api.assign_item(&assignee).await.unwrap().is_none());
        api.change_merge_gates(
            &project(),
            plumage_kernel::GateChange::Remove(plumage_kernel::GateKind::DesignSignOff),
            &PlumeName::parse("sam").unwrap(),
        )
        .await
        .unwrap();

        let offered = api.assign_item(&assignee).await.unwrap().unwrap();
        assert_eq!(offered.card.name.as_str(), "build-login");
    }

    fn sam() -> PlumeName {
        PlumeName::parse("sam").unwrap()
    }

    fn login(raw: &str) -> plumage_kernel::TrackerName {
        plumage_kernel::TrackerName::parse(raw).unwrap()
    }

    async fn ideas_served() -> GrpcBoardApi {
        use plumage_backend_app::{ConnectIdeas, SyncIdeas};
        use plumage_backend_domain::SeenIdea;
        use plumage_backend_testing::InMemoryTracker;

        let store = stocked().await;
        let clock = FixedClock::at(UnixMillis::new(10));
        ConnectIdeas {
            store: &store,
            clock: &clock,
        }
        .run(
            &sam(),
            &project(),
            IdeaHost::GitHub,
            &login("moon"),
            &login("plumage"),
            &[login("sam")],
        )
        .await
        .unwrap();
        let tracker = InMemoryTracker::new();
        for (number, author) in [(1, "sam"), (2, "mallory")] {
            tracker.set_open(SeenIdea {
                number,
                title: format!("Idea {number}"),
                body: "Please.".into(),
                author: Some(login(author)),
                created_at: UnixMillis::new(20),
                edits: Vec::new(),
                labels: Vec::new(),
                blocked_by: Vec::new(),
            });
        }
        SyncIdeas {
            store: &store,
            tracker: &tracker,
            clock: &clock,
            default_checks: &DefaultChecks::default(),
        }
        .run()
        .await
        .unwrap();
        serve(store)
    }

    #[tokio::test]
    async fn a_person_connects_a_gitlab_project_inside_groups_and_a_github_owner_cannot_be_one() {
        let api = ideas_served().await;
        let nested = plumage_kernel::TrackerName::parse_namespace("moon/tools").unwrap();

        assert!(matches!(
            api.connect_ideas(
                &sam(),
                &project(),
                IdeaHost::GitHub,
                &nested,
                &login("plumage"),
                &[login("sam")],
            )
            .await,
            Err(ProjectApiError::InvalidFields(_))
        ));
        api.connect_ideas(
            &sam(),
            &project(),
            IdeaHost::GitLab,
            &nested,
            &login("plumage"),
            &[login("sam")],
        )
        .await
        .unwrap();

        let source = api.read_ideas(&project()).await.unwrap().source.unwrap();
        assert_eq!(
            (source.host, source.owner, source.repo),
            (IdeaHost::GitLab, nested, login("plumage"))
        );
    }

    #[tokio::test]
    async fn ideas_come_in_from_the_tracker_and_a_person_reads_and_sets_them_over_the_wire() {
        use plumage_kernel::IdeaLevel;

        let api = ideas_served().await;

        let read = api.read_ideas(&project()).await.unwrap();
        let source = read.source.unwrap();
        assert_eq!(
            (source.owner.as_str(), source.repo.as_str()),
            ("moon", "plumage")
        );
        let ideas: Vec<_> = read
            .ideas
            .iter()
            .map(|idea| (idea.number, idea.level, idea.held, idea.title.as_str()))
            .collect();
        assert_eq!(
            ideas,
            [
                (1, IdeaLevel::WorkItOut, false, "Idea 1"),
                (2, IdeaLevel::WorkItOut, true, "")
            ]
        );
        assert_eq!(
            read.ideas[0].url,
            "https://github.com/moon/plumage/issues/1"
        );
        assert_eq!(
            read.ideas[0].work.as_ref().map(ToString::to_string),
            Some("idea-1".to_owned())
        );
        assert_eq!(read.ideas[1].work, None);

        api.set_idea_level(&sam(), &project(), 1, IdeaLevel::BuildIt)
            .await
            .unwrap();
        assert_eq!(
            api.read_ideas(&project()).await.unwrap().ideas[0].level,
            IdeaLevel::BuildIt
        );
        assert!(matches!(
            api.read_ideas(&ProjectId::parse("ghost").unwrap()).await,
            Err(ProjectApiError::UnknownProject)
        ));
    }

    #[tokio::test]
    async fn only_a_person_changes_where_ideas_come_from_or_how_far_one_goes() {
        use plumage_kernel::IdeaLevel;

        let api = ideas_served().await;
        let designer = PlumeName::parse("wren-for-sam").unwrap();

        assert!(matches!(
            api.set_idea_level(&sam(), &project(), 9, IdeaLevel::Keep)
                .await,
            Err(ProjectApiError::InvalidFields(_))
        ));
        assert!(matches!(
            api.set_idea_level(&designer, &project(), 1, IdeaLevel::BuildIt)
                .await,
            Err(ProjectApiError::NotAPerson { .. })
        ));
        assert!(matches!(
            api.connect_ideas(
                &designer,
                &project(),
                IdeaHost::GitHub,
                &login("moon"),
                &login("x"),
                &[login("eve")]
            )
            .await,
            Err(ProjectApiError::NotAPerson { .. })
        ));
        assert!(matches!(
            api.disconnect_ideas(&designer, &project()).await,
            Err(ProjectApiError::NotAPerson { .. })
        ));
        assert!(matches!(
            api.connect_ideas(
                &sam(),
                &project(),
                IdeaHost::GitHub,
                &login("moon"),
                &login("x"),
                &[],
            )
            .await,
            Err(ProjectApiError::InvalidFields(_))
        ));
        let kept = api.read_ideas(&project()).await.unwrap();
        assert_eq!(kept.source.unwrap().people, [login("sam")]);
        assert_eq!(kept.ideas[0].level, IdeaLevel::WorkItOut);

        api.disconnect_ideas(&sam(), &project()).await.unwrap();
        let gone = api.read_ideas(&project()).await.unwrap();
        assert_eq!((gone.source, gone.ideas.len()), (None, 0));
        assert!(matches!(
            api.disconnect_ideas(&sam(), &project()).await,
            Err(ProjectApiError::InvalidFields(_))
        ));

        api.connect_ideas(
            &sam(),
            &project(),
            IdeaHost::Linear,
            &login("eng"),
            &login("all"),
            &[login("ada")],
        )
        .await
        .unwrap();
        let linear = api.read_ideas(&project()).await.unwrap().source.unwrap();
        assert_eq!(
            (linear.host, linear.owner, linear.repo),
            (IdeaHost::Linear, login("eng"), login("all"))
        );
    }

    #[tokio::test]
    async fn a_person_changes_a_projects_gates_over_the_wire_and_each_change_is_kept() {
        let (_chat, api) = designer_chat().await;
        let sam = PlumeName::parse("sam").unwrap();

        let start = api.merge_gates(&project()).await.unwrap();
        assert_eq!(start.gates.in_order(), plumage_kernel::GateKind::ALL);
        assert_eq!(start.changes, []);

        let changed = api
            .change_merge_gates(
                &project(),
                plumage_kernel::GateChange::Remove(plumage_kernel::GateKind::YourApproval),
                &sam,
            )
            .await
            .unwrap();
        assert!(!changed.gates.has(plumage_kernel::GateKind::YourApproval));
        assert_eq!(changed.changes.len(), 1);
        assert_eq!(changed.changes[0].by, sam);
        assert_eq!(changed.changes[0].what.as_str(), "removed Your approval");
        assert_eq!(api.merge_gates(&project()).await.unwrap(), changed);

        let refused = api
            .change_merge_gates(
                &project(),
                plumage_kernel::GateChange::Remove(plumage_kernel::GateKind::FitsOnMain),
                &sam,
            )
            .await
            .unwrap_err();
        assert!(matches!(refused, ProjectApiError::InvalidFields(_)));
        let loose = api
            .item_merge_gates(&ItemName::parse("no-project-sent-this").unwrap())
            .await
            .unwrap();
        assert_eq!(loose.in_order(), plumage_kernel::GateKind::ALL);
    }

    #[tokio::test]
    async fn what_aerie_did_is_listed_over_the_wire_and_a_kind_turned_off_is_refused() {
        use plumage_kernel::{AerieAct, AerieKind};
        let (_chat, api) = designer_chat().await;
        let sam = PlumeName::parse("sam").unwrap();
        let act = |kind, at, did: &str| AerieAct {
            kind,
            at: UnixMillis::new(at),
            woken_by: Line::parse("a question waited an hour").unwrap(),
            did: Line::parse(did).unwrap(),
            why: Line::parse("the spec answers it").unwrap(),
        };
        let first = act(AerieKind::AnswerQuestions, 10, "answered it");
        let second = act(AerieKind::PutFixesOnBoard, 20, "added a fix");
        api.record_aerie_act(&project(), &first).await.unwrap();
        api.record_aerie_act(&project(), &second).await.unwrap();
        let seen = api.read_aerie(&project()).await.unwrap();
        assert_eq!(seen.acts, [second.clone(), first.clone()]);
        assert_eq!(seen.switches.off(), []);

        let designer = PlumeName::parse("owl-for-sam").unwrap();
        assert!(matches!(
            api.set_aerie_allowed(&project(), AerieKind::PutFixesOnBoard, false, &designer)
                .await,
            Err(ProjectApiError::NotAPerson { .. })
        ));
        let off = api
            .set_aerie_allowed(&project(), AerieKind::PutFixesOnBoard, false, &sam)
            .await
            .unwrap();
        assert_eq!(off.off(), [AerieKind::PutFixesOnBoard]);
        assert!(matches!(
            api.record_aerie_act(&project(), &act(AerieKind::PutFixesOnBoard, 30, "again"))
                .await,
            Err(ProjectApiError::AerieTurnedOff {
                kind: AerieKind::PutFixesOnBoard
            })
        ));
        api.record_aerie_act(
            &project(),
            &act(AerieKind::GetStuckWorkGoing, 40, "restarted"),
        )
        .await
        .unwrap();
        let after = api.read_aerie(&project()).await.unwrap();
        assert_eq!(after.acts.len(), 3);
        assert_eq!(after.switches.off(), [AerieKind::PutFixesOnBoard]);
        let back = api
            .set_aerie_allowed(&project(), AerieKind::PutFixesOnBoard, true, &sam)
            .await
            .unwrap();
        assert_eq!(back.off(), []);
    }

    #[tokio::test]
    async fn how_often_aerie_is_woken_is_set_over_the_wire_by_a_person_only() {
        let (_chat, api) = designer_chat().await;
        let sam = PlumeName::parse("sam").unwrap();
        let designer = PlumeName::parse("owl-for-sam").unwrap();
        assert!(matches!(
            api.set_aerie_limit(&project(), 4, &designer).await,
            Err(ProjectApiError::NotAPerson { .. })
        ));
        assert_eq!(api.set_aerie_limit(&project(), 4, &sam).await.unwrap(), 4);
        assert!(matches!(
            api.set_aerie_limit(&ProjectId::parse("nowhere").unwrap(), 4, &sam)
                .await,
            Err(ProjectApiError::UnknownProject)
        ));
    }

    #[tokio::test]
    async fn run_a_command_and_cost_limit_are_added_set_moved_and_removed_over_the_wire() {
        use plumage_kernel::{Gate, GateChange, GateKind, Micros};
        let (_chat, api) = designer_chat().await;
        let sam = PlumeName::parse("sam").unwrap();
        let command = Gate::parse("run-command:just gate").unwrap();
        let limit = Gate::CostLimit(Micros(5_000_000));

        for gate in [command.clone(), limit] {
            api.change_merge_gates(&project(), GateChange::Add { gate, place: None }, &sam)
                .await
                .unwrap();
        }
        let set = api
            .change_merge_gates(
                &project(),
                GateChange::Set(Gate::CostLimit(Micros(7_500_000))),
                &sam,
            )
            .await
            .unwrap();
        assert_eq!(
            set.gates.gates().last(),
            Some(&Gate::CostLimit(Micros(7_500_000)))
        );
        let moved = api
            .change_merge_gates(
                &project(),
                GateChange::Move {
                    gate: GateKind::CostLimit,
                    place: 4,
                },
                &sam,
            )
            .await
            .unwrap();
        assert_eq!(moved.gates.in_order()[3], GateKind::CostLimit);
        assert_eq!(api.merge_gates(&project()).await.unwrap(), moved);
        assert!(moved.gates.gates().contains(&command));
        assert_eq!(moved.changes.len(), 4);

        for kind in [GateKind::RunCommand, GateKind::CostLimit] {
            api.change_merge_gates(&project(), GateChange::Remove(kind), &sam)
                .await
                .unwrap();
        }
        let left = api.merge_gates(&project()).await.unwrap();
        assert!(!left.gates.has(GateKind::RunCommand));
        assert!(!left.gates.has(GateKind::CostLimit));
    }

    #[tokio::test]
    async fn your_approval_is_set_to_everything_and_back_over_the_wire() {
        use plumage_kernel::{Approval, Gate, GateChange};
        let (_chat, api) = designer_chat().await;
        let sam = PlumeName::parse("sam").unwrap();
        let everything = Gate::parse("your-approval:everything").unwrap();
        assert_eq!(everything, Gate::YourApproval(Approval::Everything));

        let set = api
            .change_merge_gates(&project(), GateChange::Set(everything.clone()), &sam)
            .await
            .unwrap();
        assert_eq!(set.gates.gates().last(), Some(&everything));
        assert_eq!(
            set.changes[0].what.as_str(),
            "set Your approval (everything)"
        );
        assert_eq!(api.merge_gates(&project()).await.unwrap(), set);

        let back = api
            .change_merge_gates(
                &project(),
                GateChange::Set(Gate::YourApproval(Approval::ProtectedFiles)),
                &sam,
            )
            .await
            .unwrap();
        assert_eq!(back.gates.gates().last().unwrap().text(), "your-approval");
        let same = api
            .change_merge_gates(
                &project(),
                GateChange::Set(Gate::YourApproval(Approval::ProtectedFiles)),
                &sam,
            )
            .await
            .unwrap_err();
        assert!(matches!(same, ProjectApiError::InvalidFields(_)));
    }

    #[tokio::test]
    async fn the_roost_reads_designs_and_uploads_a_picture_or_why_there_is_none() {
        let (mut chat, api) = designer_chat().await;
        wait_for_the_designer(&mut chat, &api).await;
        chat.answer_chat_reply(reply(vec![
            design("login", "<p>one</p>"),
            design("home", "<p>home</p>"),
        ]))
        .await
        .unwrap();
        let login = plumage_kernel::Line::parse("login").unwrap();

        let versions = api.list_designs(&project()).await.unwrap();
        assert_eq!(
            versions
                .iter()
                .map(|made| (made.name.as_str(), made.version))
                .collect::<Vec<_>>(),
            [("home", 1), ("login", 1)]
        );
        assert_eq!(
            api.read_design(&project(), &login, 1).await.unwrap().html,
            "<p>one</p>"
        );
        assert_eq!(api.list_previewed(&project()).await.unwrap().len(), 0);

        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[1, 2, 3]);
        let picture = plumage_kernel::DesignPreview {
            name: login.clone(),
            version: 1,
            preview: plumage_kernel::Preview::Picture(
                plumage_kernel::ChatImage::parse("login", png).unwrap(),
            ),
        };
        let failed = plumage_kernel::DesignPreview {
            name: plumage_kernel::Line::parse("home").unwrap(),
            version: 1,
            preview: plumage_kernel::Preview::Failed(plumage_kernel::PreviewFailure::new(
                &project(),
                &plumage_kernel::Line::parse("home").unwrap(),
                1,
                "no browser was found",
            )),
        };
        api.keep_design_preview(&project(), &picture).await.unwrap();
        api.keep_design_preview(&project(), &failed).await.unwrap();

        let previewed = api.list_previewed(&project()).await.unwrap();
        assert_eq!(previewed.len(), 2);
        let read = chat
            .read_design_preview(pb::ReadDesignPreviewRequest {
                project: "plumage".to_owned(),
                name: "home".to_owned(),
                version: 1,
            })
            .await
            .unwrap()
            .into_inner();
        let Some(pb::design_preview::Preview::Failure(failure)) = read.preview.unwrap().preview
        else {
            panic!("expected the failure to be kept");
        };
        assert_eq!(failure.reason, "no browser was found");
        assert_eq!(failure.link, "plumage:design/plumage/1/home");
        let picture_back = chat
            .read_design_preview(pb::ReadDesignPreviewRequest {
                project: "plumage".to_owned(),
                name: "login".to_owned(),
                version: 1,
            })
            .await
            .unwrap()
            .into_inner();
        assert!(matches!(
            picture_back.preview.unwrap().preview,
            Some(pb::design_preview::Preview::Picture(_))
        ));

        let unknown = plumage_kernel::DesignPreview {
            version: 9,
            ..picture
        };
        assert!(matches!(
            api.keep_design_preview(&project(), &unknown).await,
            Err(ProjectApiError::InvalidFields(fields)) if fields == ["preview"]
        ));
    }

    async fn decided(store: &InMemoryItemStore, in_work: &str) {
        let proposal = ProposalId::of(&work(in_work), 1);
        let ruling = Ruling {
            decided: Line::parse("Tokens live a day").unwrap(),
            why: prose("It limits a leak."),
            considered: Vec::new(),
        };
        store
            .write_ideas(
                &project(),
                &work(in_work),
                &IdeasWrite::Propose(ChatProposal {
                    id: proposal.clone(),
                    by: wren(),
                    at: UnixMillis::new(2),
                    ruling: Some(ruling.clone()),
                    drafts: Vec::new(),
                    handled: None,
                }),
                &[],
            )
            .await
            .unwrap();
        store
            .write_ideas(
                &project(),
                &work(in_work),
                &IdeasWrite::Accept {
                    proposal,
                    decision: Some(plumage_kernel::Decision {
                        id: DecisionId::of(&work(in_work), 1),
                        answers: None,
                        first: plumage_kernel::Recorded {
                            by: PlumeName::parse("ana").unwrap(),
                            at: UnixMillis::new(3),
                            ruling,
                        },
                        edits: Vec::new(),
                    }),
                    sent: Vec::new(),
                    handled: Handled {
                        by: PlumeName::parse("ana").unwrap(),
                        at: UnixMillis::new(4),
                        accepted: true,
                    },
                },
                &[],
            )
            .await
            .unwrap();
    }

    async fn spec_store() -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        for id in ["plumage", "elsewhere"] {
            store
                .add_project(&Project {
                    id: ProjectId::parse(id).unwrap(),
                    title: Title::parse(id).unwrap(),
                    created_at: UnixMillis::new(1),
                    suspended: None,
                })
                .await
                .unwrap();
            store
                .add_work(&Work {
                    id: work("tokens"),
                    project: ProjectId::parse(id).unwrap(),
                    label: Title::parse("Tokens").unwrap(),
                    state: WorkState::Open,
                    waiting: None,
                    archived: false,
                    awaited: None,
                })
                .await
                .unwrap();
        }
        decided(&store, "tokens").await;
        asked(&store, "tokens-build", "How long should a token live?").await;
        store
    }

    #[tokio::test]
    async fn a_spec_is_written_rewritten_and_read_over_the_wire_with_who_answered() {
        use plumage_kernel::{AnswerText, Giver, Settlement, SpecCause, SpecLineId};
        let api = serve(spec_store().await);
        let aerie = PlumeName::parse("aerie-for-tawny").unwrap();
        let agreed = SpecCause::Agreed(DecisionId::of(&work("tokens"), 1));
        let first = api
            .write_spec_line(
                &project(),
                &work("tokens"),
                &aerie,
                &Line::parse("Tokens live a day").unwrap(),
                &agreed,
            )
            .await
            .unwrap();
        assert_eq!(first.id, SpecLineId::of(&work("tokens"), 1));

        let question = plumage_kernel::QuestionId::of(&ItemName::parse("tokens-build").unwrap(), 1);
        let cause = SpecCause::Answered(question.clone());
        let unanswered = api
            .rewrite_spec_line(
                &project(),
                &first.id,
                &aerie,
                &Line::parse("Tokens live an hour").unwrap(),
                &cause,
            )
            .await;
        assert!(matches!(unanswered, Err(ProjectApiError::InvalidFields(_))));
        api.answer(
            &question,
            &PlumeName::parse("kite-for-tawny").unwrap(),
            &AnswerText::parse("An hour.").unwrap(),
        )
        .await
        .unwrap();
        let rewritten = api
            .rewrite_spec_line(
                &project(),
                &first.id,
                &aerie,
                &Line::parse("Tokens live an hour").unwrap(),
                &cause,
            )
            .await
            .unwrap();
        assert_eq!(rewritten.first.text.as_str(), "Tokens live a day");
        assert_eq!(rewritten.latest().cause, cause);
        let same = api
            .rewrite_spec_line(
                &project(),
                &first.id,
                &aerie,
                &Line::parse("Tokens live an hour").unwrap(),
                &cause,
            )
            .await;
        assert!(matches!(same, Err(ProjectApiError::InvalidFields(_))));

        let settled = Settlement::Asked(question.clone());
        let item = ItemName::parse("tokens-build").unwrap();
        let kept = api
            .report_built_differently(
                &project(),
                &item,
                &wren(),
                &first.id,
                &Line::parse("Tokens live ten minutes").unwrap(),
                &settled,
            )
            .await
            .unwrap();
        assert_eq!(kept.settled, settled);

        let spec = api.read_spec(&project(), &work("tokens")).await.unwrap();
        assert_eq!(spec.lines, vec![rewritten]);
        assert_eq!(spec.built_differently, vec![kept]);
        let [given] = spec.answers.as_slice() else {
            panic!("one answer behind the rewrite");
        };
        assert_eq!(
            given.giver,
            Giver::Agent {
                plume: PlumeName::parse("kite").unwrap(),
                for_person: Some(PlumeName::parse("tawny").unwrap()),
            }
        );

        let elsewhere = ProjectId::parse("elsewhere").unwrap();
        let other = api.read_spec(&elsewhere, &work("tokens")).await.unwrap();
        assert!(other.lines.is_empty() && other.built_differently.is_empty());
        let missing = api.read_spec(&project(), &work("nowhere")).await;
        assert!(matches!(missing, Err(ProjectApiError::UnknownWork)));
    }

    fn feature(project: &str, work: &str) -> pb::WorkRef {
        pb::WorkRef {
            project: project.to_owned(),
            work: work.to_owned(),
        }
    }

    async fn two_projects_of_features() -> ProjectServiceClient<tonic::transport::Channel> {
        let store = InMemoryItemStore::new();
        for (project, work, label) in [
            ("shop", "cart", "Shopping cart"),
            ("shop", "pay", "Paying"),
            ("accounts", "login", "Logging in"),
        ] {
            let project = ProjectId::parse(project).unwrap();
            if !store
                .projects()
                .await
                .unwrap()
                .iter()
                .any(|held| held.id == project)
            {
                store
                    .add_project(&Project {
                        id: project.clone(),
                        title: Title::parse("A project").unwrap(),
                        created_at: UnixMillis::new(1),
                        suspended: None,
                    })
                    .await
                    .unwrap();
            }
            store
                .add_work(&Work {
                    id: WorkId::parse(work).unwrap(),
                    project,
                    label: Title::parse(label).unwrap(),
                    state: WorkState::Open,
                    waiting: None,
                    archived: false,
                    awaited: None,
                })
                .await
                .unwrap();
        }
        ProjectServiceClient::connect(serve_url(store))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn features_wait_on_each_other_across_projects_and_a_loop_is_refused_naming_them() {
        let mut chat = two_projects_of_features().await;
        let link = |work: pb::WorkRef, needs: pb::WorkRef| pb::AddWorkWaitRequest {
            work: Some(work),
            needs: Some(needs),
        };
        chat.add_work_wait(link(feature("shop", "cart"), feature("accounts", "login")))
            .await
            .unwrap();
        chat.add_work_wait(link(feature("accounts", "login"), feature("shop", "pay")))
            .await
            .unwrap();

        let read = chat
            .read_work_waits(pb::ReadWorkWaitsRequest {
                work: Some(feature("accounts", "login")),
            })
            .await
            .unwrap()
            .into_inner();
        let labels = |named: &[pb::NamedWorkRef]| -> Vec<String> {
            named.iter().map(|named| named.label.clone()).collect()
        };
        assert_eq!(labels(&read.needs), ["Paying"]);
        assert_eq!(labels(&read.needed_by), ["Shopping cart"]);

        let refused = chat
            .add_work_wait(link(feature("shop", "pay"), feature("shop", "cart")))
            .await
            .unwrap_err();
        assert_eq!(refused.code(), tonic::Code::FailedPrecondition);
        for named in [
            "Paying (shop)",
            "Shopping cart (shop)",
            "Logging in (accounts)",
        ] {
            assert!(refused.message().contains(named), "{}", refused.message());
        }

        chat.remove_work_wait(pb::RemoveWorkWaitRequest {
            work: Some(feature("shop", "cart")),
            needs: Some(feature("accounts", "login")),
        })
        .await
        .unwrap();
        chat.add_work_wait(link(feature("shop", "pay"), feature("shop", "cart")))
            .await
            .unwrap();
        let gone = chat
            .remove_work_wait(pb::RemoveWorkWaitRequest {
                work: Some(feature("shop", "cart")),
                needs: Some(feature("accounts", "login")),
            })
            .await
            .unwrap_err();
        assert_eq!(gone.code(), tonic::Code::InvalidArgument);
        let unknown = chat
            .read_work_waits(pb::ReadWorkWaitsRequest {
                work: Some(feature("shop", "nowhere")),
            })
            .await
            .unwrap_err();
        assert_eq!(unknown.code(), tonic::Code::NotFound);
    }

    #[tokio::test]
    async fn joining_features_that_wait_through_another_project_is_refused_naming_them() {
        let mut chat = two_projects_of_features().await;
        let link = |work: pb::WorkRef, needs: pb::WorkRef| pb::AddWorkWaitRequest {
            work: Some(work),
            needs: Some(needs),
        };
        chat.add_work_wait(link(feature("shop", "pay"), feature("accounts", "login")))
            .await
            .unwrap();
        chat.add_work_wait(link(feature("accounts", "login"), feature("shop", "cart")))
            .await
            .unwrap();

        let refused = chat
            .join_work(pb::JoinWorkRequest {
                project: "shop".to_owned(),
                from: "cart".to_owned(),
                into: "pay".to_owned(),
            })
            .await
            .unwrap_err();

        assert_eq!(refused.code(), tonic::Code::FailedPrecondition);
        for named in ["Paying (shop)", "Logging in (accounts)"] {
            assert!(refused.message().contains(named), "{}", refused.message());
        }
        let read = chat
            .read_work_waits(pb::ReadWorkWaitsRequest {
                work: Some(feature("shop", "cart")),
            })
            .await
            .unwrap()
            .into_inner();
        assert_eq!(read.needed_by.len(), 1);
    }
}
