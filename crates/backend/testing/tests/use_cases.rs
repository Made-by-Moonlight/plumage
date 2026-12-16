#[cfg(test)]
mod board {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        ActOnClaim, ActOnClaimError, AddItem, AddItemError, AssignItem, AssignItemError,
        ClaimAction, ClaimItem, ClaimItemError, GetItem, GetItemError, InsertError, ItemStore,
        ItemStoreError, ListBoard, ListBoardError, NewItem, Revision, SaveProgress,
        SaveProgressError, SubmitItem, SubmitItemError, TakeError, UpdateError,
    };
    use plumage_backend_domain::{
        Assignee, Brief, DefaultChecks, Item, ItemState, Lease, Links, PauseLimit, ProgressNote,
        Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore, item_store_contract};
    use plumage_kernel::{
        CheckCommand, CommitId, ItemName, Outcome, PlumeName, Prose, ReleaseReason, RepoName,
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

    fn new_item(raw: &str, task: Task) -> NewItem {
        NewItem {
            name: name(raw),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            task,
            tags: BTreeSet::new(),
            brief: brief(),
            links: Links::default(),
        }
    }

    fn brief() -> Brief {
        Brief {
            outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
            ..Brief::default()
        }
    }

    fn stored_item() -> Item {
        Item::new(
            name("a"),
            Title::parse("t").unwrap(),
            Task::Work,
            BTreeSet::new(),
            brief(),
            Links::default(),
            UnixMillis::new(0),
        )
        .unwrap()
    }

    struct World {
        store: InMemoryItemStore,
        clock: FixedClock,
        default_checks: DefaultChecks,
    }

    impl World {
        fn new() -> Self {
            Self {
                store: InMemoryItemStore::new(),
                clock: FixedClock::at(UnixMillis::new(0)),
                default_checks: DefaultChecks::default(),
            }
        }

        fn add(&self, raw: &str, task: Task) -> Result<(), AddItemError> {
            self.add_new(new_item(raw, task)).map(|_| ())
        }

        fn add_new(&self, new: NewItem) -> Result<Item, AddItemError> {
            let add = AddItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &self.default_checks,
            };
            block_on(add.run(new))
        }

        fn get(&self, raw: &str) -> Result<Item, GetItemError> {
            let get = GetItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(get.run(&name(raw))).map(|view| view.detail.item)
        }

        fn claim(&self, raw: &str, who: &str) -> Result<(), ClaimItemError> {
            let claim = ClaimItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            block_on(claim.run(&name(raw), &plume(who))).map(|_| ())
        }

        fn add_here(&self, raw: &str, task: Task) {
            let brief = Brief {
                repo: Some(RepoName::parse("plumage").unwrap()),
                ..brief()
            };
            self.add_new(NewItem {
                brief,
                ..new_item(raw, task)
            })
            .unwrap();
        }

        fn assign(&self, who: &str) -> Result<Option<String>, AssignItemError> {
            let assign = AssignItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            let assignee = Assignee {
                plume: plume(who),
                repo: RepoName::parse("plumage").unwrap(),
                tags: BTreeSet::new(),
            };
            block_on(assign.run(&assignee)).map(|item| item.map(|item| item.name.to_string()))
        }

        fn act(&self, raw: &str, who: &str, action: ClaimAction) -> Result<(), ActOnClaimError> {
            let act = ActOnClaim {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
                pause_limit: PauseLimit::default(),
            };
            block_on(act.run(&name(raw), &plume(who), action)).map(|_| ())
        }

        fn save_progress(&self, raw: &str, who: &str) -> Result<(), SaveProgressError> {
            let save = SaveProgress {
                store: &self.store,
                clock: &self.clock,
            };
            let note = ProgressNote {
                done: Prose::parse("Wrote the job.").unwrap(),
                learned: None,
                left: None,
                branch: None,
                commit: None,
            };
            block_on(save.run(&name(raw), &plume(who), &note))
        }

        fn submit(&self, raw: &str, who: &str, summary: &str) -> Result<(), SubmitItemError> {
            let submit = SubmitItem {
                store: &self.store,
                clock: &self.clock,
            };
            let commit = CommitId::parse(&"a".repeat(40)).unwrap();
            let summary = Prose::parse(summary).unwrap();
            block_on(submit.run(&name(raw), &plume(who), &summary, Some(&commit)))
        }

        fn board(&self) -> Result<Vec<(String, ItemState)>, ListBoardError> {
            let list = ListBoard {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(list.run()).map(|board| {
                board
                    .items
                    .into_iter()
                    .map(|item| (item.name.to_string(), item.state))
                    .collect()
            })
        }
    }

    #[test]
    fn the_fake_store_keeps_the_contract() {
        assert_eq!(
            block_on(item_store_contract::run(&InMemoryItemStore::new())),
            Ok(())
        );
    }

    #[test]
    fn the_fake_store_injects_faults() {
        let store = InMemoryItemStore::new();
        store.set_unavailable(true);
        let item = stored_item();
        assert!(matches!(
            block_on(store.get(&item.name)),
            Err(ItemStoreError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.detail(&item.name)),
            Err(ItemStoreError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.insert(&item)),
            Err(InsertError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.update(&item, Revision::FIRST)),
            Err(UpdateError::Unavailable(_))
        ));
        assert!(matches!(
            block_on(store.take(&item, &plume("tawny"), UnixMillis::new(0), Revision::FIRST)),
            Err(TakeError::Unavailable(_))
        ));
    }

    #[test]
    fn the_fake_store_refuses_duplicates_and_stale_writes() {
        let store = InMemoryItemStore::new();
        let item = stored_item();
        block_on(store.insert(&item)).unwrap();

        assert!(matches!(
            block_on(store.insert(&item)),
            Err(InsertError::AlreadyExists)
        ));
        block_on(store.update(&item, Revision::FIRST)).unwrap();
        assert!(matches!(
            block_on(store.update(&item, Revision::FIRST)),
            Err(UpdateError::Stale)
        ));

        let (tawny, now) = (plume("tawny"), UnixMillis::new(0));
        let claimed = item.claim(&tawny, now, LEASE, None).unwrap();
        let take = |revision| block_on(store.take(&claimed, &tawny, now, revision));
        assert!(matches!(take(Revision::FIRST), Err(TakeError::Stale)));
        let current = Revision::FIRST.next();
        take(current).unwrap();
        assert!(matches!(
            take(current.next()),
            Err(TakeError::AlreadyHolding)
        ));
    }

    #[test]
    fn adds_work_and_verification_items() {
        let world = World::new();
        world.add("token-rotation", Task::Work).unwrap();
        world
            .add(
                "verify-token-rotation",
                Task::Verify(name("token-rotation")),
            )
            .unwrap();

        assert_eq!(
            world.board().unwrap(),
            vec![
                ("token-rotation".to_owned(), ItemState::Open),
                ("verify-token-rotation".to_owned(), ItemState::Open),
            ]
        );
    }

    #[test]
    fn work_without_an_outcome_is_refused() {
        let world = World::new();
        let without = |raw, task| NewItem {
            brief: Brief::default(),
            ..new_item(raw, task)
        };
        assert!(matches!(
            world.add_new(without("x", Task::Work)),
            Err(AddItemError::MissingOutcome)
        ));
        assert_eq!(world.board().unwrap(), []);

        world.add("x", Task::Work).unwrap();
        world
            .add_new(without("verify-x", Task::Verify(name("x"))))
            .unwrap();
    }

    #[test]
    fn every_linked_item_must_exist() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        let linked = |raw, links| NewItem {
            links,
            ..new_item(raw, Task::Work)
        };
        let missing = || Some(name("missing"));
        for links in [
            Links {
                parent: missing(),
                ..Links::default()
            },
            Links {
                needs: [name("x"), name("missing")].into(),
                ..Links::default()
            },
            Links {
                reworks: missing(),
                ..Links::default()
            },
        ] {
            assert!(matches!(
                world.add_new(linked("y", links)),
                Err(AddItemError::UnknownLinkedItem(item)) if item == name("missing")
            ));
        }
        assert!(matches!(
            world.add_new(linked("y", Links { parent: Some(name("y")), ..Links::default() })),
            Err(AddItemError::UnknownLinkedItem(item)) if item == name("y")
        ));

        let links = Links {
            parent: Some(name("x")),
            needs: [name("x")].into(),
            reworks: Some(name("x")),
            decision: None,
        };
        let added = world.add_new(linked("y", links.clone())).unwrap();
        assert_eq!(added.links, links);
    }

    #[test]
    fn work_takes_its_repos_default_checks_when_it_names_none() {
        let mut world = World::new();
        let repo = RepoName::parse("plumage").unwrap();
        let check = CheckCommand::parse("just check").unwrap();
        world.default_checks.add(repo.clone(), check.clone());
        let in_repo = |raw, task| NewItem {
            brief: Brief {
                repo: Some(repo.clone()),
                ..brief()
            },
            ..new_item(raw, task)
        };

        world.add_new(in_repo("x", Task::Work)).unwrap();
        world
            .add_new(in_repo("verify-x", Task::Verify(name("x"))))
            .unwrap();

        assert_eq!(world.get("x").unwrap().brief.checks, [check]);
        assert_eq!(world.get("verify-x").unwrap().brief.checks, []);
    }

    #[test]
    fn reads_one_item_as_of_now() {
        let world = World::new();
        assert!(matches!(world.get("x"), Err(GetItemError::NotFound)));

        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        assert!(matches!(
            world.get("x").unwrap().state,
            ItemState::Claimed(_)
        ));
        world.clock.advance(Duration::from_secs(61));
        assert_eq!(world.get("x").unwrap().state, ItemState::Open);

        world.store.set_unavailable(true);
        assert!(matches!(world.get("x"), Err(GetItemError::Unavailable(_))));
    }

    #[test]
    fn refuses_duplicate_items() {
        let world = World::new();
        world.add("token-rotation", Task::Work).unwrap();

        assert!(matches!(
            world.add("token-rotation", Task::Work),
            Err(AddItemError::AlreadyExists)
        ));
    }

    #[test]
    fn a_verification_needs_existing_work() {
        let world = World::new();
        assert!(matches!(
            world.add("verify-x", Task::Verify(name("x"))),
            Err(AddItemError::UnknownVerifiedItem(missing)) if missing == name("x")
        ));

        world.add("x", Task::Work).unwrap();
        world.add("verify-x", Task::Verify(name("x"))).unwrap();
        assert!(matches!(
            world.add("verify-verify-x", Task::Verify(name("verify-x"))),
            Err(AddItemError::VerifiesAVerification)
        ));
    }

    #[test]
    fn adding_reports_an_unavailable_store() {
        let world = World::new();
        world.store.set_unavailable(true);
        assert!(matches!(
            world.add("x", Task::Work),
            Err(AddItemError::Unavailable(_))
        ));
        assert!(matches!(
            world.add("verify-x", Task::Verify(name("x"))),
            Err(AddItemError::Unavailable(_))
        ));
    }

    #[test]
    fn one_plume_holds_an_item_at_a_time() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();

        assert!(matches!(
            world.claim("x", "snowy"),
            Err(ClaimItemError::ClaimedByOther { by }) if by == plume("tawny")
        ));
    }

    #[test]
    fn a_lapsed_claim_frees_the_item() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        world.clock.advance(Duration::from_secs(61));

        assert_eq!(
            world.board().unwrap(),
            vec![("x".to_owned(), ItemState::Open)]
        );
        world.claim("x", "snowy").unwrap();
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::ClaimedByOther { by }) if by == plume("snowy")
        ));
    }

    #[test]
    fn the_builder_cannot_verify_their_own_work() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.add("verify-x", Task::Verify(name("x"))).unwrap();
        world.claim("x", "tawny").unwrap();
        world.act("x", "tawny", ClaimAction::Complete).unwrap();

        assert!(matches!(
            world.claim("verify-x", "tawny"),
            Err(ClaimItemError::OwnWork)
        ));
        world.claim("verify-x", "snowy").unwrap();
    }

    #[test]
    fn claiming_reports_missing_and_done_items() {
        let world = World::new();
        assert!(matches!(
            world.claim("x", "tawny"),
            Err(ClaimItemError::NotFound)
        ));

        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        world.act("x", "tawny", ClaimAction::Complete).unwrap();
        assert!(matches!(
            world.claim("x", "snowy"),
            Err(ClaimItemError::AlreadyDone)
        ));
    }

    #[test]
    fn claiming_retries_lost_races_then_gives_up() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();

        world.store.lose_next_updates(2);
        world.claim("x", "tawny").unwrap();

        world.store.lose_next_updates(3);
        assert!(matches!(
            world.claim("x", "tawny"),
            Err(ClaimItemError::Contended)
        ));
    }

    #[test]
    fn claiming_reports_an_unavailable_store() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.store.set_unavailable(true);
        assert!(matches!(
            world.claim("x", "tawny"),
            Err(ClaimItemError::Unavailable(_))
        ));
    }

    #[test]
    fn a_plume_that_holds_an_item_is_assigned_the_same_one() {
        let world = World::new();
        world.add_here("a", Task::Work);
        world.add_here("b", Task::Work);

        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("a"));
        let claimed = world.get("a").unwrap();
        world.clock.advance(Duration::from_secs(30));
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("a"));
        assert_eq!(world.get("a").unwrap(), claimed);
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("b"));
        assert_eq!(world.assign("barn").unwrap(), None);
    }

    #[test]
    fn a_finished_or_given_up_item_is_not_assigned_to_the_plume_again() {
        let world = World::new();
        world.add_here("a", Task::Work);
        world.add_here("b", Task::Work);
        world.add_here("verify-a", Task::Verify(name("a")));

        world.assign("tawny").unwrap();
        world.act("a", "tawny", ClaimAction::Complete).unwrap();
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("b"));
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("verify-a"));

        let split = ClaimAction::Release(ReleaseReason::Split);
        world.act("b", "tawny", split).unwrap();
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("b"));

        let give_up = ClaimAction::Release(ReleaseReason::GaveUp);
        world.act("b", "tawny", give_up).unwrap();
        assert_eq!(world.assign("tawny").unwrap(), None);
        world.claim("b", "tawny").unwrap();
    }

    #[test]
    fn an_item_lost_to_another_plume_is_passed_over_for_the_rest() {
        let world = World::new();
        world.add_here("a", Task::Work);
        world.add_here("b", Task::Work);

        world.store.lose_next_updates(1);
        assert_eq!(world.assign("tawny").unwrap().as_deref(), Some("b"));
        world.store.lose_next_updates(2);
        assert_eq!(world.assign("snowy").unwrap().as_deref(), Some("a"));
    }

    #[test]
    fn assigning_an_item_reports_contention_and_an_unavailable_store() {
        let world = World::new();
        world.add_here("a", Task::Work);
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.assign("tawny"),
            Err(AssignItemError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.assign("tawny"),
            Err(AssignItemError::Unavailable(_))
        ));
    }

    #[test]
    fn renew_release_and_complete() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();

        world.clock.advance(Duration::from_secs(50));
        world.act("x", "tawny", ClaimAction::Renew).unwrap();
        world.clock.advance(Duration::from_secs(50));
        world
            .act("x", "tawny", ClaimAction::Release(ReleaseReason::GaveUp))
            .unwrap();
        assert_eq!(
            world.board().unwrap(),
            vec![("x".to_owned(), ItemState::Open)]
        );

        world.claim("x", "snowy").unwrap();
        world.act("x", "snowy", ClaimAction::Complete).unwrap();
        assert!(matches!(
            world.board().unwrap().as_slice(),
            [(_, ItemState::Done(done))] if done.by == plume("snowy")
        ));
    }

    #[test]
    fn a_paused_plume_keeps_its_item_until_the_limit() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        world.act("x", "tawny", ClaimAction::Pause).unwrap();
        world.clock.advance(Duration::from_hours(5));
        world.act("x", "tawny", ClaimAction::Pause).unwrap();
        assert!(matches!(
            world.claim("x", "snowy"),
            Err(ClaimItemError::ClaimedByOther { .. })
        ));
        world.clock.advance(Duration::from_hours(3));
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Pause),
            Err(ActOnClaimError::LeaseExpired)
        ));
        world.claim("x", "snowy").unwrap();
    }

    #[test]
    fn acting_on_a_claim_reports_every_refusal() {
        let world = World::new();
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::NotFound)
        ));

        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Complete),
            Err(ActOnClaimError::NotClaimed)
        ));

        world.claim("x", "tawny").unwrap();
        world.clock.advance(Duration::from_secs(60));
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::LeaseExpired)
        ));

        world.claim("x", "tawny").unwrap();
        world.act("x", "tawny", ClaimAction::Complete).unwrap();
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Release(ReleaseReason::GaveUp)),
            Err(ActOnClaimError::AlreadyDone)
        ));
    }

    #[test]
    fn acting_on_a_claim_retries_lost_races_then_gives_up() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();

        world.store.lose_next_updates(3);
        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::Contended)
        ));
    }

    #[test]
    fn acting_on_a_claim_reports_an_unavailable_store() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        world.store.set_unavailable(true);

        assert!(matches!(
            world.act("x", "tawny", ClaimAction::Renew),
            Err(ActOnClaimError::Unavailable(_))
        ));
        assert!(matches!(world.board(), Err(ListBoardError::Unavailable(_))));
    }

    #[test]
    fn a_holder_adds_notes_and_submits_without_changing_its_claim() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();
        let claimed = world.get("x").unwrap();
        world.clock.advance(Duration::from_secs(10));

        world.save_progress("x", "tawny").unwrap();
        world.store.lose_next_updates(2);
        world.save_progress("x", "tawny").unwrap();
        world.submit("x", "tawny", "First try.").unwrap();
        world.store.lose_next_updates(2);
        world.submit("x", "tawny", "Tokens now rotate.").unwrap();

        assert_eq!(world.get("x").unwrap(), claimed);
        let detail = block_on(world.store.detail(&name("x"))).unwrap().unwrap();
        assert_eq!(detail.progress.len(), 2);
        assert_eq!(detail.progress[0].by, plume("tawny"));
        assert_eq!(detail.progress[0].at, UnixMillis::new(10_000));
        let result = detail.result.unwrap();
        assert_eq!(result.summary.as_str(), "Tokens now rotate.");
        assert!(result.final_commit.is_some());
        assert_eq!(result.check_output, None);
    }

    #[test]
    fn saving_progress_reports_every_refusal() {
        let world = World::new();
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::NotFound)
        ));
        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::NotClaimed)
        ));
        world.claim("x", "tawny").unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        world.clock.advance(Duration::from_secs(60));
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::LeaseExpired)
        ));
        world.claim("x", "snowy").unwrap();
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::ClaimedByOther { by }) if by == plume("snowy")
        ));
        world.act("x", "snowy", ClaimAction::Complete).unwrap();
        assert!(matches!(
            world.save_progress("x", "tawny"),
            Err(SaveProgressError::AlreadyDone)
        ));
    }

    #[test]
    fn submitting_reports_every_refusal() {
        let world = World::new();
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::NotFound)
        ));
        world.add("x", Task::Work).unwrap();
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::NotClaimed)
        ));
        world.claim("x", "tawny").unwrap();
        world.store.lose_next_updates(3);
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::Contended)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        world.clock.advance(Duration::from_secs(60));
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::LeaseExpired)
        ));
        world.claim("x", "snowy").unwrap();
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::ClaimedByOther { by }) if by == plume("snowy")
        ));
        world.act("x", "snowy", ClaimAction::Complete).unwrap();
        assert!(matches!(
            world.submit("x", "tawny", "Done."),
            Err(SubmitItemError::AlreadyDone)
        ));
    }
}
