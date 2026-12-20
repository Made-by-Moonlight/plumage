#[cfg(test)]
mod threads {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AcceptProposal, AcceptProposalError, AcceptedProposal, Accepting, AddItem, AnswerQuestion,
        AskQuestion, AssignItem, CloseThread, CloseThreadError, DecideQuestion,
        DecideQuestionError, Decided, DiscardDraft, DiscardDraftError, DiscardProposal,
        DiscardProposalError, DraftWork, DraftWorkError, EditDecision, EditDecisionError,
        FileThread, FileThreadError, GetItem, KeepReply, KeepReplyError, ListThreads,
        ListThreadsError, NewItem, NewThread, OpenBigPicture, OpenBigPictureError, RecordDecision,
        RecordDecisionError, ReplyInThread, ReplyInThreadError, RequestContext, SayInThread,
        SayInThreadError, SendDrafts, SendDraftsError, SentDrafts, StartThread, StartThreadError,
        SwitchDesignAgent, SwitchDesignAgentError, TakeReply, TakeReplyError, WithdrawQuestion,
    };
    use plumage_backend_app::{
        Change, Clock as _, ItemStore as _, OpenQuestionThreads, OpenQuestionThreadsError,
    };
    use plumage_backend_domain::{
        Asking, Assignee, Brief, DefaultChecks, ItemState, Lease, Links, Proposed, Statement, Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore, thread_store_contract};
    use plumage_kernel::{
        AnswerText, CheckCommand, Choices, Decision, DecisionId, DraftItem, ItemName, Line,
        Outcome, PlumeName, ProposalId, ProposedThread, Prose, Question, QuestionId, RepoName,
        Ruling, Tag, Thread, ThreadFiling, ThreadId, ThreadKind, Title, UnixMillis,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn ruling(decided: &str) -> Ruling {
        Ruling {
            decided: Line::parse(decided).unwrap(),
            why: Prose::parse("A leaked token works for a day at most.").unwrap(),
            considered: vec![Line::parse("Hourly").unwrap()],
        }
    }

    struct World {
        store: InMemoryItemStore,
        clock: FixedClock,
        defaults: DefaultChecks,
    }

    impl World {
        fn new() -> Self {
            let mut defaults = DefaultChecks::default();
            defaults.add(
                RepoName::parse("plumage").unwrap(),
                CheckCommand::parse("just check").unwrap(),
            );
            Self {
                store: InMemoryItemStore::new(),
                clock: FixedClock::at(UnixMillis::new(1_000)),
                defaults,
            }
        }

        fn start(&self, title: &str) -> Result<Thread, StartThreadError> {
            let start = StartThread {
                store: &self.store,
                clock: &self.clock,
            };
            let started = block_on(start.run(NewThread {
                title: Some(Title::parse(title).unwrap()),
                tags: [Tag::parse("auth").unwrap()].into(),
                repo: None,
                reads: BTreeSet::new(),
                by: plume("ethan"),
                first: Some(Prose::parse("Plumes keep one token for life.").unwrap()),
                follows: BTreeSet::new(),
            }))?;
            if title.starts_with("Designed") {
                return Ok(started);
            }
            let off = SwitchDesignAgent { store: &self.store };
            Ok(block_on(off.run(&started.id, false)).unwrap())
        }

        fn say(&self, id: &ThreadId, text: &str) -> Result<Thread, SayInThreadError> {
            let say = SayInThread {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(say.run(id, &plume("ethan"), &Prose::parse(text).unwrap()))
        }

        fn close(&self, id: &ThreadId, close: bool) -> Result<Thread, CloseThreadError> {
            let closing = CloseThread {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(closing.run(id, &plume("ethan"), close))
        }

        fn decide(&self, id: &ThreadId, decided: &str) -> Result<Decision, RecordDecisionError> {
            let record = RecordDecision {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(record.run(id, &plume("ethan"), &ruling(decided)))
        }

        fn edit(&self, id: &DecisionId, decided: &str) -> Result<Decision, EditDecisionError> {
            let edit = EditDecision {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(edit.run(id, &plume("barn"), &ruling(decided)))
        }

        fn draft(&self, id: &ThreadId, draft: &DraftItem) -> Result<Thread, DraftWorkError> {
            block_on(DraftWork { store: &self.store }.run(id, draft))
        }

        fn discard(&self, id: &ThreadId, raw: &str) -> Result<Thread, DiscardDraftError> {
            block_on(DiscardDraft { store: &self.store }.run(id, &name(raw)))
        }

        fn send(&self, id: &ThreadId) -> Result<SentDrafts, SendDraftsError> {
            let send = SendDrafts {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.defaults,
            };
            block_on(send.run(id, &plume("ethan")))
        }

        fn add(&self, raw: &str) {
            let add = AddItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.defaults,
            };
            block_on(add.run(NewItem {
                name: name(raw),
                title: Title::parse("Log in").unwrap(),
                task: Task::Work,
                tags: BTreeSet::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("It works.").unwrap()),
                    repo: Some(RepoName::parse("plumage").unwrap()),
                    ..Brief::default()
                },
                links: Links::default(),
            }))
            .unwrap();
        }

        fn assign(&self, who: &str) -> Option<ItemName> {
            let assign = AssignItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            let assignee = Assignee {
                craft: None,
                plume: plume(who),
                repos: [RepoName::parse("plumage").unwrap()].into(),
                tags: BTreeSet::new(),
                explains_questions: true,
            };
            block_on(assign.run(&assignee))
                .unwrap()
                .map(|item| item.name)
        }

        fn ask(&self, raw: &str, who: &str) -> Question {
            let ask = AskQuestion {
                store: &self.store,
                clock: &self.clock,
            };
            let asking = Asking {
                statement: Statement {
                    question: "Keep a rotated token on rejoin?".parse().unwrap(),
                    why_it_matters: Prose::parse("Rejoining plumes lose work.").unwrap(),
                    facts: Prose::parse("src/rejoin.rs drops it.").unwrap(),
                    choices: Choices::default(),
                },
                so_far: None,
                branch: None,
                commit: None,
            };
            block_on(ask.run(&name(raw), &plume(who), &asking, None)).unwrap()
        }

        fn decide_question(
            &self,
            id: &QuestionId,
            by: &str,
            answer: &str,
        ) -> Result<Decided, DecideQuestionError> {
            let decide = DecideQuestion {
                store: &self.store,
                clock: &self.clock,
            };
            let answer = AnswerText::parse(answer).unwrap();
            block_on(decide.run(id, &plume(by), &answer, &ruling("Keep it")))
        }

        fn threads(&self) -> Result<plumage_backend_app::Threads, ListThreadsError> {
            let list = ListThreads {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(list.run())
        }

        fn later(&self) {
            self.clock.advance(Duration::from_secs(1));
        }

        fn take(&self, who: &str) -> Result<Option<Thread>, TakeReplyError> {
            let take = TakeReply {
                store: &self.store,
                clock: &self.clock,
                lease: &LEASE,
            };
            block_on(take.run(
                &plume(who),
                &[RepoName::parse("plumage").unwrap()].into(),
                &BTreeSet::new(),
                None,
            ))
        }

        fn keep(&self, id: &ThreadId, who: &str, let_go: bool) -> Result<Thread, KeepReplyError> {
            let keep = KeepReply {
                store: &self.store,
                clock: &self.clock,
                lease: &LEASE,
            };
            block_on(keep.run(id, &plume(who), let_go))
        }

        fn reply(
            &self,
            id: &ThreadId,
            who: &str,
            proposed: Option<&Proposed>,
        ) -> Result<Thread, ReplyInThreadError> {
            let reply = ReplyInThread {
                store: &self.store,
                clock: &self.clock,
            };
            let text = Prose::parse("Rotate daily. Here is the work.").unwrap();
            block_on(reply.run(id, &plume(who), &text, proposed))
        }

        fn reply_saying(
            &self,
            id: &ThreadId,
            who: &str,
            text: &str,
        ) -> Result<Thread, ReplyInThreadError> {
            let reply = ReplyInThread {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(reply.run(id, &plume(who), &Prose::parse(text).unwrap(), None))
        }

        fn switch(&self, id: &ThreadId, on: bool) -> Result<Thread, SwitchDesignAgentError> {
            block_on(SwitchDesignAgent { store: &self.store }.run(id, on))
        }

        fn accept(
            &self,
            id: &ProposalId,
            who: &str,
            edited: Option<&Ruling>,
        ) -> Result<Thread, AcceptProposalError> {
            self.accepting(id, who, edited, false)
                .map(|accepted| accepted.thread)
        }

        fn accepting(
            &self,
            id: &ProposalId,
            who: &str,
            edited: Option<&Ruling>,
            replaces: bool,
        ) -> Result<AcceptedProposal, AcceptProposalError> {
            let accept = AcceptProposal {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.defaults,
            };
            let by = plume(who);
            let accepting = Accepting {
                by: &by,
                edited,
                replaces,
                labels: &[],
            };
            block_on(accept.run(id, &accepting))
        }

        fn on_board(&self, raw: &str) -> bool {
            block_on(self.store.get(&name(raw))).unwrap().is_some()
        }

        fn put_aside(&self, id: &ProposalId, who: &str) -> Result<Thread, DiscardProposalError> {
            let discard = DiscardProposal {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(discard.run(id, &plume(who)))
        }
    }

    fn drafted(raw: &str, decision: &DecisionId, needs: &[&str]) -> DraftItem {
        DraftItem {
            name: name(raw),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            decision: decision.clone(),
            tags: BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: Some(RepoName::parse("plumage").unwrap()),
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            reads: BTreeSet::new(),
            needs: needs.iter().map(|raw| name(raw)).collect(),
        }
    }

    #[test]
    fn the_fake_store_keeps_the_thread_contract() {
        assert_eq!(
            block_on(thread_store_contract::run(&InMemoryItemStore::new())),
            Ok(())
        );
    }

    #[test]
    fn a_thread_is_named_after_its_title_and_started_once() {
        let world = World::new();
        let first = world.start("Plume identity at scale").unwrap();
        assert_eq!(first.id.as_str(), "plume-identity-at-scale");
        assert_eq!(first.messages.len(), 1);
        assert_eq!(world.start("Plume identity at scale").unwrap(), first);
        world.say(&first.id, "More.").unwrap();
        let second = world.start("Plume identity at scale").unwrap();
        assert_eq!(second.id.as_str(), "plume-identity-at-scale-2");

        world.store.lose_next_updates(100);
        assert!(matches!(
            world.start("Contended"),
            Err(StartThreadError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.start("Down"),
            Err(StartThreadError::Unavailable(_))
        ));
    }

    #[test]
    fn people_write_and_decide_in_an_open_thread() {
        let world = World::new();
        let thread = world.start("Tokens").unwrap();
        let missing = ThreadId::parse("missing").unwrap();
        assert!(matches!(
            world.say(&missing, "Hi"),
            Err(SayInThreadError::NotFound)
        ));
        assert!(matches!(
            world.close(&missing, true),
            Err(CloseThreadError::NotFound)
        ));
        assert!(matches!(
            world.decide(&missing, "Daily"),
            Err(RecordDecisionError::NotFound)
        ));
        world.later();
        let said = world.say(&thread.id, "Daily, then?").unwrap();
        assert_eq!(said.messages.len(), 2);

        let decision = world.decide(&thread.id, "Daily").unwrap();
        assert_eq!(decision.id.to_string(), "tokens-d1");
        assert_eq!(world.decide(&thread.id, "Daily").unwrap(), decision);

        world.later();
        let edited = world
            .edit(&decision.id, "Daily, over the connection")
            .unwrap();
        assert_eq!(edited.ruling(), &ruling("Daily, over the connection"));
        assert_eq!(edited.first, decision.first);
        assert_eq!(
            world
                .edit(&decision.id, "Daily, over the connection")
                .unwrap(),
            edited
        );
        let unknown = DecisionId::of(&thread.id, 9);
        assert!(matches!(
            world.edit(&unknown, "x"),
            Err(EditDecisionError::NotFound)
        ));

        let closed = world.close(&thread.id, true).unwrap();
        assert_eq!(world.close(&thread.id, true).unwrap(), closed);
        assert!(matches!(
            world.say(&thread.id, "More"),
            Err(SayInThreadError::Closed { by }) if by == plume("ethan")
        ));
        assert!(matches!(
            world.decide(&thread.id, "Hourly"),
            Err(RecordDecisionError::Closed { by }) if by == plume("ethan")
        ));
        assert!(world.edit(&decision.id, "Daily at noon").is_ok());
        let open = world.close(&thread.id, false).unwrap();
        assert_eq!(open.closed, None);

        world.store.lose_next_updates(3);
        assert!(matches!(
            world.say(&thread.id, "x"),
            Err(SayInThreadError::Contended)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.close(&thread.id, true),
            Err(CloseThreadError::Contended)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.decide(&thread.id, "Weekly"),
            Err(RecordDecisionError::Contended)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.edit(&decision.id, "Weekly"),
            Err(EditDecisionError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.say(&thread.id, "x"),
            Err(SayInThreadError::Unavailable(_))
        ));
        assert!(matches!(
            world.close(&thread.id, true),
            Err(CloseThreadError::Unavailable(_))
        ));
        assert!(matches!(
            world.decide(&thread.id, "x"),
            Err(RecordDecisionError::Unavailable(_))
        ));
        assert!(matches!(
            world.edit(&decision.id, "x"),
            Err(EditDecisionError::Unavailable(_))
        ));
    }

    #[test]
    fn drafts_become_items_on_the_board_all_at_once_and_once() {
        let world = World::new();
        world.add("login");
        let thread = world.start("Tokens").unwrap();
        let id = &thread.id;
        let decision = world.decide(id, "Daily").unwrap().id;
        let missing = ThreadId::parse("missing").unwrap();
        let rotate = drafted("rotate", &decision, &["login"]);
        assert!(matches!(
            world.draft(&missing, &rotate),
            Err(DraftWorkError::NotFound)
        ));
        assert!(matches!(
            world.send(id),
            Err(SendDraftsError::NothingToSend)
        ));
        world.draft(id, &rotate).unwrap();
        assert_eq!(
            world.draft(id, &rotate).unwrap().drafts,
            std::slice::from_ref(&rotate)
        );
        let frame = drafted("frame", &decision, &["rotate"]);
        world.draft(id, &frame).unwrap();
        assert!(matches!(
            world.draft(id, &drafted("login", &decision, &[])),
            Err(DraftWorkError::NameTaken(taken)) if taken == name("login")
        ));
        assert!(matches!(
            world.draft(id, &drafted("x", &decision, &["nowhere"])),
            Err(DraftWorkError::UnknownNeed(need)) if need == name("nowhere")
        ));
        let elsewhere = DecisionId::of(id, 7);
        assert!(matches!(
            world.draft(id, &drafted("x", &elsewhere, &[])),
            Err(DraftWorkError::UnknownDecision(unknown)) if unknown == elsewhere
        ));
        assert!(matches!(
            world.discard(id, "nothing"),
            Err(DiscardDraftError::NoSuchDraft(draft)) if draft == name("nothing")
        ));
        assert!(matches!(
            world.discard(&missing, "frame"),
            Err(DiscardDraftError::NotFound)
        ));
        assert!(matches!(
            world.send(&missing),
            Err(SendDraftsError::NotFound)
        ));

        world.later();
        let sent = world.send(id).unwrap();
        assert_eq!(sent.items, [name("rotate"), name("frame")]);
        assert_eq!(sent.thread.drafts, []);
        let again = world.send(id).unwrap();
        assert_eq!(again.items, []);
        assert_eq!(world.store_items(), ["frame", "login", "rotate"]);

        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("frame"))).unwrap();
        let item = &view.detail.item;
        assert_eq!(item.links.decided_in, Some(decision.clone()));
        assert_eq!(item.links.needs, [name("rotate")].into());
        assert_eq!(
            item.brief.checks,
            [CheckCommand::parse("just check").unwrap()]
        );
        assert_eq!(item.tags, thread.tags);
        assert_eq!(
            view.decision.map(|decision| decision.id),
            Some(decision.clone())
        );
        let login = block_on(get.run(&name("login"))).unwrap();
        assert_eq!(login.decision, None);

        assert!(matches!(
            world.draft(id, &rotate),
            Err(DraftWorkError::AlreadySent(draft)) if draft == name("rotate")
        ));
        assert!(matches!(
            world.discard(id, "rotate"),
            Err(DiscardDraftError::AlreadySent(draft)) if draft == name("rotate")
        ));

        world.store.set_unavailable(true);
        assert!(matches!(
            world.draft(id, &frame),
            Err(DraftWorkError::Unavailable(_))
        ));
        assert!(matches!(
            world.discard(id, "frame"),
            Err(DiscardDraftError::Unavailable(_))
        ));
        assert!(matches!(
            world.send(id),
            Err(SendDraftsError::Unavailable(_))
        ));
    }

    #[test]
    fn drafts_wait_while_others_write_or_the_thread_is_closed() {
        let world = World::new();
        world.add("login");
        let thread = world.start("Tokens").unwrap();
        let id = &thread.id;
        let decision = world.decide(id, "Daily").unwrap().id;
        world
            .draft(id, &drafted("rotate", &decision, &["login"]))
            .unwrap();
        world
            .draft(id, &drafted("frame", &decision, &["rotate"]))
            .unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.draft(id, &drafted("more", &decision, &[])),
            Err(DraftWorkError::Contended)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.discard(id, "frame"),
            Err(DiscardDraftError::Contended)
        ));
        world.store.lose_next_updates(9);
        assert!(matches!(world.send(id), Err(SendDraftsError::Contended)));
        assert_eq!(world.store_items(), ["login"]);

        world.close(id, true).unwrap();
        let by_ethan = |by: &PlumeName| by == &plume("ethan");
        assert!(
            matches!(world.draft(id, &drafted("more", &decision, &[])), Err(DraftWorkError::Closed { by }) if by_ethan(&by))
        );
        assert!(
            matches!(world.discard(id, "frame"), Err(DiscardDraftError::Closed { by }) if by_ethan(&by))
        );
        assert!(matches!(world.send(id), Err(SendDraftsError::Closed { by }) if by_ethan(&by)));
        world.close(id, false).unwrap();
        assert_eq!(world.send(id).unwrap().items.len(), 2);
    }

    #[test]
    fn a_send_refuses_a_name_taken_since_it_was_drafted() {
        let world = World::new();
        world.add("login");
        let other = world.start("Other").unwrap();
        let other_decision = world.decide(&other.id, "Elsewhere").unwrap().id;
        world
            .draft(&other.id, &drafted("later", &other_decision, &["login"]))
            .unwrap();
        world
            .draft(&other.id, &drafted("ahead", &other_decision, &["later"]))
            .unwrap();
        world.add("later");
        assert!(matches!(
            world.send(&other.id),
            Err(SendDraftsError::NameTaken(taken)) if taken == name("later")
        ));
        world.discard(&other.id, "later").unwrap();
        assert_eq!(world.send(&other.id).unwrap().items, [name("ahead")]);
    }

    impl World {
        fn store_items(&self) -> Vec<String> {
            use plumage_backend_app::ItemStore;
            block_on(self.store.list())
                .unwrap()
                .into_iter()
                .map(|stored| stored.item.name.to_string())
                .collect()
        }
    }

    #[test]
    fn sending_refuses_a_need_that_is_gone() {
        let world = World::new();
        let thread = world.start("Tokens").unwrap();
        let decision = world.decide(&thread.id, "Daily").unwrap().id;
        world
            .draft(&thread.id, &drafted("rotate", &decision, &[]))
            .unwrap();
        world
            .draft(&thread.id, &drafted("frame", &decision, &["rotate"]))
            .unwrap();
        world.discard(&thread.id, "rotate").unwrap();
        assert!(matches!(
            world.send(&thread.id),
            Err(SendDraftsError::UnknownNeed(need)) if need == name("rotate")
        ));
    }

    #[test]
    fn a_thread_started_with_only_words_is_named_after_them_and_answered() {
        let world = World::new();
        let start = StartThread {
            store: &world.store,
            clock: &world.clock,
        };
        let new = NewThread {
            title: None,
            tags: BTreeSet::new(),
            repo: None,
            reads: BTreeSet::new(),
            by: plume("ethan"),
            first: Some(Prose::parse("How should plumes pick a model for each item?").unwrap()),
            follows: BTreeSet::new(),
        };
        let thread = block_on(start.run(new.clone())).unwrap();
        assert!(thread.untitled);
        assert_eq!(
            thread.title.as_str(),
            "How should plumes pick a model for each…"
        );
        assert_eq!(
            thread.id.as_str(),
            "how-should-plumes-pick-a-model-for-each"
        );
        assert!(thread.design_agent);
        assert!(thread.awaited.is_some());
        assert_eq!(block_on(start.run(new)).unwrap(), thread);

        let file = FileThread {
            store: &world.store,
        };
        let filing = ThreadFiling {
            title: Some(Title::parse("Model per item").unwrap()),
            tags: Some([Tag::parse("models").unwrap()].into()),
            repo: Some(Some(RepoName::parse("plumage").unwrap())),
            reads: None,
        };
        let filed = block_on(file.run(&thread.id, &filing)).unwrap();
        assert!(!filed.untitled);
        assert_eq!(filed.id, thread.id);
        assert_eq!(filed.title.as_str(), "Model per item");
        assert_eq!(filed.repo, Some(RepoName::parse("plumage").unwrap()));
        assert_eq!(filed.messages, thread.messages);
        assert_eq!(block_on(file.run(&thread.id, &filing)).unwrap(), filed);
        let unfiled = ThreadFiling {
            repo: Some(None),
            tags: Some(BTreeSet::new()),
            ..ThreadFiling::default()
        };
        let moved = block_on(file.run(&thread.id, &unfiled)).unwrap();
        assert_eq!(moved.repo, None);
        assert!(moved.tags.is_empty());
        assert_eq!(moved.title, filed.title);
    }

    #[test]
    fn drafts_read_only_the_repos_they_name_whatever_their_thread_hints() {
        let world = World::new();
        let thread = world.start("Tokens").unwrap();
        let reads: BTreeSet<RepoName> = [RepoName::parse("design").unwrap()].into();
        let file = FileThread {
            store: &world.store,
        };
        let reading = |reads: &BTreeSet<RepoName>| ThreadFiling {
            reads: Some(reads.clone()),
            ..ThreadFiling::default()
        };
        let set =
            |id: &ThreadId, reads: &BTreeSet<RepoName>| block_on(file.run(id, &reading(reads)));
        assert_eq!(set(&thread.id, &reads).unwrap().reads, reads);
        assert_eq!(set(&thread.id, &reads).unwrap().reads, reads);
        let decision = world.decide(&thread.id, "Daily").unwrap().id;
        world
            .draft(&thread.id, &drafted("rotate", &decision, &[]))
            .unwrap();
        let own = DraftItem {
            reads: [RepoName::parse("notes").unwrap()].into(),
            ..drafted("frame", &decision, &[])
        };
        world.draft(&thread.id, &own).unwrap();
        world.send(&thread.id).unwrap();
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let read = |raw: &str| {
            block_on(get.run(&name(raw)))
                .unwrap()
                .detail
                .item
                .brief
                .reads
        };
        assert_eq!(read("rotate"), BTreeSet::new());
        assert_eq!(read("frame"), own.reads);

        assert!(matches!(
            set(&ThreadId::parse("ghost").unwrap(), &reads),
            Err(FileThreadError::NotFound)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            set(&thread.id, &BTreeSet::new()),
            Err(FileThreadError::Contended)
        ));
        world.close(&thread.id, true).unwrap();
        assert!(matches!(
            set(&thread.id, &BTreeSet::new()),
            Err(FileThreadError::Closed { by }) if by == plume("ethan")
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            set(&thread.id, &BTreeSet::new()),
            Err(FileThreadError::Unavailable(_))
        ));
    }

    #[test]
    fn sending_refuses_a_draft_for_a_repo_without_checks_or_defaults() {
        let world = World::new();
        let thread = world.start("Tokens").unwrap();
        let decision = world.decide(&thread.id, "Daily").unwrap().id;
        let elsewhere = DraftItem {
            repo: Some(RepoName::parse("ninox").unwrap()),
            ..drafted("rotate", &decision, &[])
        };
        world.draft(&thread.id, &elsewhere).unwrap();
        assert!(matches!(
            world.send(&thread.id),
            Err(SendDraftsError::NoChecks { item, repo })
                if item == name("rotate") && repo.as_str() == "ninox"
        ));
        let checked = DraftItem {
            checks: vec![CheckCommand::parse("cargo test").unwrap()],
            ..elsewhere
        };
        world.draft(&thread.id, &checked).unwrap();
        world.send(&thread.id).unwrap();

        let unfiled = World::new();
        let thread = unfiled.start("Tokens").unwrap();
        assert_eq!(thread.repo, None);
        let decision = unfiled.decide(&thread.id, "Daily").unwrap().id;
        let nowhere = DraftItem {
            repo: None,
            ..drafted("rotate", &decision, &[])
        };
        unfiled.draft(&thread.id, &nowhere).unwrap();
        assert!(matches!(
            unfiled.send(&thread.id),
            Err(SendDraftsError::NoRepo(item)) if item == name("rotate")
        ));
    }

    #[test]
    fn a_draft_proposed_without_a_repo_is_refused_and_one_left_without_is_not_accepted() {
        let world = World::new();
        let thread = world.start("Designed tokens").unwrap();
        assert_eq!(thread.repo, None);
        let decision = DecisionId::of(&thread.id, 1);
        world.take("barn").unwrap().unwrap();
        let nowhere = DraftItem {
            repo: None,
            ..drafted("rotate", &decision, &[])
        };
        let proposed = proposing(vec![nowhere], Some("Daily"));
        let refused = world.reply(&thread.id, "barn", Some(&proposed));
        assert!(matches!(
            refused,
            Err(ReplyInThreadError::NoRepo(item)) if item == name("rotate")
        ));
        let in_two = proposing(
            vec![
                drafted("rotate", &decision, &[]),
                DraftItem {
                    repo: Some(RepoName::parse("ninox").unwrap()),
                    checks: vec![CheckCommand::parse("cargo test").unwrap()],
                    ..drafted("frame", &decision, &[])
                },
            ],
            Some("Daily"),
        );
        let replied = world.reply(&thread.id, "barn", Some(&in_two)).unwrap();
        let id = replied.proposals[0].id.clone();
        let accept = AcceptProposal {
            store: &world.store,
            clock: &world.clock,
            default_checks: &world.defaults,
        };
        let unfiled = [plumage_kernel::DraftLabels {
            name: name("rotate"),
            tags: BTreeSet::new(),
            repo: None,
            reads: BTreeSet::new(),
        }];
        let ethan = plume("ethan");
        let accepting = Accepting {
            by: &ethan,
            edited: None,
            replaces: false,
            labels: &unfiled,
        };
        assert!(matches!(
            block_on(accept.run(&id, &accepting)),
            Err(AcceptProposalError::NoRepo(item)) if item == name("rotate")
        ));
        let accepted = world.accepting(&id, "ethan", None, false).unwrap();
        assert_eq!(accepted.items, [name("rotate"), name("frame")]);
        let repo_of = |raw: &str| {
            block_on(world.store.get(&name(raw)))
                .unwrap()
                .unwrap()
                .item
                .brief
                .repo
                .unwrap()
        };
        assert_eq!(repo_of("rotate").as_str(), "plumage");
        assert_eq!(repo_of("frame").as_str(), "ninox");
    }

    fn sent_and_asked() -> (World, Thread, Question) {
        let world = World::new();
        let thread = world.start("Tokens").unwrap();
        let decision = world.decide(&thread.id, "Daily").unwrap().id;
        world
            .draft(&thread.id, &drafted("rotate", &decision, &[]))
            .unwrap();
        world.send(&thread.id).unwrap();
        assert_eq!(world.assign("tawny"), Some(name("rotate")));
        let question = world.ask("rotate", "tawny");
        (world, thread, question)
    }

    #[test]
    fn a_question_about_an_item_from_a_thread_shows_in_it_and_is_decided_there() {
        let (world, thread, question) = sent_and_asked();
        world.add("login");
        let listed = world.threads().unwrap();
        let view = &listed.threads[0];
        assert_eq!(view.thread.id, thread.id);
        assert_eq!(view.questions.len(), 1);
        assert_eq!(view.questions[0].question.id, question.id);

        let unknown = QuestionId::of(&name("rotate"), 9);
        assert!(matches!(
            world.decide_question(&unknown, "ethan", "Keep it."),
            Err(DecideQuestionError::NotFound)
        ));
        world.later();
        let decided = world
            .decide_question(&question.id, "ethan", "Keep it.")
            .unwrap();
        assert_eq!(decided.thread, thread.id);
        assert_eq!(decided.decision.answers.as_ref(), Some(&question.id));
        assert_eq!(decided.decision.id.number(), 2);
        assert_eq!(
            world
                .decide_question(&question.id, "ethan", "Keep it.")
                .unwrap(),
            decided
        );
        assert!(matches!(
            world.decide_question(&question.id, "barn", "Drop it."),
            Err(DecideQuestionError::AlreadyAnswered { by }) if by == plume("ethan")
        ));
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let item = block_on(get.run(&name("rotate"))).unwrap().detail.item;
        assert_eq!(item.state, ItemState::Open);
        let listed = world.threads().unwrap();
        assert_eq!(listed.threads[0].thread.decisions.len(), 2);
    }

    #[test]
    fn answering_a_question_elsewhere_records_no_decision() {
        let (world, thread, question) = sent_and_asked();
        let answer = AnswerQuestion {
            store: &world.store,
            clock: &world.clock,
        };
        block_on(answer.run(&question.id, &plume("ethan"), &"Keep it.".parse().unwrap())).unwrap();
        let listed = world.threads().unwrap();
        assert_eq!(listed.threads[0].thread.decisions.len(), 1);
        let decided = world
            .decide_question(&question.id, "ethan", "Keep it.")
            .unwrap();
        assert_eq!(decided.thread, thread.id);
        assert_eq!(
            world.threads().unwrap().threads[0].thread.decisions.len(),
            2
        );
    }

    fn asked_before_threads(world: &World, raw: &str, who: &str) -> Question {
        let stored = block_on(world.store.get(&name(raw))).unwrap().unwrap();
        let asking = Asking {
            statement: Statement {
                question: "Keep the old login?".parse().unwrap(),
                why_it_matters: Prose::parse("People log in daily.").unwrap(),
                facts: Prose::parse("src/login.rs has both.").unwrap(),
                choices: Choices::default(),
            },
            so_far: None,
            branch: None,
            commit: None,
        };
        let noted = stored
            .item
            .ask(&plume(who), world.clock.now(), &asking, 0)
            .unwrap();
        let change = Change {
            progress: Some(noted.entry),
            question: Some(noted.question.clone()),
            ..Change::to(noted.item, Some(stored.revision))
        };
        block_on(world.store.apply(&[change])).unwrap();
        noted.question
    }

    fn gather(world: &World) -> Result<Vec<ThreadId>, OpenQuestionThreadsError> {
        let gathering = OpenQuestionThreads {
            store: &world.store,
            clock: &world.clock,
        };
        block_on(gathering.run())
    }

    #[test]
    fn a_question_about_an_item_from_no_thread_opens_a_thread_named_after_it() {
        let world = World::new();
        world.start("Log in").unwrap();
        world.add("login");
        world.assign("tawny");
        let question = world.ask("login", "tawny");
        let listed = world.threads().unwrap();
        let view = listed
            .threads
            .iter()
            .find(|view| view.thread.opened_for == Some(name("login")))
            .unwrap();
        assert_eq!(view.thread.id.as_str(), "log-in-2");
        assert_eq!(view.thread.title.as_str(), "Log in");
        assert_eq!(view.thread.started_by, plume("tawny"));
        assert_eq!(view.thread.repo, Some(RepoName::parse("plumage").unwrap()));
        assert!(view.thread.awaited.is_some());
        assert_eq!(view.questions.len(), 1);
        assert_eq!(view.questions[0].question.id, question.id);
        let decided = world
            .decide_question(&question.id, "ethan", "Keep it.")
            .unwrap();
        assert_eq!(decided.thread, view.thread.id);

        world.assign("tawny");
        let again = world.ask("login", "tawny");
        let listed = world.threads().unwrap();
        assert_eq!(listed.threads.len(), 2);
        let view = listed
            .threads
            .iter()
            .find(|view| view.thread.id.as_str() == "log-in-2")
            .unwrap();
        assert_eq!(view.questions.len(), 2);
        assert_eq!(view.questions[1].question.id, again.id);
        assert_eq!(gather(&world).unwrap(), Vec::<ThreadId>::new());
    }

    #[test]
    fn a_question_opens_its_closed_thread_again_and_wakes_its_designer() {
        let world = World::new();
        let thread = world.start("Designed tokens").unwrap();
        let decision = world.decide(&thread.id, "Daily").unwrap().id;
        world
            .draft(&thread.id, &drafted("rotate", &decision, &[]))
            .unwrap();
        world.send(&thread.id).unwrap();
        world.take("owl").unwrap();
        let answered = world.reply(&thread.id, "owl", None).unwrap();
        assert_eq!(answered.awaited, None);
        world.close(&thread.id, true).unwrap();
        assert_eq!(world.assign("tawny"), Some(name("rotate")));
        world.later();
        world.ask("rotate", "tawny");
        let listed = world.threads().unwrap();
        let asked = &listed.threads[0].thread;
        assert_eq!(asked.id, thread.id);
        assert_eq!(asked.closed, None);
        assert_eq!(
            asked.awaited.as_ref().map(|awaited| awaited.asked_at),
            Some(world.clock.now())
        );
    }

    #[test]
    fn older_questions_from_no_thread_get_one_when_the_server_starts() {
        let world = World::new();
        world.add("login");
        world.assign("tawny");
        let older = asked_before_threads(&world, "login", "tawny");
        assert!(matches!(
            world.decide_question(&older.id, "ethan", "Yes."),
            Err(DecideQuestionError::NotFromAThread)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            gather(&world),
            Err(OpenQuestionThreadsError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        world.store.lose_next_updates(3);
        assert!(matches!(
            gather(&world),
            Err(OpenQuestionThreadsError::Contended)
        ));
        let opened = gather(&world).unwrap();
        assert_eq!(opened, [ThreadId::parse("log-in").unwrap()]);
        assert_eq!(gather(&world).unwrap(), Vec::<ThreadId>::new());
        let decided = world.decide_question(&older.id, "ethan", "Yes.").unwrap();
        assert_eq!(decided.thread, opened[0]);
    }

    #[test]
    fn deciding_a_question_needs_its_item_to_come_from_an_open_thread() {
        let (world, thread, question) = sent_and_asked();
        world.close(&thread.id, true).unwrap();
        assert!(matches!(
            world.decide_question(&question.id, "ethan", "Keep it."),
            Err(DecideQuestionError::Closed { by }) if by == plume("ethan")
        ));
        world.close(&thread.id, false).unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.decide_question(&question.id, "ethan", "Keep it."),
            Err(DecideQuestionError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.decide_question(&question.id, "ethan", "Keep it."),
            Err(DecideQuestionError::Unavailable(_))
        ));
        assert!(matches!(
            world.threads(),
            Err(ListThreadsError::Unavailable(_))
        ));
    }

    #[test]
    fn a_withdrawn_question_is_not_decided() {
        let (world, _thread, question) = sent_and_asked();
        let request = RequestContext {
            store: &world.store,
            clock: &world.clock,
        };
        block_on(request.run(&question.id, &plume("ethan"), None)).unwrap();
        assert_eq!(world.assign("tawny"), Some(name("rotate")));
        let withdraw = WithdrawQuestion {
            store: &world.store,
            clock: &world.clock,
        };
        let reason = "docs/rejoin.md says it.".parse().unwrap();
        block_on(withdraw.run(&question.id, &plume("tawny"), &reason)).unwrap();
        assert!(matches!(
            world.decide_question(&question.id, "ethan", "Keep it."),
            Err(DecideQuestionError::Withdrawn { by }) if by == plume("tawny")
        ));
    }

    #[test]
    fn threads_are_listed_open_first_then_by_activity() {
        let world = World::new();
        let first = world.start("First").unwrap();
        world.later();
        let second = world.start("Second").unwrap();
        world.later();
        world.say(&first.id, "Back to this.").unwrap();
        let third = world.start("Third").unwrap();
        world.close(&third.id, true).unwrap();
        let order: Vec<ThreadId> = world
            .threads()
            .unwrap()
            .threads
            .into_iter()
            .map(|view| view.thread.id)
            .collect();
        assert_eq!(order, [first.id, second.id, third.id]);
    }

    fn proposing(drafts: Vec<DraftItem>, decided: Option<&str>) -> Proposed {
        Proposed {
            ruling: decided.map(ruling),
            drafts,
            threads: Vec::new(),
            repos: Vec::new(),
        }
    }

    #[test]
    fn a_designer_says_it_short_until_the_person_asks_for_detail() {
        let world = World::new();
        let thread = world.start("Tokens").unwrap();
        world.switch(&thread.id, true).unwrap();
        world.take("barn").unwrap().unwrap();
        let long = "Rotate daily, because a leak then lasts a day. ".repeat(40);
        assert!(matches!(
            world.reply_saying(&thread.id, "barn", &long),
            Err(ReplyInThreadError::TooLong { max: 1_200 })
        ));
        world
            .reply_saying(&thread.id, "barn", "Rotate daily.")
            .unwrap();
        world.later();
        world
            .say(&thread.id, "Why daily? Give me more detail.")
            .unwrap();
        world.take("barn").unwrap().unwrap();
        world.reply_saying(&thread.id, "barn", &long).unwrap();
    }

    #[test]
    fn a_designer_takes_one_reply_at_a_time_and_is_seen_doing_it() {
        let world = World::new();
        let quiet = world.start("Quiet").unwrap();
        assert_eq!(world.take("barn").unwrap(), None);
        let listed = world.threads().unwrap();
        assert_eq!(listed.designers.len(), 1);
        assert_eq!(listed.designers[0].plume, plume("barn"));
        let on = world.switch(&quiet.id, true).unwrap();
        assert!(on.awaited.is_some());
        assert_eq!(world.switch(&quiet.id, true).unwrap(), on);
        world.later();
        let designed = world.start("Designed tokens").unwrap();
        let held = world.take("barn").unwrap().unwrap();
        assert_eq!(held.id, quiet.id);
        assert_eq!(world.take("barn").unwrap().unwrap().id, quiet.id);
        assert_eq!(world.take("tawny").unwrap().unwrap().id, designed.id);
        assert_eq!(world.take("snowy").unwrap(), None);
        assert!(matches!(
            world.keep(&quiet.id, "tawny", false),
            Err(KeepReplyError::HeldByOther { by }) if by == plume("barn")
        ));
        world.keep(&quiet.id, "barn", false).unwrap();
        world.keep(&quiet.id, "barn", true).unwrap();
        assert!(matches!(
            world.keep(&quiet.id, "barn", false),
            Err(KeepReplyError::NotHeld)
        ));
        assert_eq!(world.take("snowy").unwrap().unwrap().id, quiet.id);
        world.switch(&quiet.id, false).unwrap();
        assert!(matches!(
            world.keep(&quiet.id, "snowy", false),
            Err(KeepReplyError::NotAwaited)
        ));
        assert!(matches!(
            world.reply(&quiet.id, "snowy", None),
            Err(ReplyInThreadError::NotAwaited)
        ));
        let missing = ThreadId::parse("missing").unwrap();
        assert!(matches!(
            world.keep(&missing, "snowy", false),
            Err(KeepReplyError::NotFound)
        ));
        assert!(matches!(
            world.switch(&missing, true),
            Err(SwitchDesignAgentError::NotFound)
        ));
        world.close(&designed.id, true).unwrap();
        assert!(matches!(
            world.keep(&designed.id, "tawny", false),
            Err(KeepReplyError::Closed { .. })
        ));
        assert!(matches!(
            world.reply(&designed.id, "tawny", None),
            Err(ReplyInThreadError::Closed { .. })
        ));
        assert!(matches!(
            world.switch(&designed.id, false),
            Err(SwitchDesignAgentError::Closed { .. })
        ));
        world.close(&designed.id, false).unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.switch(&quiet.id, true),
            Err(SwitchDesignAgentError::Contended)
        ));
        world.clock.advance(Duration::from_secs(120));
        world.store.lose_next_updates(3);
        assert!(matches!(world.take("owl"), Err(TakeReplyError::Contended)));
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.keep(&designed.id, "tawny", false),
            Err(KeepReplyError::Contended)
        ));
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.reply(&designed.id, "tawny", None),
            Err(ReplyInThreadError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.take("barn"),
            Err(TakeReplyError::Unavailable(_))
        ));
        assert!(matches!(
            world.keep(&designed.id, "tawny", false),
            Err(KeepReplyError::Unavailable(_))
        ));
        assert!(matches!(
            world.reply(&designed.id, "tawny", None),
            Err(ReplyInThreadError::Unavailable(_))
        ));
        assert!(matches!(
            world.switch(&quiet.id, true),
            Err(SwitchDesignAgentError::Unavailable(_))
        ));
    }

    impl World {
        fn big_picture(&self) -> Result<Thread, OpenBigPictureError> {
            let open = OpenBigPicture {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(open.run(&plume("ethan")))
        }

        fn follow(&self, follows: &[DecisionId]) -> Result<Thread, StartThreadError> {
            let start = StartThread {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(start.run(NewThread {
                title: None,
                tags: BTreeSet::new(),
                repo: None,
                reads: BTreeSet::new(),
                by: plume("ethan"),
                first: Some(Prose::parse("How the atlas shows plumes.").unwrap()),
                follows: follows.iter().cloned().collect(),
            }))
        }
    }

    fn split(title: &str, follows: &[DecisionId]) -> ProposedThread {
        ProposedThread {
            title: Title::parse(title).unwrap(),
            about: Prose::parse("Work out how tokens rotate.").unwrap(),
            follows: follows.iter().cloned().collect(),
        }
    }

    #[test]
    fn there_is_one_big_picture_and_it_drafts_no_work() {
        let world = World::new();
        world.start("big picture").unwrap();
        let big = world.big_picture().unwrap();
        assert_eq!(big.kind, ThreadKind::BigPicture);
        assert_eq!(big.id.as_str(), "big-picture-2");
        assert_eq!(world.big_picture().unwrap(), big);
        let decision = world.decide(&big.id, "Plumes are workers").unwrap();
        assert!(matches!(
            world.draft(&big.id, &drafted("rotate", &decision.id, &[])),
            Err(DraftWorkError::BigPicture)
        ));
        world.say(&big.id, "How do tokens fit?").unwrap();
        world.take("barn").unwrap().unwrap();
        let drafting = proposing(vec![drafted("rotate", &decision.id, &[])], None);
        assert!(matches!(
            world.reply(&big.id, "barn", Some(&drafting)),
            Err(ReplyInThreadError::BigPicture)
        ));
        let missing = DecisionId::of(&big.id, 9);
        let astray = Proposed {
            threads: vec![split("Token rotation", std::slice::from_ref(&missing))],
            ..proposing(Vec::new(), None)
        };
        assert!(matches!(
            world.reply(&big.id, "barn", Some(&astray)),
            Err(ReplyInThreadError::UnknownDecision(_))
        ));

        let fresh = World::new();
        fresh.store.lose_next_updates(100);
        assert!(matches!(
            fresh.big_picture(),
            Err(OpenBigPictureError::Contended)
        ));
        fresh.store.set_unavailable(true);
        assert!(matches!(
            fresh.big_picture(),
            Err(OpenBigPictureError::Unavailable(_))
        ));
    }

    #[test]
    fn a_feature_thread_follows_decisions_that_exist() {
        let world = World::new();
        let big = world.big_picture().unwrap();
        let decision = world.decide(&big.id, "Plumes are workers").unwrap();
        let feature = world.follow(std::slice::from_ref(&decision.id)).unwrap();
        assert_eq!(feature.kind, ThreadKind::Feature);
        assert_eq!(feature.follows, [decision.id.clone()].into());
        assert!(feature.awaited.is_some());
        assert!(matches!(
            world.follow(&[DecisionId::of(&big.id, 9)]),
            Err(StartThreadError::UnknownDecision(_))
        ));
    }

    #[test]
    fn accepting_a_split_starts_feature_threads_that_follow_the_decision() {
        let world = World::new();
        let big = world.big_picture().unwrap();
        let earlier = world.decide(&big.id, "Plumes are workers").unwrap();
        world
            .say(&big.id, "Tokens and the atlas: two features?")
            .unwrap();
        world.take("barn").unwrap().unwrap();
        let proposed = Proposed {
            threads: vec![
                split("Token rotation", std::slice::from_ref(&earlier.id)),
                split("Atlas plumes", &[]),
            ],
            ..proposing(Vec::new(), Some("Tokens are their own feature"))
        };
        let replied = world.reply(&big.id, "barn", Some(&proposed)).unwrap();
        let id = replied.proposals[0].id.clone();
        let accepted = world.accept(&id, "ethan", None).unwrap();
        assert_eq!(world.accept(&id, "ethan", None).unwrap(), accepted);
        let recorded = accepted.decisions[1].id.clone();
        let threads = world.threads().unwrap().threads;
        let started: Vec<&Thread> = threads
            .iter()
            .map(|view| &view.thread)
            .filter(|thread| thread.kind == ThreadKind::Feature)
            .collect();
        assert_eq!(started.len(), 2);
        let rotation = started
            .iter()
            .find(|thread| thread.title.as_str() == "Token rotation")
            .unwrap();
        assert_eq!(rotation.follows, [earlier.id, recorded.clone()].into());
        assert_eq!(rotation.started_by, plume("ethan"));
        assert!(rotation.awaited.is_some());
        let atlas = started
            .iter()
            .find(|thread| thread.title.as_str() == "Atlas plumes")
            .unwrap();
        assert_eq!(atlas.follows, [recorded].into());
    }

    #[test]
    fn a_person_accepts_what_a_designer_proposed() {
        let world = World::new();
        world.add("login");
        let thread = world.start("Designed tokens").unwrap();
        world.take("barn").unwrap().unwrap();
        let decision = DecisionId::of(&thread.id, 1);
        let proposed = proposing(vec![drafted("rotate", &decision, &[])], Some("Daily"));
        let replied = world.reply(&thread.id, "barn", Some(&proposed)).unwrap();
        let id = replied.proposals[0].id.clone();
        let edited = ruling("Daily, at midnight");
        let accepted = world.accept(&id, "ethan", Some(&edited)).unwrap();
        assert_eq!(world.accept(&id, "ethan", Some(&edited)).unwrap(), accepted);
        assert_eq!(accepted.decisions[0].first.by, plume("ethan"));
        assert_eq!(accepted.decisions[0].ruling(), &edited);
        assert_eq!(accepted.drafts, [] as [plumage_kernel::DraftItem; 0]);
        assert_eq!(accepted.sent[0].draft.decision, accepted.decisions[0].id);
        let stored = block_on(world.store.get(&name("rotate"))).unwrap().unwrap();
        assert_eq!(
            stored.item.links.decided_in,
            Some(accepted.decisions[0].id.clone())
        );
        assert!(matches!(
            world.accept(&id, "snowy", None),
            Err(AcceptProposalError::AlreadyHandled { accepted: true, .. })
        ));
        assert!(matches!(
            world.put_aside(&id, "ethan"),
            Err(DiscardProposalError::AlreadyHandled { accepted: true, .. })
        ));
        let edit = EditDecision {
            store: &world.store,
            clock: &world.clock,
        };
        assert!(matches!(
            block_on(edit.run(&accepted.decisions[0].id, &plume("barn"), &ruling("x"))),
            Err(EditDecisionError::OnlyProposes { .. })
        ));
        let send = SendDrafts {
            store: &world.store,
            clock: &world.clock,
            default_checks: &world.defaults,
        };
        world
            .draft(&thread.id, &drafted("audit", &decision, &[]))
            .unwrap();
        assert!(matches!(
            block_on(send.run(&thread.id, &plume("barn"))),
            Err(SendDraftsError::OnlyProposes { .. })
        ));
        let holder = ["tawny", "snowy", "owl"]
            .into_iter()
            .find(|who| world.assign(who) == Some(name("rotate")))
            .unwrap();
        let question = world.ask("rotate", holder);
        assert!(matches!(
            world.decide_question(&question.id, "barn", "Keep it."),
            Err(DecideQuestionError::OnlyProposes { .. })
        ));
    }

    #[test]
    fn a_designer_proposes_and_a_person_decides() {
        let world = World::new();
        world.add("login");
        let thread = world.start("Designed tokens").unwrap();
        assert!(matches!(
            world.reply(&thread.id, "barn", None),
            Err(ReplyInThreadError::NotHeld)
        ));
        world.take("barn").unwrap().unwrap();
        assert!(matches!(
            world.reply(&thread.id, "tawny", None),
            Err(ReplyInThreadError::HeldByOther { by }) if by == plume("barn")
        ));
        let decision = DecisionId::of(&thread.id, 1);
        let rotate = drafted("rotate", &decision, &[]);
        for (proposed, refused) in [
            (
                proposing(vec![drafted("login", &decision, &[])], Some("Daily")),
                "NameTaken",
            ),
            (
                proposing(vec![rotate.clone(), rotate.clone()], Some("Daily")),
                "DraftedTwice",
            ),
            (
                proposing(vec![drafted("x", &decision, &["nowhere"])], Some("Daily")),
                "UnknownNeed",
            ),
            (proposing(vec![rotate.clone()], None), "UnknownDecision"),
        ] {
            let refusal = world.reply(&thread.id, "barn", Some(&proposed));
            let named = match refusal {
                Err(ReplyInThreadError::NameTaken(_)) => "NameTaken",
                Err(ReplyInThreadError::DraftedTwice(_)) => "DraftedTwice",
                Err(ReplyInThreadError::UnknownNeed(_)) => "UnknownNeed",
                Err(ReplyInThreadError::UnknownDecision(_)) => "UnknownDecision",
                other => panic!("{other:?}"),
            };
            assert_eq!(named, refused);
        }
        let proposed = proposing(vec![rotate.clone()], Some("Daily"));
        let replied = world.reply(&thread.id, "barn", Some(&proposed)).unwrap();
        assert_eq!(
            world.reply(&thread.id, "barn", Some(&proposed)).unwrap(),
            replied
        );
        assert!(replied.decisions.is_empty() && replied.drafts.is_empty());
        let id = replied.proposals[0].id.clone();

        assert!(matches!(
            world.accept(&id, "barn", None),
            Err(AcceptProposalError::OnlyProposes { by }) if by == plume("barn")
        ));
        assert!(matches!(
            world.put_aside(&id, "barn"),
            Err(DiscardProposalError::OnlyProposes { .. })
        ));
        let record = RecordDecision {
            store: &world.store,
            clock: &world.clock,
        };
        assert!(matches!(
            block_on(record.run(&thread.id, &plume("barn"), &ruling("Mine"))),
            Err(RecordDecisionError::OnlyProposes { .. })
        ));
        let missing = ProposalId::of(&thread.id, 9);
        assert!(matches!(
            world.accept(&missing, "ethan", None),
            Err(AcceptProposalError::NotFound)
        ));
        assert!(matches!(
            world.put_aside(&missing, "ethan"),
            Err(DiscardProposalError::NotFound)
        ));
        world.close(&thread.id, true).unwrap();
        assert!(matches!(
            world.accept(&id, "ethan", None),
            Err(AcceptProposalError::Closed { .. })
        ));
        assert!(matches!(
            world.put_aside(&id, "ethan"),
            Err(DiscardProposalError::Closed { .. })
        ));
        world.close(&thread.id, false).unwrap();
    }

    #[test]
    fn a_proposal_may_go_stale_or_be_put_aside() {
        let world = World::new();
        world.add("login");
        let thread = world.start("Designed tokens").unwrap();
        let decision = world.decide(&thread.id, "Daily").unwrap().id;
        world.take("barn").unwrap().unwrap();
        let proposed = proposing(
            vec![
                drafted("rotate", &decision, &["login"]),
                drafted("audit", &decision, &["rotate"]),
            ],
            None,
        );
        let replied = world.reply(&thread.id, "barn", Some(&proposed)).unwrap();
        let first = replied.proposals[0].id.clone();
        world.say(&thread.id, "And the audit?").unwrap();
        world.take("barn").unwrap().unwrap();
        let again = world.reply(&thread.id, "barn", Some(&proposed)).unwrap();
        let second = again.proposals[1].id.clone();
        let put_aside = world.put_aside(&second, "ethan").unwrap();
        assert_eq!(world.put_aside(&second, "ethan").unwrap(), put_aside);
        assert!(matches!(
            world.accept(&second, "ethan", None),
            Err(AcceptProposalError::AlreadyHandled {
                accepted: false,
                ..
            })
        ));
        world.add("audit");
        assert!(matches!(
            world.accept(&first, "ethan", None),
            Err(AcceptProposalError::NameTaken(taken)) if taken == name("audit")
        ));
        let lonely = World::new();
        lonely.add("frame");
        let thread = lonely.start("Designed lonely").unwrap();
        let decision = lonely.decide(&thread.id, "Daily").unwrap().id;
        lonely.take("barn").unwrap().unwrap();
        let proposed = proposing(vec![drafted("rotate", &decision, &["frame"])], None);
        let replied = lonely.reply(&thread.id, "barn", Some(&proposed)).unwrap();
        let id = replied.proposals[0].id.clone();
        lonely.store.lose_next_updates(9);
        assert!(matches!(
            lonely.accept(&id, "ethan", None),
            Err(AcceptProposalError::Contended)
        ));
        lonely.store.lose_next_updates(3);
        assert!(matches!(
            lonely.put_aside(&id, "ethan"),
            Err(DiscardProposalError::Contended)
        ));
        lonely.store.set_unavailable(true);
        assert!(matches!(
            lonely.put_aside(&id, "ethan"),
            Err(DiscardProposalError::Unavailable(_))
        ));
        assert!(matches!(
            lonely.accept(&id, "ethan", None),
            Err(AcceptProposalError::Unavailable(_))
        ));
        lonely.store.set_unavailable(false);
        assert_eq!(
            lonely.accepting(&id, "ethan", None, false).unwrap().items,
            [name("rotate")]
        );
    }

    #[test]
    fn a_proposal_whose_work_cannot_go_is_noted_for_its_designer() {
        let world = World::new();
        let thread = world.start("Designed tokens").unwrap();
        let decision = world.decide(&thread.id, "Daily").unwrap().id;
        world
            .draft(&thread.id, &drafted("frame", &decision, &[]))
            .unwrap();
        world.take("barn").unwrap().unwrap();
        let proposed = proposing(vec![drafted("rotate", &decision, &["frame"])], None);
        let replied = world.reply(&thread.id, "barn", Some(&proposed)).unwrap();
        let id = replied.proposals[0].id.clone();
        assert!(matches!(
            world.accept(&id, "ethan", None),
            Err(AcceptProposalError::UnknownNeed(need)) if need == name("frame")
        ));
        assert!(!world.on_board("rotate"));
        let noted = world.threads().unwrap().threads[0].thread.clone();
        let refusal = noted.proposal(&id).unwrap().refused.clone().unwrap();
        assert_eq!(refusal.by, plume("ethan"));
        assert!(refusal.reason.as_str().contains("frame"));
        assert!(noted.proposal(&id).unwrap().handled.is_none());
        assert!(noted.awaited.is_some());
        world.send(&thread.id).unwrap();
        let accepted = world.accepting(&id, "ethan", None, false).unwrap();
        assert_eq!(accepted.items, [name("rotate")]);
        assert_eq!(accepted.thread.proposal(&id).unwrap().refused, None);
        assert_eq!(
            world.accepting(&id, "ethan", None, false).unwrap().items,
            Vec::<ItemName>::new()
        );

        let elsewhere = World::new();
        let thread = elsewhere.start("Designed elsewhere").unwrap();
        let decision = DecisionId::of(&thread.id, 1);
        elsewhere.take("barn").unwrap().unwrap();
        let unchecked = DraftItem {
            repo: Some(RepoName::parse("ninox").unwrap()),
            ..drafted("rotate", &decision, &[])
        };
        let proposed = proposing(vec![unchecked], Some("Daily"));
        let replied = elsewhere
            .reply(&thread.id, "barn", Some(&proposed))
            .unwrap();
        let id = replied.proposals[0].id.clone();
        assert!(matches!(
            elsewhere.accept(&id, "ethan", None),
            Err(AcceptProposalError::NoChecks { item, repo })
                if item == name("rotate") && repo.as_str() == "ninox"
        ));
        let noted = elsewhere.threads().unwrap().threads[0].thread.clone();
        assert_eq!(noted.decisions, [] as [plumage_kernel::Decision; 0]);
        assert!(noted.proposal(&id).unwrap().refused.is_some());
    }

    #[test]
    fn accepting_over_drafts_of_another_decision_names_them_first() {
        let world = World::new();
        let thread = world.start("Designed tokens").unwrap();
        let earlier = world.decide(&thread.id, "Daily").unwrap().id;
        world
            .draft(&thread.id, &drafted("rotate", &earlier, &[]))
            .unwrap();
        world.take("barn").unwrap().unwrap();
        let later = DecisionId::of(&thread.id, 2);
        let proposed = proposing(vec![drafted("rotate", &later, &[])], Some("Hourly"));
        let replied = world.reply(&thread.id, "barn", Some(&proposed)).unwrap();
        let id = replied.proposals[0].id.clone();
        assert!(matches!(
            world.accept(&id, "ethan", None),
            Err(AcceptProposalError::Replaces(replaced))
                if replaced.len() == 1
                    && replaced[0].name == name("rotate")
                    && replaced[0].decision == earlier
        ));
        let untouched = world.threads().unwrap().threads[0].thread.clone();
        assert_eq!(untouched.drafts[0].decision, earlier);
        assert!(untouched.proposal(&id).unwrap().handled.is_none());
        assert!(untouched.proposal(&id).unwrap().refused.is_none());
        assert!(!world.on_board("rotate"));
        let accepted = world.accepting(&id, "ethan", None, true).unwrap();
        assert_eq!(accepted.items, [name("rotate")]);
        assert_eq!(accepted.thread.drafts, [] as [plumage_kernel::DraftItem; 0]);
        assert_eq!(accepted.thread.sent[0].draft.decision, later);
    }
}
