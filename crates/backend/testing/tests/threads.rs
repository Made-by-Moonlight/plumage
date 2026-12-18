#[cfg(test)]
mod threads {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AddItem, AnswerQuestion, AskQuestion, AssignItem, CloseThread, CloseThreadError,
        DecideQuestion, DecideQuestionError, Decided, DiscardDraft, DiscardDraftError, DraftWork,
        DraftWorkError, EditDecision, EditDecisionError, GetItem, ListThreads, ListThreadsError,
        NewItem, NewThread, RecordDecision, RecordDecisionError, RequestContext, SayInThread,
        SayInThreadError, SendDrafts, SendDraftsError, SentDrafts, StartThread, StartThreadError,
        WithdrawQuestion,
    };
    use plumage_backend_domain::{
        Asking, Assignee, Brief, DefaultChecks, ItemState, Lease, Links, Statement, Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore, thread_store_contract};
    use plumage_kernel::{
        AnswerText, CheckCommand, Choices, Decision, DecisionId, DraftItem, ItemName, Line,
        Outcome, PlumeName, Prose, Question, QuestionId, RepoName, Ruling, Tag, Thread, ThreadId,
        Title, UnixMillis,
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
            block_on(start.run(NewThread {
                title: Title::parse(title).unwrap(),
                tags: [Tag::parse("auth").unwrap()].into(),
                repo: Some(RepoName::parse("plumage").unwrap()),
                by: plume("ethan"),
                first: Some(Prose::parse("Plumes keep one token for life.").unwrap()),
            }))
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
                plume: plume(who),
                repo: RepoName::parse("plumage").unwrap(),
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
    }

    fn drafted(raw: &str, decision: &DecisionId, needs: &[&str]) -> DraftItem {
        DraftItem {
            name: name(raw),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            decision: decision.clone(),
            tags: BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: None,
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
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

    #[test]
    fn deciding_a_question_needs_its_item_to_come_from_an_open_thread() {
        let world = World::new();
        world.add("login");
        world.assign("tawny");
        let elsewhere = world.ask("login", "tawny");
        assert!(matches!(
            world.decide_question(&elsewhere.id, "ethan", "Yes."),
            Err(DecideQuestionError::NotFromAThread)
        ));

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
}
