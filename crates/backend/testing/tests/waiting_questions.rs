#[cfg(test)]
mod waiting_questions {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;

    use plumage_backend_app::{
        AddItem, ArchiveWork, ArchiveWorkError, AskQuestion, ChatStore, ClaimItem, IdeasWrite,
        ListProjects, NewItem, OpenWork, ReadProject, SayInProject, SayInProjectError,
    };
    use plumage_backend_domain::{Asking, Brief, DefaultChecks, Lease, Links, Task};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        ChatProposal, Choice, Choices, DecisionId, DraftItem, Handled, ItemLevel, ItemName, Line,
        Outcome, PlumeName, Project, ProjectId, ProposalId, Prose, QuestionText, RepoName, Ruling,
        SentItem, Statement, Title, UnixMillis, Work, WorkId, WorkState,
    };

    fn clock() -> FixedClock {
        FixedClock::at(UnixMillis::new(10))
    }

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

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn stocked() -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        block_on(store.add_project(&Project {
            id: project(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        }))
        .unwrap();
        for (raw, state) in [("store", WorkState::Open), ("old", WorkState::Done)] {
            block_on(store.add_work(&Work {
                id: work(raw),
                project: project(),
                label: Title::parse(raw).unwrap(),
                state,
                waiting: None,
                archived: false,
                awaited: None,
            }))
            .unwrap();
        }
        store
    }

    fn draft(raw: &str) -> DraftItem {
        DraftItem {
            name: item(raw),
            title: Title::parse("Rotate tokens").unwrap(),
            decision: DecisionId::of(&work("store"), 1),
            tags: BTreeSet::new(),
            outcome: Outcome::parse("No token lives longer than a day.").unwrap(),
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

    fn sent_from(store: &InMemoryItemStore, from: &str, raw: &str) {
        let proposal = ProposalId::of(&work(from), 1);
        block_on(store.write_ideas(
            &project(),
            &work(from),
            &IdeasWrite::Propose(ChatProposal {
                id: proposal.clone(),
                by: plume("heron"),
                at: UnixMillis::new(2),
                ruling: Some(Ruling {
                    decided: Line::parse("Tokens rotate daily").unwrap(),
                    why: Prose::parse("Simplicity.").unwrap(),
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
            &work(from),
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

    fn asked_about(store: &InMemoryItemStore, raw: &str, text: &str, at: i64) {
        let clock = FixedClock::at(UnixMillis::new(at));
        block_on(
            AddItem {
                store,
                clock: &clock,
                default_checks: &DefaultChecks::default(),
            }
            .run(NewItem {
                name: item(raw),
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
            }),
        )
        .unwrap();
        block_on(
            ClaimItem {
                store,
                clock: &clock,
                lease: LEASE,
            }
            .run(&item(raw), &plume("wren")),
        )
        .unwrap();
        block_on(
            AskQuestion {
                store,
                clock: &clock,
            }
            .run(
                &item(raw),
                &plume("wren"),
                &Asking {
                    statement: Statement {
                        question: QuestionText::parse(text).unwrap(),
                        why_it_matters: Prose::parse("Every token needs it.").unwrap(),
                        facts: Prose::parse("Both are used today.").unwrap(),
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
            ),
        )
        .unwrap();
    }

    fn thread(store: &InMemoryItemStore, id: &str) -> OpenWork {
        block_on(
            ReadProject {
                store,
                clock: &clock(),
            }
            .run(&project(), None, false),
        )
        .unwrap()
        .open
        .into_iter()
        .find(|open| open.work.id == work(id))
        .unwrap_or_else(|| panic!("no thread {id}"))
    }

    fn waiting_in_all(store: &InMemoryItemStore) -> usize {
        block_on(
            ListProjects {
                store,
                clock: &clock(),
            }
            .run(false),
        )
        .unwrap()
        .projects
        .iter()
        .flat_map(|listed| &listed.open)
        .map(|open| open.asked.len())
        .sum()
    }

    fn reply(
        store: &InMemoryItemStore,
        on: &str,
        text: &str,
    ) -> Result<plumage_kernel::ChatMessage, SayInProjectError> {
        block_on(
            SayInProject {
                store,
                clock: &clock(),
            }
            .run(
                &project(),
                Some(&work(on)),
                &plume("ana"),
                &Prose::parse(text).unwrap(),
                Vec::new(),
            ),
        )
    }

    #[test]
    fn a_question_on_an_item_a_thread_sent_shows_in_that_thread() {
        let store = stocked();
        sent_from(&store, "store", "rotate");
        asked_about(&store, "rotate", "Daily or hourly?", 10);

        let shown = thread(&store, "store");

        assert_eq!(shown.asked.len(), 1);
        assert_eq!(
            shown.asked[0].question.statement().question.as_str(),
            "Daily or hourly?"
        );
        assert_eq!(waiting_in_all(&store), 1);
    }

    #[test]
    fn a_question_on_an_item_no_thread_sent_shows_in_the_work_for_other_questions() {
        let store = stocked();
        asked_about(&store, "stray", "Which branch holds the fix?", 10);

        let shown = thread(&store, "other-questions");

        assert_eq!(shown.asked.len(), 1);
        assert_eq!(shown.work.label.as_str(), "Other questions");
        assert_eq!(waiting_in_all(&store), 1);
        assert!(
            thread_ids(&store).contains(&"other-questions".to_owned()),
            "the work for other questions is listed beside the rest"
        );
    }

    fn thread_ids(store: &InMemoryItemStore) -> Vec<String> {
        block_on(
            ReadProject {
                store,
                clock: &clock(),
            }
            .run(&project(), None, false),
        )
        .unwrap()
        .open
        .iter()
        .map(|open| open.work.id.to_string())
        .collect()
    }

    #[test]
    fn work_for_other_questions_is_left_out_while_it_has_nothing_to_show() {
        let store = stocked();

        assert_eq!(thread_ids(&store), ["store"]);
    }

    #[test]
    fn a_question_on_an_item_of_work_that_is_done_lands_with_the_other_questions() {
        let store = stocked();
        sent_from(&store, "old", "rotate");
        asked_about(&store, "rotate", "Daily or hourly?", 10);

        assert_eq!(thread(&store, "other-questions").asked.len(), 1);
        assert_eq!(waiting_in_all(&store), 1);
    }

    #[test]
    fn a_reply_in_the_thread_answers_nothing_and_waits_for_the_designer() {
        let store = stocked();
        sent_from(&store, "store", "rotate");
        asked_about(&store, "rotate", "Daily or hourly?", 10);

        reply(&store, "store", "Daily, please.").unwrap();

        let shown = thread(&store, "store");
        assert_eq!(shown.asked.len(), 1);
        assert!(shown.work.awaited.is_some());
        assert_eq!(waiting_in_all(&store), 1);
    }

    #[test]
    fn a_reply_in_the_work_for_other_questions_answers_none_of_them() {
        let store = stocked();
        asked_about(&store, "stray", "Which branch holds the fix?", 10);
        asked_about(&store, "loose", "Is a footer wanted?", 20);

        reply(&store, "other-questions", "The release branch.").unwrap();

        assert_eq!(thread(&store, "other-questions").asked.len(), 2);
        assert_eq!(waiting_in_all(&store), 2);
    }

    #[test]
    fn questions_are_found_even_when_no_project_was_started() {
        let store = InMemoryItemStore::new();
        asked_about(&store, "stray", "Which branch holds the fix?", 10);

        let listed = block_on(
            ListProjects {
                store: &store,
                clock: &clock(),
            }
            .run(false),
        )
        .unwrap();

        assert_eq!(listed.projects.len(), 1);
        assert_eq!(listed.projects[0].open.len(), 1);
        assert_eq!(listed.projects[0].open[0].asked.len(), 1);
    }

    #[test]
    fn the_work_for_other_questions_cannot_be_archived() {
        let store = stocked();
        asked_about(&store, "stray", "Which branch holds the fix?", 10);
        thread(&store, "other-questions");

        let archived = block_on(ArchiveWork { store: &store }.run(
            &project(),
            &[work("other-questions")],
            true,
        ));

        assert!(matches!(archived, Err(ArchiveWorkError::UnknownWork)));
        assert!(!thread(&store, "other-questions").work.archived);
    }
}
