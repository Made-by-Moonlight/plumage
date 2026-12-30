#[cfg(test)]
mod chat_ideas {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AcceptChatProposal, AcceptChatProposalError, AcceptedChatProposal, AnswerInChat,
        AnswerInChatError, ChatStore, DiscardChatProposal, DiscardChatProposalError, GetItem,
        IdeasWrite, ItemStore, ReadProject, ReadWorkBrief, SayInProject, TakeWork, WorkBrief,
    };
    use plumage_backend_domain::{
        Assignee, ChatProposed, DefaultChecks, Lease, Listing, ProposeError,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        ChatFiling, ChatProposal, DecisionId, DraftItem, FeatureItemState, ItemName, Line, Outcome,
        PlumeName, Project, ProjectId, ProposalId, Prose, RepoName, Ruling, Title, UnixMillis,
        Work, WorkId, WorkState,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn designer(plume: PlumeName) -> Assignee {
        Assignee {
            plume,
            repos: std::collections::BTreeSet::new(),
            tags: std::collections::BTreeSet::new(),
            explains_questions: false,
            craft: None,
        }
    }
    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn work() -> WorkId {
        WorkId::parse("tokens").unwrap()
    }

    fn wren() -> PlumeName {
        PlumeName::parse("wren").unwrap()
    }

    fn ethan() -> PlumeName {
        PlumeName::parse("ethan").unwrap()
    }

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn clock(at: i64) -> FixedClock {
        FixedClock::at(UnixMillis::new(at))
    }

    fn proposal_id(number: u32) -> ProposalId {
        ProposalId::of(&work(), number)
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
            id: work(),
            project: project(),
            label: Title::parse("Tokens").unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }))
        .unwrap();
        store
    }

    fn ruling() -> Ruling {
        Ruling {
            decided: Line::parse("Tokens live a day").unwrap(),
            why: Prose::parse("It limits a leak to a day.").unwrap(),
            considered: vec![Line::parse("Hourly").unwrap()],
        }
    }

    fn draft(raw: &str, needs: &[&str]) -> DraftItem {
        DraftItem {
            name: name(raw),
            title: Title::parse("Rotate tokens").unwrap(),
            decision: DecisionId::of(&work(), 1),
            tags: BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
            why: None,
            repo: Some(RepoName::parse("plumage").unwrap()),
            checks: Vec::new(),
            paths: Vec::new(),
            out_of_scope: Vec::new(),
            judge: Vec::new(),
            reads: BTreeSet::new(),
            needs: needs.iter().map(|raw| name(raw)).collect(),
            issues: BTreeSet::new(),
            priority: false,
        }
    }

    fn answer_proposing(
        store: &InMemoryItemStore,
        at: i64,
        proposed: &ChatProposed,
    ) -> Result<(), AnswerInChatError> {
        block_on(
            SayInProject {
                store,
                clock: &clock(at),
            }
            .run(
                &project(),
                Some(&work()),
                &ethan(),
                &Prose::parse("Rotate daily?").unwrap(),
                Vec::new(),
            ),
        )
        .unwrap();
        block_on(
            TakeWork {
                store,
                clock: &clock(at + 1),
                lease: &LEASE,
            }
            .run(&designer(wren())),
        )
        .unwrap()
        .unwrap();
        block_on(
            AnswerInChat {
                store,
                clock: &clock(at + 2),
            }
            .run(
                &wren(),
                &project(),
                &work(),
                &Prose::parse("Yes, a day.").unwrap(),
                None,
                Some(proposed),
            ),
        )
        .map(|_| ())
    }

    fn proposed(drafts: Vec<DraftItem>) -> ChatProposed {
        ChatProposed {
            ruling: Some(ruling()),
            drafts,
        }
    }

    fn accept(
        store: &InMemoryItemStore,
        id: &ProposalId,
    ) -> Result<AcceptedChatProposal, AcceptChatProposalError> {
        block_on(
            AcceptChatProposal {
                store,
                clock: &clock(50),
                default_checks: &DefaultChecks::default(),
            }
            .run(&project(), id, &ethan()),
        )
    }

    fn discard(
        store: &InMemoryItemStore,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<(), DiscardChatProposalError> {
        block_on(
            DiscardChatProposal {
                store,
                clock: &clock(60),
            }
            .run(project, id, by),
        )
    }

    fn brief(store: &InMemoryItemStore) -> WorkBrief {
        block_on(ReadWorkBrief { store }.run(&project(), &work())).unwrap()
    }

    #[test]
    fn an_answer_keeps_what_it_proposes_until_a_person_decides() {
        let store = stocked();
        answer_proposing(&store, 5, &proposed(vec![draft("rotate", &[])])).unwrap();
        let view = block_on(
            ReadProject {
                store: &store,
                clock: &clock(9),
            }
            .run(&project(), None, false),
        )
        .unwrap();
        assert_eq!(view.ideas.len(), 1);
        let kept = &view.ideas[0].proposals[0];
        assert_eq!(kept.id, proposal_id(1));
        assert_eq!(kept.by, wren());
        assert_eq!(kept.handled, None);
        assert_eq!(kept.drafts[0].decision.to_string(), "tokens-d1");
        assert_eq!(view.ideas[0].decisions.len(), 0);
        assert_eq!(block_on(store.list()).unwrap().len(), 0);
        assert_eq!(brief(&store).decisions.len(), 0);
    }

    #[test]
    fn an_answer_that_proposes_nothing_keeps_nothing() {
        let store = stocked();
        let nothing = ChatProposed {
            ruling: None,
            drafts: Vec::new(),
        };
        answer_proposing(&store, 5, &nothing).unwrap();
        assert_eq!(block_on(store.work_ideas(&project())).unwrap().len(), 0);
    }

    #[test]
    fn an_answer_with_a_bad_proposal_is_refused_whole() {
        let store = stocked();
        let ghost = ChatProposed {
            ruling: None,
            drafts: vec![draft("rotate", &[])],
        };
        let refused = answer_proposing(&store, 5, &ghost);
        assert!(matches!(
            refused,
            Err(AnswerInChatError::BadProposal(
                ProposeError::UnknownDecision(_)
            ))
        ));
        assert!(
            block_on(store.chat_messages(&project(), Some(&work())))
                .unwrap()
                .iter()
                .all(|message| message.by != wren())
        );
    }

    #[test]
    fn an_answer_that_files_and_proposes_badly_leaves_the_unfiled_work_as_it_was() {
        let store = stocked();
        let unfiled = block_on(
            SayInProject {
                store: &store,
                clock: &clock(5),
            }
            .run(
                &project(),
                None,
                &ethan(),
                &Prose::parse("Rotate daily?").unwrap(),
                Vec::new(),
            ),
        )
        .unwrap()
        .work;
        block_on(
            TakeWork {
                store: &store,
                clock: &clock(6),
                lease: &LEASE,
            }
            .run(&designer(wren())),
        )
        .unwrap()
        .unwrap();
        let ghost = ChatProposed {
            ruling: None,
            drafts: vec![draft("rotate", &[])],
        };
        let answer = |filing: &ChatFiling| {
            block_on(
                AnswerInChat {
                    store: &store,
                    clock: &clock(7),
                }
                .run(
                    &wren(),
                    &project(),
                    &unfiled,
                    &Prose::parse("Yes.").unwrap(),
                    Some(filing),
                    Some(&ghost),
                ),
            )
        };
        let new = ChatFiling::New(Title::parse("Dark mode").unwrap());
        assert!(matches!(
            answer(&new),
            Err(AnswerInChatError::BadProposal(
                ProposeError::UnknownDecision(_)
            ))
        ));
        let ids: Vec<WorkId> = block_on(store.project_work(&project()))
            .unwrap()
            .into_iter()
            .map(|found| found.id)
            .collect();
        assert_eq!(ids, vec![work(), unfiled.clone()]);
        assert_eq!(
            block_on(store.chat_messages(&project(), Some(&unfiled)))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn an_item_reads_the_decision_of_the_project_that_sent_it_when_two_share_a_work_id() {
        let store = stocked();
        let earlier = ProjectId::parse("aardvark").unwrap();
        block_on(store.add_project(&Project {
            id: earlier.clone(),
            title: Title::parse("Aardvark").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        }))
        .unwrap();
        block_on(store.add_work(&Work {
            id: work(),
            project: earlier.clone(),
            label: Title::parse("Tokens").unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }))
        .unwrap();
        let other_ruling = Ruling {
            decided: Line::parse("Tokens never expire").unwrap(),
            why: Prose::parse("Simplicity.").unwrap(),
            considered: Vec::new(),
        };
        block_on(store.write_ideas(
            &earlier,
            &work(),
            &IdeasWrite::Propose(ChatProposal {
                id: proposal_id(1),
                by: wren(),
                at: UnixMillis::new(4),
                ruling: Some(other_ruling.clone()),
                drafts: Vec::new(),
                handled: None,
            }),
            &[],
        ))
        .unwrap();
        block_on(
            AcceptChatProposal {
                store: &store,
                clock: &clock(8),
                default_checks: &DefaultChecks::default(),
            }
            .run(&earlier, &proposal_id(1), &ethan()),
        )
        .unwrap();
        answer_proposing(&store, 10, &proposed(vec![draft("rotate", &[])])).unwrap();
        accept(&store, &proposal_id(1)).unwrap();
        let seen = block_on(
            GetItem {
                store: &store,
                clock: &clock(70),
            }
            .run(&name("rotate")),
        )
        .unwrap();
        assert_eq!(seen.decision.unwrap().ruling().decided, ruling().decided);
        assert_ne!(ruling().decided, other_ruling.decided);
    }

    #[test]
    fn accepting_records_the_decision_and_puts_the_drafts_on_the_board_linked_to_it() {
        let store = stocked();
        let drafts = vec![draft("rotate", &[]), draft("expire", &["rotate"])];
        answer_proposing(&store, 5, &proposed(drafts)).unwrap();
        let accepted = accept(&store, &proposal_id(1)).unwrap();
        let decision = accepted.decision.unwrap();
        assert_eq!(decision.id.to_string(), "tokens-d1");
        assert_eq!(decision.first.by, ethan());
        assert_eq!(accepted.items, vec![name("rotate"), name("expire")]);
        let listed = block_on(store.list()).unwrap();
        assert_eq!(listed.len(), 2);
        assert!(
            listed
                .iter()
                .all(|stored| stored.item.links.decided_in.as_ref() == Some(&decision.id))
        );
        let seen = block_on(
            GetItem {
                store: &store,
                clock: &clock(70),
            }
            .run(&name("rotate")),
        )
        .unwrap();
        assert_eq!(seen.decision.unwrap().ruling().decided, ruling().decided);
        let brief = brief(&store);
        assert_eq!(brief.decisions.len(), 1);
        let featured: Vec<(&str, FeatureItemState)> = brief
            .items
            .iter()
            .map(|item| (item.name.as_str(), item.state))
            .collect();
        assert_eq!(
            featured,
            [
                ("rotate", FeatureItemState::Open),
                ("expire", FeatureItemState::Open)
            ]
        );
    }

    #[test]
    fn accepting_twice_changes_nothing_and_someone_else_finds_it_handled() {
        let store = stocked();
        answer_proposing(&store, 5, &proposed(vec![draft("rotate", &[])])).unwrap();
        accept(&store, &proposal_id(1)).unwrap();
        let again = accept(&store, &proposal_id(1)).unwrap();
        assert_eq!((again.decision, again.items), (None, Vec::new()));
        assert_eq!(block_on(store.list()).unwrap().len(), 1);
        let other = block_on(
            AcceptChatProposal {
                store: &store,
                clock: &clock(51),
                default_checks: &DefaultChecks::default(),
            }
            .run(&project(), &proposal_id(1), &wren()),
        );
        assert!(matches!(
            other,
            Err(AcceptChatProposalError::AlreadyHandled { accepted: true, .. })
        ));
    }

    #[test]
    fn a_draft_that_cannot_go_on_the_board_takes_the_whole_proposal_with_it() {
        let store = stocked();
        answer_proposing(
            &store,
            5,
            &proposed(vec![draft("rotate", &[]), draft("expire", &[])]),
        )
        .unwrap();
        let taken = plumage_backend_domain::Item {
            name: name("expire"),
            title: Title::parse("Taken").unwrap(),
            task: plumage_backend_domain::Task::Work,
            level: plumage_kernel::ItemLevel::default(),
            priority: false,
            tags: BTreeSet::new(),
            brief: plumage_backend_domain::Brief::default(),
            links: plumage_backend_domain::Links::default(),
            added_at: UnixMillis::new(2),
            state: plumage_backend_domain::ItemState::Open,
            given_up_by: std::collections::BTreeMap::new(),
            held_back_by: std::collections::BTreeMap::new(),
            built_by: BTreeSet::new(),
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            claimed_before: false,
            listing: Listing::Listed,
            first_claimed_at: None,
            worked: Some(std::time::Duration::ZERO),
            merge_wait: None,
            suspended: None,
        };
        block_on(store.insert(&taken)).unwrap();
        assert!(matches!(
            accept(&store, &proposal_id(1)),
            Err(AcceptChatProposalError::NameTaken(found)) if found == name("expire")
        ));
        let ideas = block_on(store.work_ideas(&project())).unwrap();
        assert_eq!(ideas[0].decisions.len() + ideas[0].sent.len(), 0);
        assert_eq!(ideas[0].proposals[0].handled, None);
        assert_eq!(block_on(store.list()).unwrap().len(), 1);
    }

    #[test]
    fn a_stored_proposal_that_asks_for_the_impossible_is_refused_when_accepted() {
        let store = stocked();
        answer_proposing(&store, 5, &proposed(vec![draft("rotate", &[])])).unwrap();
        let mut bare = ChatProposal {
            id: proposal_id(2),
            by: wren(),
            at: UnixMillis::new(9),
            ruling: None,
            drafts: vec![draft("lonely", &["ghost"])],
            handled: None,
        };
        let write = |proposal: &ChatProposal| {
            block_on(store.write_ideas(
                &project(),
                &work(),
                &IdeasWrite::Propose(proposal.clone()),
                &[],
            ))
            .unwrap();
        };
        write(&bare);
        assert!(matches!(
            accept(&store, &proposal_id(2)),
            Err(AcceptChatProposalError::UnknownNeed(found)) if found == name("ghost")
        ));
        bare.id = proposal_id(3);
        bare.drafts = vec![DraftItem {
            repo: None,
            ..draft("repoless", &[])
        }];
        write(&bare);
        assert!(matches!(
            accept(&store, &proposal_id(3)),
            Err(AcceptChatProposalError::NoRepo(found)) if found == name("repoless")
        ));
    }

    #[test]
    fn accepting_names_what_is_missing_or_unavailable() {
        let store = stocked();
        assert!(matches!(
            accept(&store, &proposal_id(1)),
            Err(AcceptChatProposalError::NotFound)
        ));
        let elsewhere = block_on(
            AcceptChatProposal {
                store: &store,
                clock: &clock(50),
                default_checks: &DefaultChecks::default(),
            }
            .run(
                &ProjectId::parse("other").unwrap(),
                &proposal_id(1),
                &ethan(),
            ),
        );
        assert!(matches!(
            elsewhere,
            Err(AcceptChatProposalError::UnknownProject)
        ));
        let unfound = ProposalId::of(&WorkId::parse("nowhere").unwrap(), 1);
        assert!(matches!(
            accept(&store, &unfound),
            Err(AcceptChatProposalError::UnknownWork)
        ));
        answer_proposing(&store, 5, &proposed(vec![draft("rotate", &[])])).unwrap();
        store.lose_next_updates(10);
        assert!(matches!(
            accept(&store, &proposal_id(1)),
            Err(AcceptChatProposalError::Contended)
        ));
        store.lose_next_updates(0);
        store.set_unavailable(true);
        assert!(matches!(
            accept(&store, &proposal_id(1)),
            Err(AcceptChatProposalError::Unavailable(_))
        ));
    }

    #[test]
    fn discarding_puts_a_proposal_aside_once_and_leaves_the_board_alone() {
        let store = stocked();
        answer_proposing(&store, 5, &proposed(vec![draft("rotate", &[])])).unwrap();
        discard(&store, &project(), &proposal_id(1), &ethan()).unwrap();
        discard(&store, &project(), &proposal_id(1), &ethan()).unwrap();
        assert_eq!(block_on(store.list()).unwrap().len(), 0);
        let ideas = block_on(store.work_ideas(&project())).unwrap();
        let handled = ideas[0].proposals[0].handled.clone().unwrap();
        assert_eq!((handled.by, handled.accepted), (ethan(), false));
        assert!(matches!(
            discard(&store, &project(), &proposal_id(1), &wren()),
            Err(DiscardChatProposalError::AlreadyHandled {
                accepted: false,
                ..
            })
        ));
        assert!(matches!(
            accept(&store, &proposal_id(1)),
            Err(AcceptChatProposalError::AlreadyHandled { .. })
        ));
    }

    #[test]
    fn discarding_names_what_is_missing_or_unavailable() {
        let store = stocked();
        assert!(matches!(
            discard(&store, &project(), &proposal_id(1), &ethan()),
            Err(DiscardChatProposalError::NotFound)
        ));
        assert!(matches!(
            discard(
                &store,
                &ProjectId::parse("other").unwrap(),
                &proposal_id(1),
                &ethan()
            ),
            Err(DiscardChatProposalError::UnknownProject)
        ));
        let unfound = ProposalId::of(&WorkId::parse("nowhere").unwrap(), 1);
        assert!(matches!(
            discard(&store, &project(), &unfound, &ethan()),
            Err(DiscardChatProposalError::UnknownWork)
        ));
        answer_proposing(&store, 5, &proposed(vec![draft("rotate", &[])])).unwrap();
        store.lose_next_updates(10);
        assert!(matches!(
            discard(&store, &project(), &proposal_id(1), &ethan()),
            Err(DiscardChatProposalError::Contended)
        ));
        store.lose_next_updates(0);
        store.set_unavailable(true);
        assert!(matches!(
            discard(&store, &project(), &proposal_id(1), &ethan()),
            Err(DiscardChatProposalError::Unavailable(_))
        ));
    }
}
