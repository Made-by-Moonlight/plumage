#[cfg(test)]
mod designer {
    use std::collections::BTreeSet;
    use std::future::{Future, poll_fn};
    use std::pin::{Pin, pin};
    use std::task::Poll;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        AgentAnswer, AgentCall, AgentSession, Asking, BoardApi, BoardApiError, BrainCallError,
        BrainLearn, Clock, DesignApiError, Doing, Draft, Keeper, PlumeSetup, ProjectApi as _,
        ReadRepoError, RecordAnswerError, RemoteAddress, Reply, RepoSource, Role, Roost, Seat,
        Standing, Whoami, WhoamiError, WriteReplyError,
    };
    use plumage_client_domain::{Brief, CardState, Links};
    use plumage_client_testing::workspace_contract::{DEFAULT_BRANCH, Hands};
    use plumage_client_testing::{
        FakeAgent, FakeBoardApi, FakeClock, FakeEnding, FakeRoostPorts, FakeStep, FakeWorkspaces,
        InjectedFault,
    };
    use plumage_kernel::{
        AnswerText, Awaited, BrainEntry, ChatFiling, Choice, Choices, Closing, CommitId, Decision,
        DecisionId, DraftItem, EntryKind, EntryName, Fault, ItemName, Line, Message, PlumeName,
        Project, ProjectId, ProposedRepo, Prose, QuestionId, Recorded, RepoName, Ruling, SentItem,
        Settled, Stage, Statement, Tag, Thread, ThreadFiling, ThreadId, ThreadKind, Title,
        TokenUsage, UnixMillis, Work, WorkId, WorkState,
    };

    const HOUR: Duration = Duration::from_hours(1);
    const WHOAMI: FakeStep = FakeStep::Call(AgentCall::Whoami);

    fn owl() -> PlumeName {
        PlumeName::parse("owl").unwrap()
    }

    fn repo() -> RepoName {
        RepoName::parse("plumage").unwrap()
    }

    fn thread_id() -> ThreadId {
        ThreadId::parse("tokens").unwrap()
    }

    fn setup(role: Role) -> PlumeSetup {
        PlumeSetup {
            effort: None,
            plume: owl(),
            harness: "fake".to_owned(),
            model: None,
            tags: Vec::new(),
            role,
        }
    }

    fn source() -> RepoSource {
        RepoSource {
            name: repo(),
            remote: RemoteAddress::new("fake"),
            checks: Vec::new(),
        }
    }

    fn waiting(at: UnixMillis) -> Thread {
        Thread {
            opened_for: None,
            id: thread_id(),
            title: Title::parse("Tokens").unwrap(),
            tags: BTreeSet::new(),
            repo: Some(repo()),
            reads: std::collections::BTreeSet::new(),
            started_by: PlumeName::parse("ana").unwrap(),
            started_at: at,
            messages: vec![Message {
                by: PlumeName::parse("ana").unwrap(),
                at,
                text: "How long should a token live?".parse().unwrap(),
                designer: false,
            }],
            decisions: Vec::new(),
            drafts: Vec::new(),
            sent: Vec::new(),
            closed: None,
            design_agent: true,
            awaited: Some(Awaited {
                asked_at: at,
                hold: None,
            }),
            proposals: Vec::new(),
            untitled: false,
            kind: plumage_kernel::ThreadKind::Feature,
            follows: std::collections::BTreeSet::new(),
            issues: std::collections::BTreeSet::default(),
        }
    }

    fn reply() -> Reply {
        Reply {
            text: "A day: the clock port makes it cheap.".parse().unwrap(),
            ruling: Some(Ruling {
                decided: "Tokens live a day.".parse().unwrap(),
                why: "A leak lasts no longer.".parse().unwrap(),
                considered: vec!["A week".parse().unwrap()],
            }),
            drafts: vec![DraftItem {
                name: ItemName::parse("rotate").unwrap(),
                title: Title::parse("Rotate tokens daily").unwrap(),
                decision: DecisionId::parse("tokens-d9").unwrap(),
                tags: BTreeSet::new(),
                outcome: "No token lives longer than a day.".parse().unwrap(),
                why: None,
                repo: Some(repo()),
                checks: Vec::new(),
                paths: Vec::new(),
                out_of_scope: Vec::new(),
                reads: BTreeSet::new(),
                needs: BTreeSet::new(),
                issues: std::collections::BTreeSet::default(),
                priority: false,
            }],
            threads: Vec::new(),
            repos: Vec::new(),
            filing: None,
        }
    }

    fn notes() -> RepoSource {
        RepoSource {
            name: RepoName::parse("notes").unwrap(),
            remote: RemoteAddress::new("fake-notes"),
            checks: Vec::new(),
        }
    }

    fn agent(steps: impl IntoIterator<Item = FakeStep>) -> FakeAgent {
        FakeAgent {
            steps: steps.into_iter().collect(),
            ending: FakeEnding::Ends(plumage_client_app::TurnEnd::Finished),
        }
    }

    async fn both<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
        let (mut a, mut b) = (pin!(a), pin!(b));
        let (mut left, mut right) = (None, None);
        poll_fn(|context| {
            if left.is_none()
                && let Poll::Ready(output) = a.as_mut().poll(context)
            {
                left = Some(output);
            }
            if right.is_none()
                && let Poll::Ready(output) = b.as_mut().poll(context)
            {
                right = Some(output);
            }
            if left.is_some() && right.is_some() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
        (left.unwrap(), right.unwrap())
    }

    async fn keep(keepers: Vec<Keeper<FakeRoostPorts>>) {
        let mut running: Vec<Pin<Box<dyn Future<Output = ()>>>> = keepers
            .into_iter()
            .map(|keeper| Box::pin(keeper.run()) as Pin<Box<dyn Future<Output = ()>>>)
            .collect();
        poll_fn(|context| {
            running.retain_mut(|keeper| keeper.as_mut().poll(context).is_pending());
            if running.is_empty() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Pause {
        None,
        Builds,
        Design,
    }

    struct World(FakeRoostPorts);

    impl World {
        fn new() -> Self {
            let ports = FakeRoostPorts::default();
            ports
                .workspaces
                .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "readme", "hello")
                .unwrap();
            let (roost, _) = block_on(Roost::open(ports.clone())).unwrap();
            roost.add(&setup(Role::Designer), Some(&source())).unwrap();
            let now = ports.clock.now();
            ports.board.thread_waits(waiting(now));
            let draft = Draft {
                name: ItemName::parse("work").unwrap(),
                title: Title::parse("Some work").unwrap(),
                verifies: None,
                level: plumage_kernel::ItemLevel::Standard,
                tags: Vec::new(),
                brief: Brief {
                    outcome: Some("It works.".parse().unwrap()),
                    repo: Some(repo()),
                    ..Brief::default()
                },
                links: Links::default(),
            };
            block_on(ports.board.add(&draft)).unwrap();
            Self(ports)
        }

        fn run_for(&self, duration: Duration, pause: Pause) -> Doing {
            let clock = self.0.clock.clone();
            let doing = clock.run(async {
                let (roost, keepers) = Roost::open(self.0.clone()).await.unwrap();
                if pause != Pause::None {
                    roost.pause().await.unwrap();
                }
                if pause == Pause::Design {
                    roost.pause_design().await.unwrap();
                }
                let person = async {
                    clock.sleep(duration).await;
                    let doing = roost.status().plumes.remove(0).doing;
                    roost.stop();
                    doing
                };
                both(keep(keepers), person).await.1
            });
            assert_eq!(self.0.harnesses.running(), 0);
            doing.unwrap()
        }

        fn thread(&self) -> Thread {
            self.0.board.design_thread(&thread_id()).unwrap()
        }

        fn calls(&self, call: &str) -> usize {
            let board = self.0.board.calls();
            let files = self.0.workspaces.calls();
            board
                .iter()
                .chain(&files)
                .filter(|one| **one == call)
                .count()
        }
    }

    #[test]
    fn a_designer_replies_once_from_a_fresh_checkout_and_takes_no_item() {
        let world = World::new();
        world
            .0
            .harnesses
            .every_agent(agent([WHOAMI, FakeStep::Call(AgentCall::Reply(reply()))]));

        let doing = world.run_for(HOUR, Pause::None);

        assert_eq!(doing, Doing::Idle);
        assert_eq!(world.0.harnesses.launches().len(), 1);
        let thread = world.thread();
        assert!(thread.awaited.is_none());
        let said = thread.messages.last().unwrap();
        assert!(said.designer && said.by == owl());
        let proposal = &thread.proposals[0];
        assert!(proposal.ruling.is_some() && proposal.handled.is_none());
        assert_eq!(proposal.drafts[0].decision.to_string(), "tokens-d1");
        assert!(thread.decisions.is_empty() && thread.drafts.is_empty());
        assert_eq!(world.calls("open_reading"), 1);
        assert_eq!(world.calls("close_checkout"), 1);
        assert_eq!(world.calls("assign_item"), 0);
        let work = block_on(world.0.board.detail(&ItemName::parse("work").unwrap())).unwrap();
        assert_eq!(work.card.state, CardState::Open);
    }

    #[test]
    fn a_designer_tells_the_board_what_its_reply_spent_in_the_thread_and_on_no_item() {
        let world = World::new();
        world.0.harnesses.reports_usage(TokenUsage {
            input: 10,
            output: 20,
            cache_read: 0,
            cache_write: 0,
        });
        world
            .0
            .harnesses
            .every_agent(agent([WHOAMI, FakeStep::Call(AgentCall::Reply(reply()))]));

        world.run_for(HOUR, Pause::None);

        let reports = world.0.board.design_usage_reports();
        assert_eq!(reports.len(), 1);
        let (thread, who, run) = &reports[0];
        assert_eq!((thread, who), (&thread_id(), &owl()));
        assert_eq!(run.tokens.map(|used| used.output), Some(20));
        assert_eq!(world.0.board.usage_reports().len(), 0);
    }

    #[test]
    fn a_designer_whose_harness_reports_nothing_is_reported_as_having_reported_none() {
        let world = World::new();
        world
            .0
            .harnesses
            .every_agent(agent([WHOAMI, FakeStep::Call(AgentCall::Reply(reply()))]));

        world.run_for(HOUR, Pause::None);

        let reports = world.0.board.design_usage_reports();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].2.tokens, None);
    }

    #[test]
    fn a_designer_that_never_replies_says_so_in_the_thread_and_lets_others_try() {
        let world = World::new();
        world.0.harnesses.every_agent(agent([WHOAMI]));

        world.run_for(HOUR, Pause::None);

        assert_eq!(world.0.harnesses.launches().len(), 3);
        let thread = world.thread();
        let said = thread.messages.last().unwrap();
        assert!(said.designer, "{said:?}");
        assert!(
            said.text.as_str().contains("tried 3 times"),
            "{}",
            said.text
        );
        assert!(thread.awaited.is_none());
        assert_eq!(thread.proposals, [] as [plumage_kernel::Proposal; 0]);
        assert_eq!(world.calls("open_reading"), 3);
        assert_eq!(world.calls("close_checkout"), 3);
    }

    #[test]
    fn a_designer_whose_design_is_paused_starts_no_reply() {
        let world = World::new();
        world
            .0
            .harnesses
            .every_agent(agent([WHOAMI, FakeStep::Call(AgentCall::Reply(reply()))]));

        let doing = world.run_for(HOUR, Pause::Design);

        assert!(
            matches!(doing, Doing::Paused { item: None, .. }),
            "{doing:?}"
        );
        assert_eq!(world.0.harnesses.launches().len(), 0);
        assert!(world.thread().awaited.is_some());
    }

    #[test]
    fn a_designer_goes_on_replying_while_builds_are_paused() {
        let world = World::new();
        world
            .0
            .harnesses
            .every_agent(agent([WHOAMI, FakeStep::Call(AgentCall::Reply(reply()))]));

        let doing = world.run_for(HOUR, Pause::Builds);

        assert_eq!(doing, Doing::Idle);
        assert_eq!(world.0.harnesses.launches().len(), 1);
        assert!(world.thread().awaited.is_none());
    }

    fn seat() -> Seat {
        Seat {
            craft: None,
            plume: owl(),
            tags: Vec::new(),
            repo: source(),
            repos: vec![source()],
            model: None,
        }
    }

    fn replying(board: &FakeBoardApi) -> AgentSession<FakeBoardApi, FakeWorkspaces> {
        AgentSession::replying(
            board.clone(),
            FakeWorkspaces::new(),
            seat(),
            "/checks/owl/plumage".into(),
            thread_id(),
        )
    }

    #[test]
    fn a_designer_session_writes_one_reply_and_nothing_else() {
        let board = FakeBoardApi::leasing(&FakeClock::default(), HOUR);
        board.thread_waits(waiting(UnixMillis::new(0)));
        let mut session = replying(&board);
        assert!(matches!(
            block_on(session.reply(reply())),
            Err(WriteReplyError::Lost)
        ));

        board.thread_waits(waiting(UnixMillis::new(0)));
        let mut session = replying(&board);
        board.fail_next_reply(DesignApiError::Unreachable(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(session.designer_whoami(&thread_id())),
            Err(WhoamiError::Replying(_))
        ));
        let Ok(Whoami::Design(job)) = block_on(session.designer_whoami(&thread_id())) else {
            panic!("no thread");
        };
        assert_eq!(job.thread.id, thread_id());
        let submit = AgentCall::Submit {
            summary: "Done.".parse().unwrap(),
            verdict: None,
            commit: None,
            evidence: None,
        };
        let AgentAnswer { failed: true, .. } = block_on(session.answer(submit)) else {
            panic!("a designer cannot submit");
        };
        board.fail_next_reply(DesignApiError::Unreachable(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(session.reply(reply())),
            Err(WriteReplyError::NotWritten(_))
        ));
        assert!(matches!(
            session.standing(),
            Standing::Designing {
                unheard: Some(_),
                ..
            }
        ));
        board.fail_next_reply(DesignApiError::DraftedTwice(
            ItemName::parse("rotate").unwrap(),
        ));
        assert!(matches!(
            block_on(session.reply(reply())),
            Err(WriteReplyError::Refused(_))
        ));
        board.fail_next_reply(DesignApiError::TooLong { max: 1_200 });
        let AgentAnswer { failed: true, text } =
            block_on(session.answer(AgentCall::Reply(reply())))
        else {
            panic!("a reply that is too long is refused");
        };
        assert!(
            text.contains("over 1200 characters") && text.contains("offering more detail"),
            "{text}"
        );
        board.fail_next_reply(DesignApiError::TooLong { max: 1_200 });
        assert!(matches!(
            block_on(session.reply(reply())),
            Err(WriteReplyError::TooLong { max: 1_200 })
        ));
        block_on(session.reply(reply())).unwrap();
        assert!(matches!(session.standing(), Standing::Replied { .. }));
        assert!(matches!(
            block_on(session.reply(reply())),
            Err(WriteReplyError::SessionOver)
        ));
    }

    #[test]
    fn a_designer_files_its_thread_before_it_replies() {
        let board = FakeBoardApi::leasing(&FakeClock::default(), HOUR);
        board.thread_waits(Thread {
            untitled: true,
            ..waiting(UnixMillis::new(0))
        });
        let mut session = replying(&board);
        let Ok(Whoami::Design(job)) = block_on(session.designer_whoami(&thread_id())) else {
            panic!("no thread");
        };
        assert_eq!(job.repos, [source()]);
        let AgentAnswer { text, failed } = block_on(session.answer(AgentCall::Whoami));
        assert!(!failed);
        assert!(text.contains("file_thread") && text.contains("untitled"));
        for asked_for in [
            "the way a colleague answers in a chat",
            "Ask at most one question",
            "never the plume",
            "never a placeholder",
            "over 1,200 characters",
            "up to 4,000 characters",
        ] {
            assert!(text.contains(asked_for), "{asked_for} missing from {text}");
        }
        let filing = ThreadFiling {
            title: Some(Title::parse("Token lives").unwrap()),
            tags: Some([Tag::parse("auth").unwrap()].into()),
            repo: Some(Some(repo())),
            reads: None,
            issues: None,
        };
        let AgentAnswer { text, failed } =
            block_on(session.answer(AgentCall::FileThread(filing.clone())));
        assert!(!failed, "{text}");
        assert!(text.contains("\"Token lives\"") && text.contains("call `reply`"));
        let filed = block_on(session.file_thread(&filing)).unwrap();
        assert!(!filed.untitled);
        assert_eq!(filed.repo, Some(repo()));
        board.fail_next_reply(DesignApiError::InvalidFields(vec!["repo".to_owned()]));
        assert!(matches!(
            block_on(session.file_thread(&filing)),
            Err(WriteReplyError::Refused(_))
        ));
        board.fail_next_reply(DesignApiError::Unreachable(Fault::new(InjectedFault)));
        let AgentAnswer { failed: true, .. } =
            block_on(session.answer(AgentCall::FileThread(filing.clone())))
        else {
            panic!("an unreachable server files nothing");
        };
        block_on(session.reply(reply())).unwrap();
        assert!(matches!(
            block_on(session.file_thread(&filing)),
            Err(WriteReplyError::SessionOver)
        ));

        board.thread_waits(Thread {
            closed: Some(Closing {
                by: owl(),
                at: UnixMillis::new(1),
            }),
            ..waiting(UnixMillis::new(0))
        });
        let mut closed = replying(&board);
        assert!(matches!(
            block_on(closed.file_thread(&filing)),
            Err(WriteReplyError::Lost)
        ));
    }

    #[test]
    fn only_a_designer_replies() {
        let board = FakeBoardApi::leasing(&FakeClock::default(), HOUR);
        let ports = FakeRoostPorts::default();
        ports
            .workspaces
            .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "readme", "hello")
            .unwrap();
        let mut session = block_on(AgentSession::open(board, ports.workspaces, seat()));
        let session = session.as_mut().unwrap();
        assert!(matches!(
            block_on(session.reply(reply())),
            Err(WriteReplyError::NotADesigner)
        ));
        let AgentAnswer { failed: true, .. } = block_on(session.answer(AgentCall::Reply(reply())))
        else {
            panic!("a builder cannot reply");
        };
        assert!(matches!(
            block_on(session.file_thread(&ThreadFiling::default())),
            Err(WriteReplyError::NotADesigner)
        ));
        let question = QuestionId::parse("work-q1").unwrap();
        assert!(matches!(
            block_on(session.record_answer(&question, &"Yes.".parse().unwrap())),
            Err(RecordAnswerError::NotADesigner)
        ));
        assert!(matches!(
            block_on(session.read_repo(&repo())),
            Err(ReadRepoError::NotADesigner)
        ));
        let AgentAnswer { failed: true, .. } =
            block_on(session.answer(AgentCall::ReadRepo(repo())))
        else {
            panic!("a builder reads no repos this way");
        };
    }

    #[test]
    fn a_designer_reads_any_repo_of_its_roost_and_proposes_adding_one_it_lacks() {
        let board = FakeBoardApi::leasing(&FakeClock::default(), HOUR);
        board.thread_waits(Thread {
            repo: None,
            ..waiting(UnixMillis::new(0))
        });
        let workspaces = FakeWorkspaces::new();
        workspaces
            .push_from_elsewhere(&notes().name, DEFAULT_BRANCH, "plan", "notes")
            .unwrap();
        let seat = Seat {
            repos: vec![source(), notes()],
            ..seat()
        };
        let folder = std::path::PathBuf::from("/checks/owl/plumage");
        let mut session = AgentSession::replying(
            board.clone(),
            workspaces.clone(),
            seat,
            folder.clone(),
            thread_id(),
        );
        let Ok(Whoami::Design(job)) = block_on(session.designer_whoami(&thread_id())) else {
            panic!("no thread");
        };
        assert_eq!(job.repos, [source(), notes()]);
        let AgentAnswer { text, .. } = block_on(session.answer(AgentCall::Whoami));
        assert!(
            text.contains("read_repo") && text.contains("notes (fake-notes)"),
            "{text}"
        );
        assert_eq!(block_on(session.read_repo(&repo())).unwrap(), folder);
        let read = block_on(session.read_repo(&notes().name)).unwrap();
        assert!(read.ends_with("notes"), "{read:?}");
        assert_eq!(
            workspaces
                .calls()
                .iter()
                .filter(|call| **call == "open_read")
                .count(),
            1
        );
        let billing = RepoName::parse("billing").unwrap();
        assert!(matches!(
            block_on(session.read_repo(&billing)),
            Err(ReadRepoError::NotHeld(missing)) if missing == billing
        ));
        let AgentAnswer { text, failed } =
            block_on(session.answer(AgentCall::ReadRepo(billing.clone())));
        assert!(
            failed && text.contains("propose adding it in `repos`"),
            "{text}"
        );
        workspaces.fail_next_checkout(plumage_client_app::CheckoutError::Busy);
        assert!(matches!(
            block_on(session.read_repo(&notes().name)),
            Err(ReadRepoError::NotReadable { .. })
        ));

        let mut unfiled = reply();
        unfiled.drafts[0].repo = None;
        assert!(matches!(
            block_on(session.reply(unfiled)),
            Err(WriteReplyError::Refused(DesignApiError::NoRepo(_)))
        ));
        let mut elsewhere = reply();
        elsewhere.drafts[0].repo = Some(notes().name);
        elsewhere.repos = vec![ProposedRepo {
            name: billing.clone(),
            remote: "git@example.com:acme/billing.git".parse().unwrap(),
        }];
        block_on(session.reply(elsewhere)).unwrap();
        let proposal = &board.design_thread(&thread_id()).unwrap().proposals[0];
        assert_eq!(proposal.repos[0].name, billing);
        assert_eq!(proposal.drafts[0].repo, Some(notes().name));
        assert!(matches!(
            block_on(session.read_repo(&notes().name)),
            Err(ReadRepoError::SessionOver)
        ));
    }

    #[test]
    fn a_roost_designer_reads_two_of_its_repos_in_one_thread_and_throws_them_away() {
        let world = World::new();
        world
            .0
            .workspaces
            .push_from_elsewhere(&notes().name, DEFAULT_BRANCH, "plan", "notes")
            .unwrap();
        let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
        roost.add_repo(&notes()).unwrap();
        world.0.harnesses.every_agent(agent([
            WHOAMI,
            FakeStep::Call(AgentCall::ReadRepo(repo())),
            FakeStep::Call(AgentCall::ReadRepo(notes().name)),
            FakeStep::Call(AgentCall::Reply(reply())),
        ]));

        world.run_for(HOUR, Pause::None);

        assert!(world.thread().awaited.is_none());
        assert_eq!(world.thread().proposals.len(), 1);
        assert_eq!(world.calls("open_reading"), 1);
        assert_eq!(world.calls("open_read"), 1);
        assert_eq!(world.calls("close_reads"), 1);
    }

    fn asked_in_thread(board: &FakeBoardApi) -> QuestionId {
        let work = ItemName::parse("work").unwrap();
        board.thread_waits(Thread {
            opened_for: Some(work.clone()),
            ..waiting(UnixMillis::new(0))
        });
        let draft = Draft {
            name: work.clone(),
            title: Title::parse("Fix the login").unwrap(),
            verifies: None,
            level: plumage_kernel::ItemLevel::Standard,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some("People log in.".parse().unwrap()),
                repo: Some(repo()),
                ..Brief::default()
            },
            links: Links::default(),
        };
        block_on(board.add(&draft)).unwrap();
        let finch = PlumeName::parse("finch").unwrap();
        block_on(board.claim(&work, &finch)).unwrap();
        let choice = |text: &str| Choice {
            text: text.parse().unwrap(),
            leads_to: "one way to log in".parse().unwrap(),
        };
        let asking = Asking {
            statement: Statement {
                question: "Keep the old login page?".parse().unwrap(),
                why_it_matters: "People use it daily.".parse().unwrap(),
                facts: "src/login.rs serves both pages.".parse().unwrap(),
                choices: Choices::new(vec![choice("Keep it"), choice("Drop it")]).unwrap(),
            },
            explains: None,
            so_far: None,
            branch: None,
            commit: None,
        };
        block_on(board.ask(&work, &finch, &asking)).unwrap().id
    }

    #[test]
    fn a_designer_sees_the_open_questions_and_records_a_settled_answer() {
        let board = FakeBoardApi::leasing(&FakeClock::default(), HOUR);
        let question = asked_in_thread(&board);
        let mut session = replying(&board);
        let Ok(Whoami::Design(job)) = block_on(session.designer_whoami(&thread_id())) else {
            panic!("no thread");
        };
        assert_eq!(job.questions.len(), 1);
        assert_eq!(job.questions[0].question.id, question);
        let AgentAnswer { text, failed } = block_on(session.answer(AgentCall::Whoami));
        assert!(!failed);
        for said in [
            "Open question work-q1 about the feature \"Fix the login\"",
            "Keep the old login page?",
            "src/login.rs serves both pages.",
            "Choice: Drop it",
            "answer_question",
            "Recorded as the answer to",
            "ask them in your reply instead of guessing",
        ] {
            assert!(text.contains(said), "{said} is not in {text}");
        }

        let answer: AnswerText = "Keep it: ana said people still use it.".parse().unwrap();
        let unknown = QuestionId::parse("work-q9").unwrap();
        assert!(matches!(
            block_on(session.record_answer(&unknown, &answer)),
            Err(RecordAnswerError::NotAsked(id)) if id == unknown
        ));
        board.fail_next_reply(DesignApiError::Unreachable(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(session.record_answer(&question, &answer)),
            Err(RecordAnswerError::Unread(_))
        ));
        board.fail_next(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        assert!(matches!(
            block_on(session.record_answer(&question, &answer)),
            Err(RecordAnswerError::NotRecorded(_))
        ));
        board.fail_next(BoardApiError::QuestionWithdrawn {
            by: PlumeName::parse("finch").unwrap(),
        });
        assert!(matches!(
            block_on(session.record_answer(&question, &answer)),
            Err(RecordAnswerError::Refused(
                BoardApiError::QuestionWithdrawn { .. }
            ))
        ));
        board.fail_next(BoardApiError::QuestionWithdrawn {
            by: PlumeName::parse("finch").unwrap(),
        });
        let AgentAnswer { text, failed } = block_on(session.answer(AgentCall::AnswerQuestion {
            question: question.clone(),
            answer: answer.clone(),
        }));
        assert!(failed && text.contains("Nothing was recorded"), "{text}");

        let AgentAnswer { text, failed } = block_on(session.answer(AgentCall::AnswerQuestion {
            question: question.clone(),
            answer: answer.clone(),
        }));
        assert!(!failed, "{text}");
        assert!(text.contains("Recorded as the answer to the question about \"Fix the login\""));
        let work = block_on(board.detail(&ItemName::parse("work").unwrap())).unwrap();
        assert_eq!(work.card.state, CardState::Open);
        let answered = work.questions.last().unwrap();
        assert!(matches!(
            answered.stage(),
            Stage::Settled(Settled::Answered { by }) if by == owl()
        ));
        let AgentAnswer { text, failed } = block_on(session.answer(AgentCall::AnswerQuestion {
            question: question.clone(),
            answer: answer.clone(),
        }));
        assert!(failed && text.contains("not an open question"), "{text}");

        block_on(session.reply(reply())).unwrap();
        assert!(matches!(
            block_on(session.record_answer(&question, &answer)),
            Err(RecordAnswerError::SessionOver)
        ));
    }

    fn recorded_decision(
        thread: &ThreadId,
        by: &PlumeName,
        at: UnixMillis,
        decided: &str,
        why: &str,
    ) -> Decision {
        Decision {
            id: DecisionId::of(thread, 1),
            first: Recorded {
                by: by.clone(),
                at,
                ruling: Ruling {
                    decided: decided.parse().unwrap(),
                    why: why.parse().unwrap(),
                    considered: Vec::new(),
                },
            },
            edits: Vec::new(),
            answers: None,
        }
    }

    fn seed_designer_context(board: &FakeBoardApi, at: UnixMillis) {
        let ana = PlumeName::parse("ana").unwrap();
        let big_id = ThreadId::parse("big-picture").unwrap();
        let big_decision = recorded_decision(
            &big_id,
            &ana,
            at,
            "Keep domain pure.",
            "Fast deterministic tests.",
        );
        board.thread_waits(Thread {
            id: big_id,
            title: Title::parse("Big picture").unwrap(),
            kind: ThreadKind::BigPicture,
            decisions: vec![big_decision],
            awaited: None,
            ..waiting(at)
        });
        let other_id = ThreadId::parse("billing").unwrap();
        let other_decision =
            recorded_decision(&other_id, &ana, at, "Bill monthly.", "Simple invoicing.");
        let sent_draft = DraftItem {
            name: ItemName::parse("invoice-job").unwrap(),
            title: Title::parse("Send monthly invoices").unwrap(),
            decision: other_decision.id.clone(),
            tags: BTreeSet::new(),
            outcome: "Invoices go out monthly.".parse().unwrap(),
            why: None,
            repo: Some(repo()),
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            reads: BTreeSet::new(),
            needs: BTreeSet::new(),
            issues: BTreeSet::new(),
            priority: false,
        };
        block_on(board.add(&Draft {
            name: sent_draft.name.clone(),
            title: sent_draft.title.clone(),
            verifies: None,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some(sent_draft.outcome.clone()),
                repo: Some(repo()),
                ..Brief::default()
            },
            links: Links::default(),
            level: plumage_kernel::ItemLevel::Standard,
        }))
        .unwrap();
        board.thread_waits(Thread {
            id: other_id,
            title: Title::parse("Billing").unwrap(),
            decisions: vec![other_decision],
            sent: vec![SentItem {
                draft: sent_draft,
                by: ana,
                at,
            }],
            awaited: None,
            ..waiting(at)
        });
        board.thread_waits(waiting(at));
        for (raw, kind, text, stale) in [
            (
                "arch-decision",
                EntryKind::Decision,
                "Use gRPC between server and roost.",
                false,
            ),
            (
                "billing-feature",
                EntryKind::Feature,
                "Monthly billing pipeline.",
                true,
            ),
        ] {
            board.put_brain_entry(BrainEntry {
                name: EntryName::parse(raw).unwrap(),
                kind,
                text: text.parse().unwrap(),
                repos: vec![repo()],
                paths: Vec::new(),
                tags: Vec::new(),
                links: Vec::new(),
                confirmed_by: Some(CommitId::parse(&"a".repeat(40)).unwrap()),
                stale,
                over_limit: false,
                retired: false,
            });
        }
    }

    #[test]
    fn a_designer_gets_every_decision_and_feature_and_updates_the_brain() {
        let board = FakeBoardApi::leasing(&FakeClock::default(), HOUR);
        seed_designer_context(&board, UnixMillis::new(100));

        let mut session = replying(&board);
        let AgentAnswer { text, failed } = block_on(session.answer(AgentCall::Whoami));
        assert!(!failed, "{text}");
        let big_pos = text.find("Keep domain pure.").unwrap();
        let billing_pos = text.find("Bill monthly.").unwrap();
        assert!(
            big_pos < billing_pos,
            "big picture decisions must come first"
        );
        for part in [
            "Decisions across threads (big picture first):",
            "(big picture)",
            "Features:",
            "Item invoice-job (\"Send monthly invoices\"): open",
            "From the brain:",
            "- arch-decision (decision)",
            "- billing-feature (feature) [STALE]",
        ] {
            assert!(text.contains(part), "{part:?} missing from {text}");
        }

        assert!(matches!(
            block_on(session.confirm_entry(&EntryName::parse("billing-feature").unwrap(), None)),
            Err(BrainCallError::MissingCommit)
        ));
        let sha = CommitId::parse(&"c".repeat(40)).unwrap();
        let AgentAnswer { text, failed } = block_on(session.answer(AgentCall::Learn(BrainLearn {
            name: EntryName::parse("infra-repo").unwrap(),
            kind: EntryKind::Repo,
            text: "Infra deploys plumage-server.".parse().unwrap(),
            repos: vec![RepoName::parse("infra").unwrap()],
            paths: vec![Line::parse("deploy").unwrap()],
            tags: Vec::new(),
            links: Vec::new(),
            confirmed_by: Some(sha),
        })));
        assert!(
            !failed && text.contains("Recorded brain entry `infra-repo`"),
            "{text}"
        );
    }

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work_named(raw: &str) -> Work {
        Work {
            id: WorkId::parse(raw).unwrap(),
            project: project(),
            label: Title::parse(&format!("The {raw}")).unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }
    }

    fn chat_ports() -> FakeRoostPorts {
        let mut ports = FakeRoostPorts::default();
        ports
            .workspaces
            .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "readme", "hello")
            .unwrap();
        let (roost, _) = block_on(Roost::open(ports.clone())).unwrap();
        roost.add(&setup(Role::Designer), Some(&source())).unwrap();
        let created = Project {
            id: project(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
        };
        ports.projects = ports
            .projects
            .clone()
            .with_project(created)
            .with_work(work_named("store"))
            .with_work(work_named("tui"));
        ports
    }

    fn run_roost(ports: &FakeRoostPorts) {
        let clock = ports.clock.clone();
        clock.run(async {
            let (roost, keepers) = Roost::open(ports.clone()).await.unwrap();
            let person = async {
                clock.sleep(HOUR).await;
                roost.stop();
            };
            both(keep(keepers), person).await;
        });
    }

    fn chat_reply(text: &str) -> Reply {
        Reply {
            text: text.parse().unwrap(),
            ruling: None,
            drafts: Vec::new(),
            threads: Vec::new(),
            repos: Vec::new(),
            filing: None,
        }
    }

    fn sam() -> PlumeName {
        PlumeName::parse("sam").unwrap()
    }

    fn said(ports: &FakeRoostPorts, raw: &str) {
        block_on(ports.projects.say_in_project(
            &project(),
            Some(&WorkId::parse(raw).unwrap()),
            &sam(),
            &Prose::parse("What now?").unwrap(),
        ))
        .unwrap();
    }

    #[test]
    fn a_designer_answers_waiting_chat_work_in_a_fresh_session_and_lets_the_work_rest() {
        let ports = chat_ports();
        said(&ports, "store");
        ports.harnesses.every_agent(agent([
            WHOAMI,
            FakeStep::Call(AgentCall::Reply(chat_reply("Start with the store."))),
        ]));

        run_roost(&ports);

        assert_eq!(ports.harnesses.launches().len(), 1);
        let work = ports
            .projects
            .work(&project(), &WorkId::parse("store").unwrap());
        assert_eq!(work.unwrap().awaited, None);
        let view = block_on(
            ports
                .projects
                .read_work_brief(&project(), &WorkId::parse("store").unwrap()),
        )
        .unwrap();
        let last = view.messages.last().unwrap();
        assert_eq!(
            (last.by.clone(), last.text.as_str()),
            (owl(), "Start with the store.")
        );
    }

    #[test]
    fn a_chat_designer_is_briefed_on_one_work_and_a_line_for_each_other_and_proposes_no_threads() {
        let ports = chat_ports();
        said(&ports, "store");
        let brief = block_on(ports.projects.take_chat_reply(&owl()))
            .unwrap()
            .unwrap();
        let mut session = AgentSession::chatting(
            ports.board.clone(),
            FakeWorkspaces::new(),
            seat(),
            "/checks/owl/plumage".into(),
            brief,
        );
        let AgentAnswer {
            failed: false,
            text,
        } = block_on(session.answer(AgentCall::Whoami))
        else {
            panic!("whoami answers");
        };
        assert!(
            text.contains("store") && text.contains("What now?"),
            "{text}"
        );
        assert!(
            text.contains("tui: The tui") && !text.contains("store: The store"),
            "{text}"
        );
        assert!(text.contains("done, redundant or superseded"), "{text}");
        assert!(matches!(session.standing(), Standing::Chatting { .. }));

        let splitting = Reply {
            repos: vec![ProposedRepo {
                name: RepoName::parse("elsewhere").unwrap(),
                remote: "git@example.com:elsewhere.git".parse().unwrap(),
            }],
            ..reply()
        };
        let AgentAnswer { failed: true, .. } =
            block_on(session.answer(AgentCall::Reply(splitting.clone())))
        else {
            panic!("a repo has no place in the chat");
        };
        assert!(matches!(
            session.answer_in_chat(&splitting),
            Err(WriteReplyError::NoSplitInChat)
        ));
        let AgentAnswer { failed: true, .. } = block_on(session.answer(AgentCall::Release {
            why: "tired".parse().unwrap(),
        })) else {
            panic!("a chat designer holds no item");
        };
        for nothing in ["placeholder", "Placeholder.", " TODO "] {
            assert!(matches!(
                session.answer_in_chat(&chat_reply(nothing)),
                Err(WriteReplyError::Placeholder)
            ));
        }
        assert!(matches!(
            session.answer_in_chat(&chat_reply(&"w".repeat(1_201))),
            Err(WriteReplyError::TooLong { max: 1_200 })
        ));
        assert!(matches!(session.standing(), Standing::Chatting { .. }));
        session.answer_in_chat(&reply()).unwrap();
        let Standing::Answered { proposing, .. } = session.standing() else {
            panic!("the session answered");
        };
        assert_eq!(proposing.ruling, reply().ruling);
        assert_eq!(proposing.drafts, reply().drafts);
        assert!(matches!(
            session.answer_in_chat(&chat_reply("Again.")),
            Err(WriteReplyError::SessionOver)
        ));
    }

    #[test]
    fn only_a_chat_designer_answers_in_the_chat() {
        let board = FakeBoardApi::leasing(&FakeClock::default(), HOUR);
        let mut session = replying(&board);
        assert!(matches!(
            session.answer_in_chat(&chat_reply("Hello.")),
            Err(WriteReplyError::NotADesigner)
        ));
    }

    fn filed_reply(text: &str, filing: ChatFiling) -> Reply {
        Reply {
            filing: Some(filing),
            ..chat_reply(text)
        }
    }

    #[test]
    fn a_designer_files_a_message_that_named_no_work_under_new_work_and_answers_there() {
        let ports = chat_ports();
        block_on(ports.projects.say_in_project(
            &project(),
            None,
            &sam(),
            &Prose::parse("Plumes could wear hats.").unwrap(),
        ))
        .unwrap();
        ports.harnesses.every_agent(agent([
            WHOAMI,
            FakeStep::Call(AgentCall::Reply(filed_reply(
                "Hats it is.",
                ChatFiling::New(Title::parse("Plume hats").unwrap()),
            ))),
        ]));

        run_roost(&ports);

        let hats = WorkId::parse("plume-hats").unwrap();
        assert_eq!(
            ports.projects.work(&project(), &hats).unwrap().awaited,
            None
        );
        let view = block_on(ports.projects.read_work_brief(&project(), &hats)).unwrap();
        let said: Vec<&str> = view
            .messages
            .iter()
            .map(|message| message.text.as_str())
            .collect();
        assert_eq!(said, ["Plumes could wear hats.", "Hats it is."]);
    }

    #[test]
    fn an_unfiled_message_is_answered_only_once_filed_and_filed_work_is_not_filed_again() {
        let ports = chat_ports();
        block_on(ports.projects.say_in_project(
            &project(),
            None,
            &sam(),
            &Prose::parse("And the tui?").unwrap(),
        ))
        .unwrap();
        let brief = block_on(ports.projects.take_chat_reply(&owl()))
            .unwrap()
            .unwrap();
        assert!(brief.work.id.is_unfiled());
        let mut session = AgentSession::chatting(
            ports.board.clone(),
            FakeWorkspaces::new(),
            seat(),
            "/checks/owl/plumage".into(),
            brief,
        );
        let AgentAnswer { text, .. } = block_on(session.answer(AgentCall::Whoami));
        assert!(
            text.contains("without naming") && text.contains("file_under"),
            "{text}"
        );
        assert!(matches!(
            session.answer_in_chat(&chat_reply("Sure.")),
            Err(WriteReplyError::Unfiled)
        ));
        let tui = ChatFiling::Into(WorkId::parse("tui").unwrap());
        session
            .answer_in_chat(&filed_reply("Sure.", tui.clone()))
            .unwrap();
        assert!(matches!(
            session.standing(),
            Standing::Answered { filing: Some(filing), .. } if filing == tui
        ));

        said(&ports, "store");
        let brief = block_on(
            ports
                .projects
                .read_work_brief(&project(), &WorkId::parse("store").unwrap()),
        )
        .unwrap();
        let mut filed = AgentSession::chatting(
            ports.board.clone(),
            FakeWorkspaces::new(),
            seat(),
            "/checks/owl/plumage".into(),
            brief,
        );
        assert!(matches!(
            filed.answer_in_chat(&filed_reply("Sure.", tui)),
            Err(WriteReplyError::Filed)
        ));
    }
}
