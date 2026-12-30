#[cfg(test)]
mod split {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AddItem, AddItemError, Change, ClaimItem, GetItem, ItemStore, NewItem, ReportChecks, Split,
        SplitItem, SplitItemError, Submission, SubmitItem, SuggestItem,
    };
    use plumage_backend_domain::{
        Brief, CheckRuns, DefaultChecks, Item, ItemState, Lease, Links, ProgressNote, Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        CheckCommand, CommitId, ItemName, Outcome, PlumeName, ProjectId, Prose, RepoName, Title,
        UnixMillis,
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

    fn brief(with_checks: bool) -> Brief {
        Brief {
            outcome: Some(Outcome::parse("It works.").unwrap()),
            checks: if with_checks {
                vec![CheckCommand::parse("just check").unwrap()]
            } else {
                Vec::new()
            },
            ..Brief::default()
        }
    }

    fn part(raw: &str) -> NewItem {
        NewItem {
            name: name(raw),
            title: Title::parse("A smaller piece").unwrap(),
            task: Task::Work,
            tags: BTreeSet::new(),
            brief: brief(true),
            links: Links::default(),
            level: plumage_kernel::ItemLevel::Standard,
        }
    }

    fn note() -> ProgressNote {
        ProgressNote {
            done: Prose::parse("Cut the work in pieces.").unwrap(),
            learned: None,
            left: None,
            branch: None,
            commit: None,
        }
    }

    struct World {
        store: InMemoryItemStore,
        clock: FixedClock,
        defaults: DefaultChecks,
    }

    impl World {
        fn holding(raw: &str) -> Self {
            let world = Self {
                store: InMemoryItemStore::new(),
                clock: FixedClock::at(UnixMillis::new(0)),
                defaults: DefaultChecks::default(),
            };
            world
                .add(NewItem {
                    brief: brief(false),
                    ..part(raw)
                })
                .unwrap();
            let claim = ClaimItem {
                store: &world.store,
                clock: &world.clock,
                lease: LEASE,
            };
            block_on(claim.run(&name(raw), &plume("tawny"))).unwrap();
            world
        }

        fn add(&self, new: NewItem) -> Result<Item, AddItemError> {
            let add = AddItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.defaults,
            };
            block_on(add.run(new))
        }

        fn suggest(&self, new: NewItem) -> Result<Item, AddItemError> {
            let suggest = SuggestItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.defaults,
            };
            block_on(suggest.run(new))
        }

        fn split(
            &self,
            raw: &str,
            who: &str,
            parts: Vec<NewItem>,
        ) -> Result<Split, SplitItemError> {
            let split = SplitItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.defaults,
            };
            block_on(split.run(&name(raw), &plume(who), parts, &note()))
        }

        fn item(&self, raw: &str) -> Option<Item> {
            let get = GetItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(get.run(&name(raw)))
                .ok()
                .map(|view| view.detail.item)
        }

        fn log_len(&self, raw: &str) -> usize {
            let get = GetItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(get.run(&name(raw))).unwrap().detail.progress.len()
        }

        fn nothing_changed(&self, raw: &str, parts: &[&str]) {
            assert!(matches!(
                self.item(raw).unwrap().state,
                ItemState::Claimed(_)
            ));
            assert_eq!(self.log_len(raw), 0);
            for part in parts {
                assert!(self.item(part).is_none());
            }
        }
    }

    #[test]
    fn a_split_makes_linked_parts_saves_the_note_and_releases_the_claim() {
        let world = World::holding("big");
        let second = NewItem {
            links: Links {
                needs: BTreeSet::from([name("one")]),
                ..Links::default()
            },
            ..part("two")
        };
        let split = world
            .split("big", "tawny", vec![part("one"), second])
            .unwrap();
        assert_eq!(split.parts.len(), 2);
        let big = world.item("big").unwrap();
        assert!(!matches!(big.state, ItemState::Claimed(_)));
        assert_eq!(world.log_len("big"), 1);
        assert_eq!(big.links.needs, BTreeSet::from([name("one"), name("two")]));
        let one = world.item("one").unwrap();
        assert_eq!(one.links.parent, Some(name("big")));
        assert!(one.is_allowed());
        assert!(
            world
                .item("two")
                .unwrap()
                .links
                .needs
                .contains(&name("one"))
        );
    }

    #[test]
    fn a_split_over_the_width_limit_holds_the_parts_for_a_person() {
        let world = World::holding("big");
        let parts = ["a", "b", "c", "d", "e", "f"].map(part).to_vec();
        world.split("big", "tawny", parts).unwrap();
        assert!(world.item("f").unwrap().needs_person);
    }

    #[test]
    fn a_split_with_a_part_that_cannot_be_made_does_nothing() {
        let world = World::holding("big");
        let no_outcome = NewItem {
            brief: Brief {
                outcome: None,
                ..brief(true)
            },
            ..part("two")
        };
        assert!(matches!(
            world.split("big", "tawny", vec![part("one"), no_outcome]),
            Err(SplitItemError::MissingOutcome(missing)) if missing == name("two")
        ));
        let no_checks = NewItem {
            brief: brief(false),
            ..part("two")
        };
        assert!(matches!(
            world.split("big", "tawny", vec![part("one"), no_checks]),
            Err(SplitItemError::MissingChecks(missing)) if missing == name("two")
        ));
        world.nothing_changed("big", &["one", "two"]);
    }

    #[test]
    fn a_part_is_about_the_repo_and_project_of_its_item_and_as_urgent() {
        let world = World::holding("big");
        let own = RepoName::parse("plumage").unwrap();
        let other = RepoName::parse("plumage-design").unwrap();
        let stored = block_on(world.store.list()).unwrap().remove(0);
        let mut big = stored.item.clone();
        big.priority = true;
        big.brief.repo = Some(own.clone());
        big.links.project = Some(ProjectId::parse("finch").unwrap());
        block_on(world.store.apply(&[Change::to(big, Some(stored.revision))])).unwrap();
        let elsewhere = NewItem {
            brief: Brief {
                repo: Some(other.clone()),
                ..brief(true)
            },
            ..part("two")
        };

        world
            .split("big", "tawny", vec![part("one"), elsewhere])
            .unwrap();

        let one = world.item("one").unwrap();
        assert_eq!(one.brief.repo, Some(own));
        assert!(one.priority);
        let two = world.item("two").unwrap();
        assert_eq!(two.brief.repo, Some(other));
        for part in [one, two] {
            assert_eq!(part.links.project, Some(ProjectId::parse("finch").unwrap()));
        }
    }

    #[test]
    fn default_checks_fill_a_part_that_names_a_repo() {
        let mut world = World::holding("big");
        let repo = RepoName::parse("plumage").unwrap();
        world
            .defaults
            .add(repo.clone(), CheckCommand::parse("just check").unwrap());
        let bare = NewItem {
            brief: Brief {
                repo: Some(repo),
                ..brief(false)
            },
            ..part("one")
        };
        world.split("big", "tawny", vec![bare]).unwrap();
        assert_eq!(world.item("one").unwrap().brief.checks.len(), 1);
    }

    #[test]
    fn a_split_refuses_what_it_cannot_link_or_name() {
        let world = World::holding("big");
        assert!(matches!(
            world.split("big", "tawny", Vec::new()),
            Err(SplitItemError::NothingToSplitInto)
        ));
        assert!(matches!(
            world.split("big", "tawny", vec![part("one"), part("one")]),
            Err(SplitItemError::DuplicateName(_))
        ));
        assert!(matches!(
            world.split("big", "tawny", vec![part("big")]),
            Err(SplitItemError::NameTaken(_))
        ));
        let verify = NewItem {
            task: Task::Verify(name("big")),
            ..part("one")
        };
        assert!(matches!(
            world.split("big", "tawny", vec![verify]),
            Err(SplitItemError::NotWork(_))
        ));
        let lost = NewItem {
            links: Links {
                needs: BTreeSet::from([name("nowhere")]),
                ..Links::default()
            },
            ..part("one")
        };
        assert!(matches!(
            world.split("big", "tawny", vec![lost]),
            Err(SplitItemError::UnknownLinkedItem(_))
        ));
        let circle = |own: &str, other: &str| NewItem {
            links: Links {
                needs: BTreeSet::from([name(other)]),
                ..Links::default()
            },
            ..part(own)
        };
        assert!(matches!(
            world.split(
                "big",
                "tawny",
                vec![circle("one", "two"), circle("two", "one")]
            ),
            Err(SplitItemError::Links(_))
        ));
        world.nothing_changed("big", &["one", "two"]);
    }

    #[test]
    fn only_the_holder_can_split() {
        let world = World::holding("big");
        assert!(matches!(
            world.split("nope", "tawny", vec![part("one")]),
            Err(SplitItemError::NotFound)
        ));
        assert!(matches!(
            world.split("big", "snowy", vec![part("one")]),
            Err(SplitItemError::ClaimedByOther { by }) if by == plume("tawny")
        ));
        world.clock.set(UnixMillis::new(120_000));
        assert!(matches!(
            world.split("big", "tawny", vec![part("one")]),
            Err(SplitItemError::LeaseExpired)
        ));
        world.clock.set(UnixMillis::new(0));
        world.split("big", "tawny", vec![part("one")]).unwrap();
        assert!(matches!(
            world.split("big", "tawny", vec![part("two")]),
            Err(SplitItemError::NotClaimed)
        ));
    }

    #[test]
    fn a_split_reports_contention_and_an_unavailable_store() {
        let world = World::holding("big");
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.split("big", "tawny", vec![part("one")]),
            Err(SplitItemError::Contended)
        ));
        world.nothing_changed("big", &["one"]);
        world.store.set_unavailable(true);
        assert!(matches!(
            world.split("big", "tawny", vec![part("one")]),
            Err(SplitItemError::Unavailable(_))
        ));
    }

    #[test]
    fn a_split_of_a_done_item_is_refused() {
        let world = World::holding("big");
        let submit = SubmitItem {
            store: &world.store,
            clock: &world.clock,
        };
        let submission = Submission {
            summary: Prose::parse("Done.").unwrap(),
            final_commit: Some(CommitId::parse(&"a".repeat(40)).unwrap()),
            verdict: None,
            results: None,
        };
        block_on(submit.run(&name("big"), &plume("tawny"), &submission)).unwrap();
        let report = ReportChecks {
            store: &world.store,
            clock: &world.clock,
        };
        let commit = CommitId::parse(&"a".repeat(40)).unwrap();
        block_on(report.run(
            &name("big"),
            &plume("tawny"),
            Some(&commit),
            &CheckRuns::default(),
            None,
        ))
        .unwrap();
        assert!(matches!(
            world.split("big", "tawny", vec![part("one")]),
            Err(SplitItemError::AlreadyDone)
        ));
    }

    #[test]
    fn a_suggestion_waits_for_a_person_to_allow_it() {
        let world = World::holding("big");
        let suggested = world.suggest(part("idea")).unwrap();
        assert!(suggested.needs_person);
        assert!(world.item("idea").unwrap().needs_person);
        assert!(matches!(
            world.suggest(part("idea")),
            Err(AddItemError::AlreadyExists)
        ));
        let bare = NewItem {
            brief: Brief::default(),
            ..part("other")
        };
        assert!(matches!(
            world.suggest(bare),
            Err(AddItemError::MissingOutcome)
        ));
        assert!(world.item("other").is_none());
    }
}
