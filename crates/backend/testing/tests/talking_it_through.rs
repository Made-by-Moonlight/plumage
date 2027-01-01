#[cfg(test)]
mod talking_it_through {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;

    use plumage_backend_app::{
        AddItem, AnswerInChat, AnswerInChatError, AskQuestion, ChatStore, ClaimItem, IdeasWrite,
        ItemStore, NewItem, OpenWork, ReadProject, Reply, SayInProject, SayInProjectError,
        SettleInChat, SettleInChatError, SpecStore, TakeWork, WorkBrief,
    };
    use plumage_backend_domain::{Asking, Assignee, Brief, DefaultChecks, Lease, Links, Task};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        ChatMessage, ChatProposal, Choice, Choices, DecisionId, DraftItem, Handled, ItemLevel,
        ItemName, Line, Outcome, PlumeName, Project, ProjectId, ProposalId, Prose, QuestionText,
        RepoName, Ruling, SentItem, Settled, Settling, SpecCause, Stage, Statement, Title,
        UnixMillis, Work, WorkId, WorkState,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn item(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    fn line(raw: &str) -> Line {
        Line::parse(raw).unwrap()
    }

    fn at(millis: i64) -> FixedClock {
        FixedClock::at(UnixMillis::new(millis))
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
            id: work("store"),
            project: project(),
            label: Title::parse("Idle tickets on the board").unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }))
        .unwrap();
        store
    }

    fn draft(raw: &str) -> DraftItem {
        DraftItem {
            name: item(raw),
            title: Title::parse("Idle tickets on the board").unwrap(),
            decision: DecisionId::of(&work("store"), 1),
            tags: BTreeSet::new(),
            outcome: Outcome::parse("Every idle ticket says why.").unwrap(),
            why: None,
            repo: Some(RepoName::parse("plumage").unwrap()),
            checks: Vec::new(),
            judge: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            reads: BTreeSet::new(),
            needs: BTreeSet::new(),
            issues: BTreeSet::new(),
            priority: false,
        }
    }

    fn sent_from_store(store: &InMemoryItemStore, raw: &str) {
        let proposal = ProposalId::of(&work("store"), 1);
        block_on(store.write_ideas(
            &project(),
            &work("store"),
            &IdeasWrite::Propose(ChatProposal {
                id: proposal.clone(),
                by: plume("heron"),
                at: UnixMillis::new(2),
                ruling: Some(Ruling {
                    decided: line("Idle tickets say why"),
                    why: prose("They sat silent for days."),
                    considered: Vec::new(),
                }),
                drafts: Vec::new(),
                handled: None,
            }),
            &[],
        ))
        .unwrap();
        block_on(store.write_ideas(
            &project(),
            &work("store"),
            &IdeasWrite::Accept {
                proposal,
                decision: None,
                sent: vec![SentItem {
                    draft: draft(raw),
                    by: plume("heron"),
                    at: UnixMillis::new(3),
                }],
                handled: Handled {
                    by: plume("ana"),
                    at: UnixMillis::new(4),
                    accepted: true,
                },
            },
            &[],
        ))
        .unwrap();
    }

    fn added(store: &InMemoryItemStore, raw: &str, in_project: bool) {
        block_on(
            AddItem {
                store,
                clock: &at(5),
                default_checks: &DefaultChecks::default(),
            }
            .run(NewItem {
                name: item(raw),
                title: Title::parse("Notes go away once they no longer hold").unwrap(),
                task: Task::Work,
                level: ItemLevel::Standard,
                tags: BTreeSet::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("Notes that no longer hold go.").unwrap()),
                    repo: Some(RepoName::parse("made-by-moonlight/plumage").unwrap()),
                    ..Brief::default()
                },
                links: Links {
                    project: in_project.then(project),
                    ..Links::default()
                },
            }),
        )
        .unwrap();
    }

    fn asked_about(store: &InMemoryItemStore, raw: &str) {
        added(store, raw, true);
        block_on(
            ClaimItem {
                store,
                clock: &at(10),
                lease: LEASE,
            }
            .run(&item(raw), &plume("wren")),
        )
        .unwrap();
        block_on(
            AskQuestion {
                store,
                clock: &at(10),
            }
            .run(
                &item(raw),
                &plume("wren"),
                &Asking {
                    statement: Statement {
                        question: QuestionText::parse(
                            "Should tickets with no repo give a reason too?",
                        )
                        .unwrap(),
                        why_it_matters: prose("They sit silent today."),
                        facts: prose("Twice in the last month."),
                        choices: Choices::new(vec![Choice {
                            text: line("Both"),
                            leads_to: line("Every idle ticket says why."),
                        }])
                        .unwrap(),
                    },
                    so_far: None,
                    branch: None,
                    commit: None,
                },
                None,
            ),
        )
        .unwrap();
    }

    fn given_back(store: &InMemoryItemStore, raw: &str) {
        added(store, raw, true);
        let stored = block_on(store.get(&item(raw))).unwrap().unwrap();
        let mut held = stored.item.clone();
        held.needs_person = true;
        block_on(store.update(&held, stored.revision)).unwrap();
    }

    fn say(store: &InMemoryItemStore, when: i64, on: &str, text: &str) {
        block_on(
            SayInProject {
                store,
                clock: &at(when),
            }
            .run(
                &project(),
                Some(&work(on)),
                &plume("ana"),
                &prose(text),
                Vec::new(),
            ),
        )
        .unwrap();
    }

    fn take(store: &InMemoryItemStore, when: i64) -> WorkBrief {
        block_on(
            TakeWork {
                store,
                clock: &at(when),
                lease: &LEASE,
            }
            .run(&Assignee {
                plume: plume("heron"),
                repos: BTreeSet::new(),
                tags: BTreeSet::new(),
                explains_questions: false,
                craft: None,
            }),
        )
        .unwrap()
        .expect("a thread waits for the designer")
    }

    fn answer(
        store: &InMemoryItemStore,
        when: i64,
        on: &str,
        text: &str,
        settling: Option<&Settling>,
    ) -> Result<ChatMessage, AnswerInChatError> {
        block_on(
            AnswerInChat {
                store,
                clock: &at(when),
            }
            .run_reply(
                &plume("heron"),
                &project(),
                &work(on),
                &Reply {
                    text: &prose(text),
                    filing: None,
                    proposed: None,
                    designs: Vec::new(),
                    settling,
                },
            ),
        )
        .map(|answered| answered.message)
    }

    fn turn(store: &InMemoryItemStore, when: i64, on: &str, said: &str, answered: &str) {
        say(store, when, on, said);
        let brief = take(store, when + 1);
        assert_eq!(brief.work.id, work(on));
        answer(store, when + 2, on, answered, None).unwrap();
    }

    fn thread(store: &InMemoryItemStore, id: &str) -> OpenWork {
        block_on(
            ReadProject {
                store,
                clock: &at(100),
            }
            .run(&project(), None, false),
        )
        .unwrap()
        .open
        .into_iter()
        .find(|open| open.work.id == work(id))
        .unwrap_or_else(|| panic!("no thread {id}"))
    }

    fn messages(store: &InMemoryItemStore, id: &str) -> Vec<ChatMessage> {
        block_on(store.chat_messages(&project(), Some(&work(id)))).unwrap()
    }

    fn both(raw: &str) -> Settling {
        Settling {
            item: item(raw),
            decided: line("Both kinds of ticket give a reason"),
            told: prose(
                "Both kinds of ticket give a reason, because the second is the one that sat \
                 silent for 4 days.",
            ),
            lines: vec![
                line("A ticket with no repo says: \"It names no repo yet\"."),
                line("A ticket whose repo nobody has says: \"No computer has this repo yet\"."),
            ],
        }
    }

    fn wait_for_the_fix(raw: &str) -> Settling {
        Settling {
            item: item(raw),
            decided: line("Wait for the fix, then start it again"),
            told: prose(
                "Start it again from the newer main once the fetch fix is installed; the finished \
                 work is saved and nothing else waits for it.",
            ),
            lines: Vec::new(),
        }
    }

    #[test]
    fn a_reply_in_a_thread_with_a_question_leaves_the_question_to_the_designer() {
        let store = stocked();
        sent_from_store(&store, "idle-tickets");
        asked_about(&store, "idle-tickets");

        say(&store, 20, "store", "How often does that happen?");

        let shown = thread(&store, "store");
        assert_eq!(shown.asked.len(), 1);
        assert!(
            shown.work.awaited.is_some(),
            "the designer is asked to answer"
        );
    }

    #[test]
    fn a_discussion_of_several_turns_settles_a_question_only_once_the_person_decided() {
        let store = stocked();
        sent_from_store(&store, "idle-tickets");
        asked_about(&store, "idle-tickets");

        turn(
            &store,
            20,
            "store",
            "How often does that happen?",
            "A ticket without a repo: twice in the last month.",
        );
        assert_eq!(thread(&store, "store").asked.len(), 1);
        turn(
            &store,
            30,
            "store",
            "Then only do the first.",
            "We can, but the other is the ticket that sat for 4 days. Leave it out anyway?",
        );
        assert_eq!(thread(&store, "store").asked.len(), 1);
        turn(
            &store,
            40,
            "store",
            "Ah. No, then I want both. What would the ticket say?",
            "\"It names no repo yet\" and \"No computer has this repo yet\". Shall I ask wren?",
        );
        assert_eq!(thread(&store, "store").asked.len(), 1);
        let early = block_on(
            SettleInChat {
                store: &store,
                clock: &at(45),
            }
            .run(
                &plume("heron"),
                &project(),
                &work("store"),
                &both("idle-tickets"),
            ),
        );
        assert!(matches!(early, Err(SettleInChatError::NotDecidedByPerson)));
        assert_eq!(thread(&store, "store").asked.len(), 1);

        let asked = thread(&store, "store").asked[0].question.id.clone();
        say(&store, 50, "store", "Yes, but say computer, not machine.");
        take(&store, 51);
        let settled = answer(
            &store,
            52,
            "store",
            "wren is carrying on. If I got something wrong, say so here.",
            Some(&both("idle-tickets")),
        )
        .unwrap();

        assert_eq!(thread(&store, "store").asked.len(), 0);
        let told = settled
            .told
            .clone()
            .expect("the answer keeps what the builder was told");
        assert_eq!(told.decided, line("Both kinds of ticket give a reason"));
        assert_eq!(messages(&store, "store").last(), Some(&settled));
        let question = block_on(store.question(&asked)).unwrap().unwrap();
        match question.stage() {
            Stage::Settled(Settled::Answered { by }) => {
                assert_eq!(by, plume("heron").acting_for(&plume("ana")));
            }
            other => panic!("the question is settled by the answer, not {other:?}"),
        }
        let given = question.given(&[]).expect("the question has an answer");
        assert_eq!(given.text.as_str(), told.told.as_str());
        let spec = block_on(store.spec(&project(), &work("store"))).unwrap();
        assert_eq!(spec.len(), 2);
        assert!(
            spec.iter()
                .all(|line| line.first.cause == SpecCause::Answered(question.id.clone()))
        );
        block_on(
            ClaimItem {
                store: &store,
                clock: &at(60),
                lease: LEASE,
            }
            .run(&item("idle-tickets"), &plume("wren")),
        )
        .unwrap();
    }

    #[test]
    fn work_put_on_the_board_directly_gets_its_own_thread_when_something_is_said() {
        let store = stocked();
        asked_about(&store, "notes-go");

        say(&store, 20, "notes-go", "Why did it stop?");

        let shown = thread(&store, "notes-go");
        assert_eq!(
            shown.work.label.as_str(),
            "Notes go away once they no longer hold"
        );
        assert_eq!(shown.asked.len(), 1, "its question shows in its own thread");
        assert_eq!(messages(&store, "notes-go").len(), 1);
        let brief = take(&store, 21);
        assert_eq!(brief.items.len(), 1);
        assert_eq!(brief.items[0].name, item("notes-go"));
        assert_eq!(brief.questions.len(), 1);
    }

    #[test]
    fn nothing_starts_a_thread_for_a_name_that_is_no_item_of_the_project() {
        let store = stocked();
        added(&store, "elsewhere", false);

        for name in ["elsewhere", "nothing-of-that-name"] {
            let refused = block_on(
                SayInProject {
                    store: &store,
                    clock: &at(20),
                }
                .run(
                    &project(),
                    Some(&work(name)),
                    &plume("ana"),
                    &prose("Hello?"),
                    Vec::new(),
                ),
            );
            assert!(matches!(refused, Err(SayInProjectError::UnknownWork)));
        }
    }

    #[test]
    fn work_builders_gave_back_goes_on_only_once_the_person_decided() {
        let store = stocked();
        given_back(&store, "notes-go");

        turn(
            &store,
            20,
            "notes-go",
            "Do we lose anything by waiting?",
            "No. The finished work is saved.",
        );
        turn(
            &store,
            30,
            "notes-go",
            "And do you need me again after the fix?",
            "No. I would start it again once the fix is installed. Shall we do that?",
        );
        let waiting = block_on(store.get(&item("notes-go"))).unwrap().unwrap();
        assert!(waiting.item.needs_person, "talking lets nothing go on");

        say(&store, 40, "notes-go", "Yes, do that.");
        take(&store, 41);
        let settled = answer(
            &store,
            42,
            "notes-go",
            "It starts again once the fix is in. I will tell you here when it merged.",
            Some(&wait_for_the_fix("notes-go")),
        )
        .unwrap();

        assert!(settled.told.is_some());
        let detail = block_on(store.detail(&item("notes-go"))).unwrap().unwrap();
        assert!(
            !detail.item.needs_person,
            "the work no longer waits for a person"
        );
        let note = detail
            .progress
            .last()
            .expect("the next builder gets a note");
        assert_eq!(note.by, plume("heron").acting_for(&plume("ana")));
        assert!(
            note.note
                .done
                .as_str()
                .contains("Wait for the fix, then start it again")
        );
        assert!(
            note.note
                .done
                .as_str()
                .contains("the finished work is saved")
        );
    }

    #[test]
    fn what_cannot_be_settled_is_refused_and_nothing_is_written() {
        let store = stocked();
        given_back(&store, "notes-go");
        added(&store, "moving", true);
        say(&store, 20, "notes-go", "Go on.");
        take(&store, 21);

        let lines_without_a_question = Settling {
            lines: vec![line("A line")],
            ..wait_for_the_fix("notes-go")
        };
        let cases = [
            (wait_for_the_fix("no-such-item"), "unknown"),
            (wait_for_the_fix("moving"), "nothing"),
            (lines_without_a_question, "lines"),
        ];
        for (settling, case) in cases {
            let refused = answer(&store, 22, "notes-go", "Done.", Some(&settling));
            match (case, refused) {
                (
                    "unknown",
                    Err(AnswerInChatError::NotSettled(SettleInChatError::UnknownItem(_))),
                )
                | (
                    "nothing",
                    Err(AnswerInChatError::NotSettled(SettleInChatError::NothingToSettle(_))),
                )
                | (
                    "lines",
                    Err(AnswerInChatError::NotSettled(SettleInChatError::LinesNeedAQuestion(_))),
                ) => {}
                (case, other) => panic!("{case}: {other:?}"),
            }
        }
        assert_eq!(messages(&store, "notes-go").len(), 1);
        assert!(
            block_on(store.get(&item("notes-go")))
                .unwrap()
                .unwrap()
                .item
                .needs_person
        );
    }

    #[test]
    fn an_answer_too_long_for_a_question_settles_nothing() {
        let store = stocked();
        sent_from_store(&store, "idle-tickets");
        asked_about(&store, "idle-tickets");
        say(&store, 20, "store", "Both.");
        take(&store, 21);

        let long = Settling {
            told: prose(&"word ".repeat(1_200)),
            ..both("idle-tickets")
        };
        let refused = answer(&store, 22, "store", "Done.", Some(&long));

        assert!(matches!(
            refused,
            Err(AnswerInChatError::NotSettled(
                SettleInChatError::TooLongToAnswer(_)
            ))
        ));
        assert_eq!(thread(&store, "store").asked.len(), 1);
    }

    #[test]
    fn contention_and_an_unavailable_store_settle_nothing() {
        let store = stocked();
        given_back(&store, "notes-go");
        say(&store, 20, "notes-go", "Go on.");
        let settle = || {
            block_on(
                SettleInChat {
                    store: &store,
                    clock: &at(21),
                }
                .run(
                    &plume("heron"),
                    &project(),
                    &work("notes-go"),
                    &wait_for_the_fix("notes-go"),
                ),
            )
        };

        store.lose_next_updates(3);
        assert!(matches!(settle(), Err(SettleInChatError::Contended)));
        store.set_unavailable(true);
        assert!(matches!(settle(), Err(SettleInChatError::Unavailable(_))));
        store.set_unavailable(false);
        assert!(
            block_on(store.get(&item("notes-go")))
                .unwrap()
                .unwrap()
                .item
                .needs_person
        );
    }
}
