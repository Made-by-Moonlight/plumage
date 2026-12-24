#[cfg(test)]
mod brain {
    use std::collections::BTreeSet;
    use std::future::{Future, ready};

    use futures_executor::block_on;
    use plumage_backend_app::{
        ArchiveWork, Author, Brain, BrainStore, BrainStoreError, BriefBrain, BriefBrainError,
        ChatStore, DesignerBrain, DesignerBrainError, DraftWork, Edit, Freshness, NewThread,
        OpenBigPicture, RecordDecision, RestoreWork, SendDrafts, StartThread, ThreadStore,
        WriteBrain, WriteBrainError, Written,
    };
    use plumage_backend_domain::{
        BriefQuery, DefaultChecks, Entry, EntryDraft, EntryKind, Merge, PageError,
    };
    use plumage_backend_testing::brain_store_contract::{self, edit, entry, name};
    use plumage_backend_testing::{
        ConceptEmbedder, FixedClock, InMemoryBrainStore, InMemoryItemStore, InMemoryVectorCache,
        InjectedFault,
    };
    use plumage_kernel::{
        CommitId, DecisionId, DraftItem, EntryName, Fault, FeatureItemState, ItemName, Line,
        Outcome, PlumeName, Project, ProjectId, Prose, RepoName, Ruling, Tag, ThreadKind, Title,
        UnixMillis, Work, WorkId, WorkState,
    };

    fn store() -> InMemoryBrainStore<FixedClock> {
        InMemoryBrainStore::new(FixedClock::at(UnixMillis::new(5_000)))
    }

    fn author() -> Author {
        Author {
            plume: PlumeName::parse("wren").unwrap(),
            item: ItemName::parse("brain-in-briefs").unwrap(),
            model: Line::parse("claude").unwrap(),
        }
    }

    fn commit(byte: &str) -> CommitId {
        CommitId::parse(&byte.repeat(40)).unwrap()
    }

    fn draft(kind: EntryKind, text: &str, repo: &str, path: &str, tag: &str) -> EntryDraft {
        EntryDraft {
            kind,
            text: Prose::parse(text).unwrap(),
            repos: vec![RepoName::parse(repo).unwrap()],
            paths: if path.is_empty() {
                Vec::new()
            } else {
                vec![Line::parse(path).unwrap()]
            },
            tags: if tag.is_empty() {
                Vec::new()
            } else {
                vec![Tag::parse(tag).unwrap()]
            },
            links: Vec::new(),
            confirmed_by: Some(commit("a")),
        }
    }

    #[test]
    fn the_fake_keeps_the_brain_store_contract() {
        assert_eq!(block_on(brain_store_contract::run(&store())), Ok(()));
    }

    #[test]
    fn an_unreachable_remote_fails_writes_and_syncs_but_not_reads() {
        let store = store();
        let page = name("page").unwrap();
        block_on(store.write(&edit(&page, None, entry("kept").unwrap()).unwrap())).unwrap();
        store.set_unreachable(true);
        assert!(matches!(
            block_on(store.sync()),
            Err(BrainStoreError::Unreachable(_))
        ));
        assert!(matches!(
            block_on(store.write(&edit(&page, None, entry("lost").unwrap()).unwrap())),
            Err(BrainStoreError::Unreachable(_))
        ));
        let brain = block_on(store.brain()).unwrap();
        assert_eq!(brain.entries.len(), 1);
        assert_eq!(brain.freshness, Freshness::Synced(UnixMillis::new(5_000)));
    }

    #[test]
    fn a_brain_never_synced_says_so() {
        assert_eq!(
            block_on(store().brain()).unwrap().freshness,
            Freshness::NeverSynced
        );
    }

    #[test]
    fn brief_brain_keeps_matching_and_stale_entries_even_when_remote_is_unreachable() {
        let brain = store();
        let stale_entry = Entry::write(draft(
            EntryKind::Lesson,
            "Auth lives here.",
            "made-by-moonlight/plumage",
            "crates/backend",
            "auth",
        ))
        .unwrap()
        .after_merge(&Merge {
            repo: RepoName::parse("plumage").unwrap(),
            changed_paths: vec![Line::parse("crates/backend/x.rs").unwrap()],
        });
        brain.put_raw(name("auth-rule").unwrap(), stale_entry);
        brain.put_raw(
            name("repo-note").unwrap(),
            Entry::write(draft(
                EntryKind::Repo,
                "Plumage server repo.",
                "made-by-moonlight/plumage",
                "",
                "",
            ))
            .unwrap(),
        );
        brain.put_raw(
            name("other").unwrap(),
            Entry::write(draft(
                EntryKind::Lesson,
                "Unrelated.",
                "other/repo",
                "x",
                "z",
            ))
            .unwrap(),
        );
        brain.set_unreachable(true);

        let embedder = ConceptEmbedder::new(&[]);
        let vectors = InMemoryVectorCache::default();
        let query = BriefQuery {
            repos: vec![RepoName::parse("plumage").unwrap()],
            paths: vec![Line::parse("crates/backend/app/src/lib.rs").unwrap()],
            tags: vec![Tag::parse("auth").unwrap()],
            text: "rotate".to_owned(),
        };
        let found = block_on(
            BriefBrain {
                brain: &brain,
                embedder: &embedder,
                vectors: &vectors,
            }
            .run(&query, 1),
        )
        .unwrap();
        assert_eq!(found.entries.len(), 1);
        assert_eq!(found.entries[0].entry.name.as_str(), "auth-rule");
        assert!(found.entries[0].entry.stale);
        assert!(found.entries[0].touches_paths);
    }

    fn seed_threads(items: &InMemoryItemStore, clock: &FixedClock) {
        let ana = PlumeName::parse("ana").unwrap();
        let big = block_on(
            OpenBigPicture {
                store: items,
                clock,
            }
            .run(&ana),
        )
        .unwrap();
        block_on(
            RecordDecision {
                store: items,
                clock,
            }
            .run(
                &big.id,
                &ana,
                &Ruling {
                    decided: Line::parse("Use hexagonal boundaries.").unwrap(),
                    why: Prose::parse("Keeps domain pure.").unwrap(),
                    considered: vec![Line::parse("Layered").unwrap()],
                },
            ),
        )
        .unwrap();
        let feature = block_on(
            StartThread {
                store: items,
                clock,
            }
            .run(NewThread {
                title: Some(Title::parse("Token rotation").unwrap()),
                tags: BTreeSet::from([Tag::parse("auth").unwrap()]),
                repo: None,
                reads: BTreeSet::new(),
                by: ana.clone(),
                first: Some(Prose::parse("Rotate tokens.").unwrap()),
                follows: BTreeSet::new(),
            }),
        )
        .unwrap();
        let decision = block_on(
            RecordDecision {
                store: items,
                clock,
            }
            .run(
                &feature.id,
                &ana,
                &Ruling {
                    decided: Line::parse("Tokens live a day.").unwrap(),
                    why: Prose::parse("Limits leaks.").unwrap(),
                    considered: Vec::new(),
                },
            ),
        )
        .unwrap();
        let mut checks = DefaultChecks::default();
        checks.add(
            RepoName::parse("plumage").unwrap(),
            "just test".parse().unwrap(),
        );
        block_on(DraftWork { store: items }.run(
            &feature.id,
            &DraftItem {
                name: ItemName::parse("rotate").unwrap(),
                title: Title::parse("Rotate daily").unwrap(),
                decision: DecisionId::of(&feature.id, decision.id.number()),
                tags: BTreeSet::new(),
                outcome: Outcome::parse("Tokens expire.").unwrap(),
                why: None,
                repo: Some(RepoName::parse("plumage").unwrap()),
                checks: Vec::new(),
                paths: Vec::new(),
                out_of_scope: Vec::new(),
                reads: BTreeSet::new(),
                needs: BTreeSet::new(),
                issues: BTreeSet::new(),
                priority: false,
            },
        ))
        .unwrap();
        block_on(
            SendDrafts {
                store: items,
                clock,
                default_checks: &checks,
            }
            .run(&feature.id, &ana),
        )
        .unwrap();
    }

    #[test]
    fn designer_brain_returns_big_picture_decisions_first_features_and_brain_entries() {
        let brain = store();
        let items = InMemoryItemStore::new();
        let clock = FixedClock::at(UnixMillis::new(10_000));
        seed_threads(&items, &clock);

        for (raw, kind, text) in [
            ("arch-rule", EntryKind::Decision, "Pure domain."),
            ("tokens-feat", EntryKind::Feature, "Rotates daily."),
            ("plumage-repo", EntryKind::Repo, "Main repo."),
        ] {
            brain.put_raw(
                name(raw).unwrap(),
                Entry::write(draft(kind, text, "plumage", "", "")).unwrap(),
            );
        }

        let embedder = ConceptEmbedder::new(&[]);
        let vectors = InMemoryVectorCache::default();
        let query = BriefQuery {
            repos: Vec::new(),
            paths: Vec::new(),
            tags: Vec::new(),
            text: String::new(),
        };
        let context = block_on(
            DesignerBrain {
                store: &items,
                brain: &brain,
                embedder: &embedder,
                vectors: &vectors,
            }
            .run(&query, 10),
        )
        .unwrap();

        assert_eq!(context.decisions.len(), 2);
        assert_eq!(context.decisions[0].thread_kind, ThreadKind::BigPicture);
        assert_eq!(context.decisions[1].thread_kind, ThreadKind::Feature);
        assert_eq!(context.features.len(), 1);
        assert_eq!(context.features[0].items.len(), 1);
        assert_eq!(context.features[0].items[0].state, FeatureItemState::Open);
        let kinds: Vec<EntryKind> = context.entries.iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            [EntryKind::Decision, EntryKind::Feature, EntryKind::Repo]
        );
    }

    #[test]
    fn designer_brain_leaves_out_archived_work_and_has_it_back_when_restored() {
        let brain = store();
        let items = InMemoryItemStore::new();
        let clock = FixedClock::at(UnixMillis::new(10_000));
        seed_threads(&items, &clock);
        let embedder = ConceptEmbedder::new(&[]);
        let vectors = InMemoryVectorCache::default();
        let query = BriefQuery {
            repos: Vec::new(),
            paths: Vec::new(),
            tags: Vec::new(),
            text: String::new(),
        };
        let designer = || {
            block_on(
                DesignerBrain {
                    store: &items,
                    brain: &brain,
                    embedder: &embedder,
                    vectors: &vectors,
                }
                .run(&query, 10),
            )
            .unwrap()
        };
        let before = designer();
        let thread = before.features[0].thread.clone();
        let project = ProjectId::parse("plumage").unwrap();
        let work = WorkId::parse(thread.as_str()).unwrap();
        block_on(items.add_project(&Project {
            id: project.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
        }))
        .unwrap();
        block_on(items.add_work(&Work {
            id: work.clone(),
            project: project.clone(),
            label: Title::parse("Token rotation").unwrap(),
            state: WorkState::Open,
            waiting: None,
            archived: false,
            awaited: None,
        }))
        .unwrap();

        block_on(ArchiveWork { store: &items }.run(&project, std::slice::from_ref(&work), false))
            .unwrap();
        let away = designer();

        assert_eq!(away.features.len(), 0);
        assert!(away.decisions.iter().all(|found| found.thread != thread));
        assert_eq!(away.decisions.len(), before.decisions.len() - 1);

        block_on(RestoreWork { store: &items }.run(&project, &[work])).unwrap();
        assert_eq!(designer(), before);
    }

    #[test]
    fn write_confirm_retire_and_overlap_errors_work_end_to_end() {
        let brain = store();
        let items = InMemoryItemStore::new();
        let clock = FixedClock::at(UnixMillis::new(10_000));
        let writer = WriteBrain {
            brain: &brain,
            threads: &items,
            clock: &clock,
        };

        let mut bare = draft(EntryKind::Lesson, "x", "plumage", "", "");
        bare.repos.clear();
        assert!(matches!(
            block_on(writer.write(&name("a").unwrap(), bare, None, author())),
            Err(WriteBrainError::NoRepo)
        ));
        let long = draft(EntryKind::Lesson, &"x".repeat(601), "plumage", "", "");
        assert!(matches!(
            block_on(writer.write(&name("a").unwrap(), long, None, author())),
            Err(WriteBrainError::TooLong {
                length: 601,
                max: 600
            })
        ));

        let page = name("tokens").unwrap();
        let first = block_on(writer.write(
            &page,
            draft(
                EntryKind::Lesson,
                "First wording.",
                "plumage",
                "src/a",
                "auth",
            ),
            None,
            author(),
        ))
        .unwrap();
        assert!(first.overlap.is_none() && !first.conflict_noted);

        let overlapping = block_on(writer.write(
            &page,
            draft(
                EntryKind::Lesson,
                "Second wording.",
                "plumage",
                "src/a",
                "auth",
            ),
            None,
            author(),
        ))
        .unwrap();
        assert!(overlapping.overlap.is_some() && overlapping.conflict_noted);
        let threads = block_on(items.threads()).unwrap();
        assert!(threads.iter().any(|t| {
            t.thread.kind == ThreadKind::BigPicture
                && t.thread
                    .messages
                    .iter()
                    .any(|m| m.text.as_str().contains("tokens"))
        }));

        let confirmed = block_on(writer.confirm(&page, commit("b"), author())).unwrap();
        assert!(!confirmed.entry.stale && confirmed.entry.confirmed_by == Some(commit("b")));

        let retired = block_on(writer.retire(&page, commit("c"), author())).unwrap();
        assert!(retired.entry.retired && !retired.entry.stale);

        assert!(matches!(
            block_on(writer.confirm(&name("missing").unwrap(), commit("b"), author())),
            Err(WriteBrainError::NotFound(_))
        ));
        brain.put_broken(name("broken").unwrap(), PageError::MissingFrontMatter);
        assert!(matches!(
            block_on(writer.retire(&name("broken").unwrap(), commit("b"), author())),
            Err(WriteBrainError::BrokenPage(_))
        ));

        brain.set_unreachable(true);
        assert!(matches!(
            block_on(writer.confirm(&page, commit("d"), author())),
            Err(WriteBrainError::Unreachable(_))
        ));
    }

    #[test]
    fn unavailable_stores_surface_typed_brain_and_board_errors() {
        struct BrokenBrain;
        impl BrainStore for BrokenBrain {
            fn brain(&self) -> impl Future<Output = Result<Brain, BrainStoreError>> + Send {
                ready(Err(BrainStoreError::Unavailable(Fault::new(InjectedFault))))
            }
            fn sync(&self) -> impl Future<Output = Result<Freshness, BrainStoreError>> + Send {
                ready(Err(BrainStoreError::Unavailable(Fault::new(InjectedFault))))
            }
            fn write(
                &self,
                _: &Edit,
            ) -> impl Future<Output = Result<Written, BrainStoreError>> + Send {
                ready(Err(BrainStoreError::Unavailable(Fault::new(InjectedFault))))
            }
        }
        let items = InMemoryItemStore::new();
        let clock = FixedClock::at(UnixMillis::new(1));
        let embedder = ConceptEmbedder::new(&[]);
        let vectors = InMemoryVectorCache::default();
        let query = BriefQuery {
            repos: Vec::new(),
            paths: Vec::new(),
            tags: Vec::new(),
            text: String::new(),
        };
        assert!(matches!(
            block_on(
                BriefBrain {
                    brain: &BrokenBrain,
                    embedder: &embedder,
                    vectors: &vectors,
                }
                .run(&query, 5)
            ),
            Err(BriefBrainError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(
                DesignerBrain {
                    store: &items,
                    brain: &BrokenBrain,
                    embedder: &embedder,
                    vectors: &vectors,
                }
                .run(&query, 5)
            ),
            Err(DesignerBrainError::BrainUnavailable(_))
        ));
        assert!(matches!(
            block_on(
                WriteBrain {
                    brain: &BrokenBrain,
                    threads: &items,
                    clock: &clock,
                }
                .write(
                    &EntryName::parse("a").unwrap(),
                    draft(EntryKind::Lesson, "x", "plumage", "", ""),
                    None,
                    author(),
                )
            ),
            Err(WriteBrainError::Unavailable(_))
        ));

        let brain = store();
        items.set_unavailable(true);
        assert!(matches!(
            block_on(
                DesignerBrain {
                    store: &items,
                    brain: &brain,
                    embedder: &embedder,
                    vectors: &vectors,
                }
                .run(&query, 5)
            ),
            Err(DesignerBrainError::BoardUnavailable(_))
        ));
    }
}
