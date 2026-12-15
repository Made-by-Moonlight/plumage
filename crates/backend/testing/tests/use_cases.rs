#[cfg(test)]
mod board {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        ActOnClaim, ActOnClaimError, AddItem, AddItemError, ClaimAction, ClaimItem, ClaimItemError,
        InsertError, ItemStore, ItemStoreError, ListBoard, ListBoardError, NewItem, Revision,
        UpdateError,
    };
    use plumage_backend_domain::{ItemState, Lease, Task};
    use plumage_backend_testing::{FixedClock, InMemoryItemStore, item_store_contract};
    use plumage_kernel::{ItemName, PlumeName, Title, UnixMillis};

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
        }
    }

    struct World {
        store: InMemoryItemStore,
        clock: FixedClock,
    }

    impl World {
        fn new() -> Self {
            Self {
                store: InMemoryItemStore::new(),
                clock: FixedClock::at(UnixMillis::new(0)),
            }
        }

        fn add(&self, raw: &str, task: Task) -> Result<(), AddItemError> {
            let add = AddItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(add.run(new_item(raw, task))).map(|_| ())
        }

        fn claim(&self, raw: &str, who: &str) -> Result<(), ClaimItemError> {
            let claim = ClaimItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            block_on(claim.run(&name(raw), &plume(who))).map(|_| ())
        }

        fn act(&self, raw: &str, who: &str, action: ClaimAction) -> Result<(), ActOnClaimError> {
            let act = ActOnClaim {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            block_on(act.run(&name(raw), &plume(who), action)).map(|_| ())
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
        let item = plumage_backend_domain::Item::new(
            name("a"),
            Title::parse("t").unwrap(),
            Task::Work,
            BTreeSet::new(),
            UnixMillis::new(0),
        );
        assert!(matches!(
            block_on(store.get(&item.name)),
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
    }

    #[test]
    fn the_fake_store_refuses_duplicates_and_stale_writes() {
        let store = InMemoryItemStore::new();
        let item = plumage_backend_domain::Item::new(
            name("a"),
            Title::parse("t").unwrap(),
            Task::Work,
            BTreeSet::new(),
            UnixMillis::new(0),
        );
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
    fn renew_release_and_complete() {
        let world = World::new();
        world.add("x", Task::Work).unwrap();
        world.claim("x", "tawny").unwrap();

        world.clock.advance(Duration::from_secs(50));
        world.act("x", "tawny", ClaimAction::Renew).unwrap();
        world.clock.advance(Duration::from_secs(50));
        world.act("x", "tawny", ClaimAction::Release).unwrap();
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
            world.act("x", "tawny", ClaimAction::Release),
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
}
