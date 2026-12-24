#[cfg(test)]
mod brain {

    use std::future::{Future, ready};

    use futures_executor::block_on;
    use plumage_backend_app::{
        Author, Brain, BrainStore, BrainStoreError, BriefBrain, BriefBrainError, Edit, Freshness,
        WriteBrain, WriteBrainError, Written,
    };
    use plumage_backend_domain::{BriefQuery, Entry, EntryDraft, EntryKind, Merge, PageError};
    use plumage_backend_testing::brain_store_contract::{self, edit, entry, name};
    use plumage_backend_testing::{
        ConceptEmbedder, FixedClock, InMemoryBrainStore, InMemoryVectorCache, InjectedFault,
    };
    use plumage_kernel::{
        CommitId, EntryName, Fault, ItemName, Line, PlumeName, Prose, RepoName, Tag, UnixMillis,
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

    #[test]
    fn write_confirm_retire_and_overlap_errors_work_end_to_end() {
        let brain = store();
        let writer = WriteBrain { brain: &brain };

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
        assert!(first.overlap.is_none());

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
        assert!(overlapping.overlap.is_some());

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
    fn an_unavailable_brain_surfaces_typed_errors() {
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
                WriteBrain {
                    brain: &BrokenBrain,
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
    }
}
