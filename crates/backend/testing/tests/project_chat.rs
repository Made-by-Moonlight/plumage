#[cfg(test)]
mod project_chat {
    use std::collections::BTreeSet;

    use futures_executor::block_on;
    use std::time::Duration;

    use plumage_backend_app::{
        AddItem, ArchiveWork, ArchiveWorkError, Archived, BrainStore, ChatStore, ClaimItem,
        IdeasWrite, ListProjects, ListProjectsError, NewItem, ReadProject, ReadProjectError,
        RemoveProject, RemoveProjectError, RemoveWork, ReportChecks, RestoreWork, RestoreWorkError,
        SayInProject, SayInProjectError, StartProject, StartProjectError, Submission, SubmitItem,
        WriteBrainError,
    };
    use plumage_backend_domain::{Brief, CheckRuns, DefaultChecks, EntryKind, Lease, Links, Task};
    use plumage_backend_testing::{FixedClock, InMemoryBrainStore, InMemoryItemStore};
    use plumage_kernel::{
        ChatImage, ChatMessage, ChatProposal, CommitId, Decision, DecisionId, EntryName, Handled,
        ItemLevel, ItemName, Line, Outcome, PlumeName, Project, ProjectId, ProposalId, Prose,
        QuestionId, Recorded, RepoName, Ruling, Title, UnixMillis, Work, WorkId, WorkState,
    };

    fn clock() -> FixedClock {
        FixedClock::at(UnixMillis::new(10))
    }

    fn project(raw: &str) -> ProjectId {
        ProjectId::parse(raw).unwrap()
    }

    fn work_id(raw: &str) -> WorkId {
        WorkId::parse(raw).unwrap()
    }

    fn plume() -> PlumeName {
        PlumeName::parse("wren").unwrap()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn commit(digit: &str) -> CommitId {
        CommitId::parse(&digit.repeat(40)).unwrap()
    }

    fn merge(store: &InMemoryItemStore, raw: &str, repo: &str, digit: &str, at: i64) {
        let clock = FixedClock::at(UnixMillis::new(at));
        let item = ItemName::parse(raw).unwrap();
        block_on(
            AddItem {
                store,
                clock: &clock,
                default_checks: &DefaultChecks::default(),
            }
            .run(NewItem {
                name: item.clone(),
                title: Title::parse("A piece of work").unwrap(),
                task: Task::Work,
                level: ItemLevel::Standard,
                tags: BTreeSet::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("It works.").unwrap()),
                    repo: Some(RepoName::parse(repo).unwrap()),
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
            .run(&item, &plume()),
        )
        .unwrap();
        let submission = Submission {
            summary: prose("Done."),
            final_commit: Some(commit(digit)),
            verdict: None,
            results: None,
        };
        block_on(
            SubmitItem {
                store,
                clock: &clock,
            }
            .run(&item, &plume(), &submission),
        )
        .unwrap();
        block_on(
            ReportChecks {
                store,
                clock: &clock,
            }
            .run(
                &item,
                &plume(),
                Some(&commit(digit)),
                &CheckRuns::default(),
                None,
            ),
        )
        .unwrap();
    }

    fn work(project: &ProjectId, raw: &str, state: WorkState) -> Work {
        Work {
            id: work_id(raw),
            project: project.clone(),
            label: Title::parse(raw).unwrap(),
            state,
            waiting: None,
            archived: false,
            awaited: None,
        }
    }

    fn stocked(raw: &str) -> InMemoryItemStore {
        let store = InMemoryItemStore::new();
        let id = project(raw);
        block_on(store.add_project(&Project {
            id: id.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        }))
        .unwrap();
        block_on(store.add_work(&work(&id, "store", WorkState::Open))).unwrap();
        block_on(store.add_work(&work(&id, "tui", WorkState::Done))).unwrap();
        merge(&store, "first-piece", "made-by-moonlight/plumage", "a", 5);
        merge(&store, "second-piece", "made-by-moonlight/plumage", "b", 7);
        merge(&store, "other-piece", "made-by-moonlight/wiki", "c", 9);
        store
    }

    fn say(store: &InMemoryItemStore, project: &ProjectId, work: &str, text: &str) {
        block_on(
            SayInProject {
                store,
                clock: &clock(),
            }
            .run(
                project,
                Some(&work_id(work)),
                &plume(),
                &prose(text),
                Vec::new(),
            ),
        )
        .unwrap();
    }

    fn brain() -> InMemoryBrainStore<FixedClock> {
        InMemoryBrainStore::new(clock())
    }

    fn kept_names(brain: &InMemoryBrainStore<FixedClock>) -> Vec<String> {
        block_on(brain.brain())
            .unwrap()
            .entries
            .iter()
            .map(|kept| kept.name.to_string())
            .collect()
    }

    #[test]
    fn saying_files_the_pictures_with_the_message() {
        let store = stocked("plumage");
        let id = project("plumage");
        let picture = ChatImage::parse("a.png", b"\x89PNG\r\n\x1a\n x".to_vec()).unwrap();
        let said = block_on(
            SayInProject {
                store: &store,
                clock: &clock(),
            }
            .run(
                &id,
                Some(&work_id("store")),
                &plume(),
                &prose("look"),
                vec![picture.clone()],
            ),
        )
        .unwrap();

        assert_eq!(said.images, vec![picture]);
        assert_eq!(
            block_on(store.chat_messages(&id, None)).unwrap(),
            vec![said]
        );
    }

    #[test]
    fn saying_files_the_message_under_work_the_project_has() {
        let store = stocked("plumage");
        let id = project("plumage");
        let say_in = SayInProject {
            store: &store,
            clock: &clock(),
        };

        let said = block_on(say_in.run(
            &id,
            Some(&work_id("store")),
            &plume(),
            &prose("hello"),
            Vec::new(),
        ))
        .unwrap();

        assert_eq!(said.at, UnixMillis::new(10));
        assert_eq!(
            block_on(store.chat_messages(&id, None)).unwrap(),
            vec![said]
        );
        assert!(matches!(
            block_on(say_in.run(
                &id,
                Some(&work_id("gui")),
                &plume(),
                &prose("x"),
                Vec::new()
            )),
            Err(SayInProjectError::UnknownWork)
        ));
        assert!(matches!(
            block_on(say_in.run(
                &project("other"),
                Some(&work_id("store")),
                &plume(),
                &prose("x"),
                Vec::new()
            )),
            Err(SayInProjectError::UnknownProject)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(say_in.run(
                &id,
                Some(&work_id("store")),
                &plume(),
                &prose("x"),
                Vec::new()
            )),
            Err(SayInProjectError::Unavailable(_))
        ));
    }

    #[test]
    fn reading_lists_open_work_and_filters_the_chat_by_work() {
        let store = stocked("plumage");
        let id = project("plumage");
        say(&store, &id, "store", "one");
        say(&store, &id, "tui", "two");
        say(&store, &id, "store", "three");
        let read = ReadProject {
            store: &store,
            clock: &clock(),
        };

        let whole = block_on(read.run(&id, None, false)).unwrap();
        assert_eq!(whole.open.len(), 1);
        assert_eq!(whole.open[0].work.id, work_id("store"));
        assert_eq!(whole.open[0].asked.len(), 0);
        assert_eq!(whole.messages.len(), 3);

        let done = block_on(read.run(&id, Some(&work_id("tui")), false)).unwrap();
        assert_eq!(done.messages.len(), 1);
        assert_eq!(done.messages[0].text.as_str(), "two");

        assert!(matches!(
            block_on(read.run(&id, Some(&work_id("gui")), false)),
            Err(ReadProjectError::UnknownWork)
        ));
        assert!(matches!(
            block_on(read.run(&project("other"), None, false)),
            Err(ReadProjectError::UnknownProject)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(read.run(&id, None, false)),
            Err(ReadProjectError::Unavailable(_))
        ));
    }

    #[test]
    fn removing_work_keeps_a_summary_and_drops_its_messages() {
        let store = stocked("plumage");
        let id = project("plumage");
        say(&store, &id, "store", "one");
        say(&store, &id, "tui", "two");
        let brain = brain();
        let remove = RemoveWork {
            store: &store,
            brain: &brain,
        };

        block_on(remove.run(&id, &work_id("store"))).unwrap();

        assert_eq!(kept_names(&brain), vec!["plumage-store-summary"]);
        let left: Vec<ChatMessage> = block_on(store.chat_messages(&id, None)).unwrap();
        assert_eq!(left.len(), 1);
        assert!(matches!(
            block_on(remove.run(&id, &work_id("store"))),
            Err(RemoveProjectError::UnknownWork)
        ));
        assert!(matches!(
            block_on(remove.run(&project("other"), &work_id("store"))),
            Err(RemoveProjectError::UnknownProject)
        ));
    }

    #[test]
    fn archived_work_and_its_messages_leave_the_chat_and_come_back_whole() {
        let store = stocked("plumage");
        let id = project("plumage");
        say(&store, &id, "store", "one");
        say(&store, &id, "tui", "two");
        let before = block_on(store.chat_messages(&id, None)).unwrap();
        let archive = ArchiveWork { store: &store };
        let read = ReadProject {
            store: &store,
            clock: &clock(),
        };
        let list = ListProjects {
            store: &store,
            clock: &clock(),
        };

        let archived = block_on(archive.run(&id, &[work_id("store"), work_id("tui")], false));

        assert_eq!(archived.unwrap(), Archived::Done);
        let hidden = block_on(read.run(&id, None, false)).unwrap();
        assert_eq!(hidden.open.len(), 0);
        assert_eq!(hidden.messages.len(), 0);
        let listed = block_on(list.run(false)).unwrap();
        assert_eq!(listed.projects[0].open.len(), 0);
        let asked = block_on(read.run(&id, None, true)).unwrap();
        assert_eq!(asked.open.len(), 2);
        assert!(asked.open.iter().all(|open| open.work.archived));
        assert_eq!(asked.messages, before);
        let filtered = block_on(read.run(&id, Some(&work_id("store")), false)).unwrap();
        assert_eq!(filtered.messages.len(), 1);
        assert_eq!(block_on(list.run(true)).unwrap().projects[0].open.len(), 2);

        let restore = RestoreWork { store: &store };
        block_on(restore.run(&id, &[work_id("store")])).unwrap();
        let back = block_on(read.run(&id, None, false)).unwrap();
        assert_eq!(back.open.len(), 1);
        assert_eq!(back.messages.len(), 1);
        assert_eq!(back.messages[0].text.as_str(), "one");
        block_on(restore.run(&id, &[work_id("tui")])).unwrap();
        let whole = block_on(read.run(&id, None, false)).unwrap();
        assert_eq!(whole.messages, before);
    }

    #[test]
    fn archiving_names_work_with_a_waiting_question_and_archives_it_only_anyway() {
        let store = stocked("plumage");
        let id = project("plumage");
        let asking = Work {
            waiting: Some(QuestionId::parse("store-q1").unwrap()),
            ..work(&id, "store", WorkState::Open)
        };
        block_on(store.replace_work(&asking)).unwrap();
        let archive = ArchiveWork { store: &store };
        let both = [work_id("store"), work_id("tui")];

        let told = block_on(archive.run(&id, &both, false)).unwrap();

        assert_eq!(told, Archived::Waiting(vec![work_id("store")]));
        let stored = block_on(store.project_work(&id)).unwrap();
        assert!(stored.iter().all(|work| !work.archived));
        assert_eq!(
            block_on(archive.run(&id, &both, true)).unwrap(),
            Archived::Done
        );
        let stored = block_on(store.project_work(&id)).unwrap();
        assert!(stored.iter().all(|work| work.archived));
        assert_eq!(stored[0].waiting, asking.waiting);
    }

    #[test]
    fn archiving_and_restoring_refuse_what_the_chat_lacks() {
        let store = stocked("plumage");
        let id = project("plumage");
        let archive = ArchiveWork { store: &store };
        let restore = RestoreWork { store: &store };

        assert!(matches!(
            block_on(archive.run(&id, &[work_id("store"), work_id("gui")], false)),
            Err(ArchiveWorkError::UnknownWork)
        ));
        assert!(matches!(
            block_on(archive.run(&project("other"), &[work_id("store")], false)),
            Err(ArchiveWorkError::UnknownProject)
        ));
        assert!(matches!(
            block_on(restore.run(&id, &[work_id("gui")])),
            Err(RestoreWorkError::UnknownWork)
        ));
        assert!(matches!(
            block_on(restore.run(&project("other"), &[work_id("store")])),
            Err(RestoreWorkError::UnknownProject)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(archive.run(&id, &[work_id("store")], false)),
            Err(ArchiveWorkError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(restore.run(&id, &[work_id("store")])),
            Err(RestoreWorkError::Unavailable(_))
        ));
    }

    #[test]
    fn saying_in_archived_work_is_refused_until_it_is_back() {
        let store = stocked("plumage");
        let id = project("plumage");
        block_on(ArchiveWork { store: &store }.run(&id, &[work_id("store")], false)).unwrap();
        let say_in = SayInProject {
            store: &store,
            clock: &clock(),
        };

        assert!(matches!(
            block_on(say_in.run(
                &id,
                Some(&work_id("store")),
                &plume(),
                &prose("x"),
                Vec::new()
            )),
            Err(SayInProjectError::Archived)
        ));
        block_on(RestoreWork { store: &store }.run(&id, &[work_id("store")])).unwrap();
        block_on(say_in.run(
            &id,
            Some(&work_id("store")),
            &plume(),
            &prose("x"),
            Vec::new(),
        ))
        .unwrap();
    }

    fn decide(store: &InMemoryItemStore, work: &str, why: &str) {
        let work = work_id(work);
        let ruling = Ruling {
            decided: Line::parse("Chat by project").unwrap(),
            why: prose(why),
            considered: Vec::new(),
        };
        let proposal = ProposalId::of(&work, 1);
        let at = UnixMillis::new(10);
        block_on(store.write_ideas(
            &project("plumage"),
            &work,
            &IdeasWrite::Propose(ChatProposal {
                id: proposal.clone(),
                by: plume(),
                at,
                ruling: Some(ruling.clone()),
                drafts: Vec::new(),
                handled: None,
            }),
            &[],
        ))
        .unwrap();
        let handled = Handled {
            by: plume(),
            at,
            accepted: true,
        };
        let decision = Decision {
            id: DecisionId::of(&work, 1),
            answers: None,
            first: Recorded {
                by: plume(),
                at,
                ruling,
            },
            edits: Vec::new(),
        };
        block_on(store.write_ideas(
            &project("plumage"),
            &work,
            &IdeasWrite::Accept {
                proposal,
                decision: Some(decision),
                sent: Vec::new(),
                handled,
            },
            &[],
        ))
        .unwrap();
    }

    #[test]
    fn removing_a_project_keeps_its_decisions_and_a_summary() {
        let store = stocked("plumage");
        let id = project("plumage");
        say(&store, &id, "store", "one");
        decide(&store, "store", "One chat is easier to follow.");
        let brain = brain();

        block_on(
            RemoveProject {
                store: &store,
                brain: &brain,
            }
            .run(&id),
        )
        .unwrap();

        assert_eq!(kept_names(&brain), vec!["plumage-summary", "store-d1"]);
        let kept = block_on(brain.brain()).unwrap();
        let decision = kept.entries[1].entry.as_ref().unwrap();
        assert_eq!(decision.kind, EntryKind::Decision);
        assert!(decision.text.as_str().contains("One chat is easier"));
        assert_eq!(block_on(store.projects()).unwrap(), Vec::new());
        assert_eq!(
            block_on(store.chat_messages(&id, None)).unwrap(),
            Vec::new()
        );
    }

    #[test]
    fn removing_work_keeps_its_decisions_and_a_summary() {
        let store = stocked("plumage");
        let id = project("plumage");
        decide(&store, "store", "One chat is easier to follow.");
        let brain = brain();

        block_on(
            RemoveWork {
                store: &store,
                brain: &brain,
            }
            .run(&id, &work_id("store")),
        )
        .unwrap();

        assert_eq!(
            kept_names(&brain),
            vec!["plumage-store-summary", "store-d1"]
        );
    }

    #[test]
    fn a_project_without_a_decision_keeps_only_its_summary() {
        let store = stocked("plumage");
        let brain = brain();

        block_on(
            RemoveProject {
                store: &store,
                brain: &brain,
            }
            .run(&project("plumage")),
        )
        .unwrap();

        assert_eq!(kept_names(&brain), vec!["plumage-summary"]);
    }

    #[test]
    fn what_the_brain_refuses_leaves_the_project_in_place() {
        let store = stocked("plumage");
        decide(&store, "store", &"Long reasons. ".repeat(60));
        let brain = brain();
        let remove = RemoveProject {
            store: &store,
            brain: &brain,
        };

        assert!(matches!(
            block_on(remove.run(&project("plumage"))),
            Err(RemoveProjectError::Brain(WriteBrainError::TooLong { .. }))
        ));
        assert_eq!(block_on(store.projects()).unwrap().len(), 1);
    }

    #[test]
    fn what_cannot_be_named_or_worded_is_refused() {
        let long = "a".repeat(63);
        let store = stocked(&long);
        let brain = brain();
        assert!(matches!(
            block_on(
                RemoveProject {
                    store: &store,
                    brain: &brain,
                }
                .run(&project(&long))
            ),
            Err(RemoveProjectError::Unnameable(_))
        ));

        let store = stocked("plumage");
        decide(&store, "store", &"w".repeat(9_999));
        assert!(matches!(
            block_on(
                RemoveProject {
                    store: &store,
                    brain: &brain,
                }
                .run(&project("plumage"))
            ),
            Err(RemoveProjectError::Unwordable(_))
        ));
    }

    #[test]
    fn removing_names_a_missing_project_and_an_unavailable_store() {
        let store = stocked("plumage");
        let brain = brain();
        let remove = RemoveProject {
            store: &store,
            brain: &brain,
        };

        assert!(matches!(
            block_on(remove.run(&project("other"))),
            Err(RemoveProjectError::UnknownProject)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(remove.run(&project("plumage"))),
            Err(RemoveProjectError::Unavailable(_))
        ));
    }

    #[test]
    fn a_project_names_its_summary_after_itself() {
        assert_eq!(
            EntryName::parse("plumage-summary").unwrap().as_str(),
            "plumage-summary"
        );
    }

    #[test]
    fn what_a_removal_keeps_is_filed_under_the_first_repo_and_its_latest_merged_commit() {
        let store = stocked("plumage");
        let brain = brain();

        block_on(
            RemoveProject {
                store: &store,
                brain: &brain,
            }
            .run(&project("plumage")),
        )
        .unwrap();

        let kept = block_on(brain.brain()).unwrap();
        let summary = kept.entries[0].entry.as_ref().unwrap();
        assert_eq!(
            summary.repos,
            vec![RepoName::parse("made-by-moonlight/plumage").unwrap()]
        );
        assert_eq!(summary.confirmed_by, Some(commit("b")));
    }

    #[test]
    fn a_removal_with_no_repo_on_the_board_still_removes_and_keeps_what_it_keeps_with_no_repo() {
        let store = InMemoryItemStore::new();
        let id = project("plumage");
        block_on(store.add_project(&Project {
            id: id.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        }))
        .unwrap();
        block_on(store.add_work(&work(&id, "store", WorkState::Open))).unwrap();
        decide(&store, "store", "One chat is easier to follow.");
        let brain = brain();

        block_on(
            RemoveProject {
                store: &store,
                brain: &brain,
            }
            .run(&id),
        )
        .unwrap();

        let kept = block_on(brain.brain()).unwrap();
        assert_eq!(kept.entries.len(), 2);
        for kept in &kept.entries {
            let entry = kept.entry.as_ref().unwrap();
            assert_eq!(entry.repos, Vec::new());
            assert_eq!(entry.confirmed_by, None);
        }
        assert_eq!(block_on(store.projects()).unwrap().len(), 0);
    }

    #[test]
    fn a_removal_with_a_repo_but_no_merged_commit_keeps_what_it_keeps_unconfirmed() {
        let store = InMemoryItemStore::new();
        let id = project("plumage");
        block_on(store.add_project(&Project {
            id: id.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
            suspended: None,
        }))
        .unwrap();
        block_on(
            AddItem {
                store: &store,
                clock: &clock(),
                default_checks: &DefaultChecks::default(),
            }
            .run(NewItem {
                name: ItemName::parse("first-piece").unwrap(),
                title: Title::parse("A piece of work").unwrap(),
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
        let brain = brain();

        block_on(
            RemoveProject {
                store: &store,
                brain: &brain,
            }
            .run(&id),
        )
        .unwrap();

        let kept = block_on(brain.brain()).unwrap();
        let summary = kept.entries[0].entry.as_ref().unwrap();
        assert_eq!(
            summary.repos,
            vec![RepoName::parse("made-by-moonlight/plumage").unwrap()]
        );
        assert_eq!(summary.confirmed_by, None);
        assert_eq!(block_on(store.projects()).unwrap().len(), 0);
    }

    #[test]
    fn listing_shows_each_project_with_its_open_work() {
        let store = stocked("plumage");
        let list = ListProjects {
            store: &store,
            clock: &clock(),
        };

        let listed = block_on(list.run(false)).unwrap();

        assert_eq!(listed.projects.len(), 1);
        assert_eq!(listed.projects[0].project.id, project("plumage"));
        assert_eq!(listed.projects[0].open.len(), 1);
        assert_eq!(listed.projects[0].open[0].work.id, work_id("store"));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(list.run(false)),
            Err(ListProjectsError::Unavailable(_))
        ));
    }

    #[test]
    fn starting_names_the_project_from_its_title_and_numbers_a_taken_name() {
        let store = InMemoryItemStore::new();
        let start = StartProject {
            store: &store,
            clock: &clock(),
        };
        let title = Title::parse("Chat by Project").unwrap();

        let first = block_on(start.run(&title)).unwrap();
        let second = block_on(start.run(&title)).unwrap();

        assert_eq!(first.id, project("chat-by-project"));
        assert_eq!(second.id, project("chat-by-project-2"));
        assert_eq!(first.created_at, UnixMillis::new(10));
        assert_eq!(block_on(store.projects()).unwrap().len(), 2);
        store.set_unavailable(true);
        assert!(matches!(
            block_on(start.run(&title)),
            Err(StartProjectError::Unavailable(_))
        ));
    }
}
