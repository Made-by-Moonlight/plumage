#[cfg(test)]
mod curation {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AddItem, AskQuestion, AssignItem, ClaimItem, ClaimItemError, DeleteItems, DeleteItemsError,
        EditItem, EditItemError, GetItem, ItemStore as _, ListBoard, NewItem, WithdrawItem,
        WithdrawItemError,
    };
    use plumage_backend_domain::{
        Asking, Assignee, Brief, DefaultChecks, Item, ItemChanges, Lease, Links, Listing,
        Statement, Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::ItemField;
    use plumage_kernel::{
        CheckCommand, Choices, CommitId, ItemName, Outcome, PlumeName, Remark, RepoName, Title,
        UnixMillis,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn name(raw: &str) -> ItemName {
        raw.parse().unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        raw.parse().unwrap()
    }

    fn reason() -> Remark {
        "Its checks cannot run on the roost.".parse().unwrap()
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

        fn add(&self, raw: &str, needs: &[&str]) {
            let add = AddItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &DefaultChecks::default(),
            };
            let new = NewItem {
                name: name(raw),
                title: Title::parse("Greet the reader").unwrap(),
                task: Task::Work,
                level: plumage_kernel::ItemLevel::Standard,
                tags: BTreeSet::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("Readers are greeted.").unwrap()),
                    repo: Some(RepoName::parse("plumage").unwrap()),
                    checks: vec![CheckCommand::parse("just test").unwrap()],
                    ..Brief::default()
                },
                links: Links {
                    needs: needs.iter().map(|need| name(need)).collect(),
                    ..Links::default()
                },
            };
            block_on(add.run(new)).unwrap();
        }

        fn tag(&self, raw: &str, tag: &str) {
            let stored = block_on(self.store.get(&name(raw))).unwrap().unwrap();
            let mut item = stored.item;
            item.tags.insert(tag.parse().unwrap());
            block_on(self.store.update(&item, stored.revision)).unwrap();
        }

        fn withdrawn(&self, raw: &str) -> bool {
            let stored = block_on(self.store.get(&name(raw))).unwrap().unwrap();
            stored.item.withdrawn.is_some()
        }

        fn claim(&self, raw: &str, who: &str) -> Result<(), ClaimItemError> {
            let claim = ClaimItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            block_on(claim.run(&name(raw), &plume(who))).map(drop)
        }

        fn withdraw(&self, raw: &str, who: &str) -> Result<(), WithdrawItemError> {
            let withdraw = WithdrawItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(withdraw.run(&name(raw), &plume(who), &reason())).map(drop)
        }

        fn edit(&self, raw: &str, who: &str, changes: &ItemChanges) -> Result<(), EditItemError> {
            let edit = EditItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(edit.run(&name(raw), &plume(who), changes)).map(drop)
        }

        fn delete(&self, raws: &[&str]) -> Result<(), DeleteItemsError> {
            let names = raws.iter().map(|raw| name(raw)).collect();
            block_on(DeleteItems { store: &self.store }.run(&names))
        }

        fn assign(&self, who: &str) -> Option<String> {
            let assign = AssignItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            let assignee = Assignee {
                craft: None,
                plume: plume(who),
                repos: [RepoName::parse("plumage").unwrap()].into(),
                tags: BTreeSet::new(),
                explains_questions: true,
            };
            let given = block_on(assign.run(&assignee)).unwrap();
            given.map(|item| item.name.to_string())
        }
    }

    fn checks(raw: &str) -> ItemChanges {
        ItemChanges {
            checks: Some(vec![CheckCommand::parse(raw).unwrap()]),
            ..ItemChanges::default()
        }
    }

    #[test]
    fn a_withdrawn_item_stays_but_neither_it_nor_what_needs_it_is_handed_out() {
        let world = World::new();
        world.add("first", &[]);
        world.add("second", &["first"]);
        world.withdraw("first", "kit").unwrap();
        world.withdraw("first", "kit").unwrap();
        assert_eq!(world.assign("tawny"), None);
        assert!(matches!(
            world.claim("first", "tawny"),
            Err(ClaimItemError::Withdrawn { by }) if by == plume("kit")
        ));
        let list = ListBoard {
            store: &world.store,
            clock: &world.clock,
        };
        let board = block_on(list.run()).unwrap();
        assert_eq!(board.items.len(), 2);
        assert_eq!(
            board.waits_on_withdrawn.get(&name("second")),
            Some(&vec![name("first")])
        );
        let get = GetItem {
            store: &world.store,
            clock: &world.clock,
        };
        let view = block_on(get.run(&name("second"))).unwrap();
        assert_eq!(view.waits_on_withdrawn, [name("first")]);
        let first = block_on(get.run(&name("first"))).unwrap();
        let withdrawal = first.detail.item.withdrawn.unwrap();
        assert_eq!((withdrawal.by, withdrawal.reason), (plume("kit"), reason()));
        assert!(matches!(
            world.edit("first", "kit", &checks("just check")),
            Err(EditItemError::Withdrawn { .. })
        ));
    }

    #[test]
    fn only_an_item_that_nobody_holds_is_withdrawn_or_edited() {
        let world = World::new();
        world.add("first", &[]);
        world.claim("first", "tawny").unwrap();
        assert!(matches!(
            world.withdraw("first", "tawny"),
            Err(WithdrawItemError::HeldBy { by }) if by == plume("tawny")
        ));
        assert!(matches!(
            world.edit("first", "tawny", &checks("true")),
            Err(EditItemError::HeldBy { .. })
        ));
        world.clock.advance(Duration::from_mins(2));
        world.edit("first", "kit", &checks("just check")).unwrap();
        assert!(matches!(
            world.withdraw("nothing", "kit"),
            Err(WithdrawItemError::NotFound)
        ));
        assert!(matches!(
            world.edit("nothing", "kit", &checks("true")),
            Err(EditItemError::NotFound)
        ));
    }

    #[test]
    fn an_edit_is_recorded_with_who_made_it_and_when_and_needs_must_exist() {
        let world = World::new();
        world.add("first", &[]);
        world.add("second", &[]);
        world.clock.set(UnixMillis::new(7_000));
        let needs = ItemChanges {
            needs: Some([name("ghost")].into()),
            ..ItemChanges::default()
        };
        assert!(matches!(
            world.edit("second", "kit", &needs),
            Err(EditItemError::UnknownLinkedItem(ghost)) if ghost == name("ghost")
        ));
        let itself = ItemChanges {
            needs: Some([name("second")].into()),
            ..ItemChanges::default()
        };
        assert!(matches!(
            world.edit("second", "kit", &itself),
            Err(EditItemError::NeedsItself)
        ));
        let changes = ItemChanges {
            needs: Some([name("first")].into()),
            ..checks("mise exec -- just test")
        };
        world.edit("second", "kit", &changes).unwrap();
        world.edit("second", "kit", &changes).unwrap();
        let detail = block_on(world.store.detail(&name("second")))
            .unwrap()
            .unwrap();
        assert_eq!(detail.edits.len(), 1, "the same edit again is not recorded");
        let edit = &detail.edits[0];
        assert_eq!((&edit.by, edit.at), (&plume("kit"), UnixMillis::new(7_000)));
        let fields: Vec<ItemField> = edit.changes.iter().map(|one| one.field).collect();
        assert_eq!(fields, [ItemField::Checks, ItemField::Needs]);
        assert_eq!(edit.changes[0].was, ["just test"]);
        assert_eq!(detail.item.links.needs, [name("first")].into());
    }

    #[test]
    fn a_verification_is_given_neither_checks_nor_an_outcome() {
        let world = World::new();
        world.add("first", &[]);
        let verification = Item::new(
            name("verify-first"),
            Title::parse("Verify: Greet the reader").unwrap(),
            Task::Verify(name("first")),
            BTreeSet::new(),
            Brief::default(),
            Links::default(),
            UnixMillis::new(0),
        )
        .unwrap();
        block_on(world.store.insert(&verification)).unwrap();
        assert!(matches!(
            world.edit("verify-first", "kit", &checks("just test")),
            Err(EditItemError::ChecksOnVerification)
        ));
        let outcome = ItemChanges {
            outcome: Some(Outcome::parse("Something.").unwrap()),
            ..ItemChanges::default()
        };
        assert!(matches!(
            world.edit("verify-first", "kit", &outcome),
            Err(EditItemError::OutcomeOnVerification)
        ));
    }

    #[test]
    fn edits_and_withdrawals_try_again_and_say_when_the_board_is_away() {
        let world = World::new();
        world.add("first", &[]);
        world.store.lose_next_updates(1);
        world.edit("first", "kit", &checks("just check")).unwrap();
        world.store.lose_next_updates(10);
        assert!(matches!(
            world.edit("first", "kit", &checks("just lint")),
            Err(EditItemError::Contended)
        ));
        assert!(matches!(
            world.withdraw("first", "kit"),
            Err(WithdrawItemError::Contended)
        ));
        assert!(matches!(
            world.delete(&["first"]),
            Err(DeleteItemsError::Contended)
        ));
        world.store.lose_next_updates(0);
        world.store.set_unavailable(true);
        assert!(matches!(
            world.edit("first", "kit", &checks("x")),
            Err(EditItemError::Unavailable(_))
        ));
        assert!(matches!(
            world.withdraw("first", "kit"),
            Err(WithdrawItemError::Unavailable(_))
        ));
        assert!(matches!(
            world.delete(&["first"]),
            Err(DeleteItemsError::Unavailable(_))
        ));
    }

    #[test]
    fn only_items_never_claimed_are_deleted_and_what_needs_them_goes_with_them() {
        let world = World::new();
        world.add("first", &[]);
        world.add("second", &["first"]);
        world.add("taken", &[]);
        assert!(matches!(
            world.delete(&["first"]),
            Err(DeleteItemsError::NeededBy { item, by }) if item == name("first") && by == [name("second")]
        ));
        assert!(matches!(
            world.delete(&["ghost"]),
            Err(DeleteItemsError::NotFound(ghost)) if ghost == name("ghost")
        ));
        world.claim("taken", "tawny").unwrap();
        world.clock.advance(Duration::from_mins(5));
        assert!(matches!(
            world.delete(&["taken"]),
            Err(DeleteItemsError::HasHistory { item }) if item == name("taken")
        ));
        world.delete(&["first", "second"]).unwrap();
        let left = block_on(world.store.list()).unwrap();
        let names: Vec<&str> = left.iter().map(|one| one.item.name.as_str()).collect();
        assert_eq!(names, ["taken"]);
    }

    #[test]
    fn a_withdrawn_item_once_claimed_is_removed_from_the_board_and_keeps_its_history() {
        let world = World::new();
        world.add("taken", &[]);
        world.add("needy", &["taken"]);
        world.claim("taken", "tawny").unwrap();
        world.clock.advance(Duration::from_mins(5));
        world.withdraw("taken", "kit").unwrap();
        assert!(matches!(
            world.delete(&["taken"]),
            Err(DeleteItemsError::NeededBy { item, by }) if item == name("taken") && by == [name("needy")]
        ));
        world.delete(&["needy"]).unwrap();
        world.delete(&["taken"]).unwrap();
        world.delete(&["taken"]).unwrap();
        let board = block_on(
            plumage_backend_app::ListBoard {
                store: &world.store,
                clock: &world.clock,
            }
            .run(),
        )
        .unwrap();
        assert_eq!(board.items.len(), 0);
        let kept = block_on(world.store.list()).unwrap();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].item.listing == Listing::Removed && kept[0].item.claimed_before);
    }

    #[test]
    fn a_withdrawn_item_goes_after_the_item_that_needed_it_was_removed_first() {
        let world = World::new();
        world.add("first", &[]);
        world.add("second", &["first"]);
        for raw in ["first", "second"] {
            world.claim(raw, "tawny").unwrap();
            world.clock.advance(Duration::from_mins(5));
            world.withdraw(raw, "kit").unwrap();
        }
        world.delete(&["second"]).unwrap();
        world.delete(&["first"]).unwrap();
        let kept = block_on(world.store.list()).unwrap();
        assert!(kept.iter().all(|one| one.item.listing == Listing::Removed));
    }

    #[test]
    fn removing_a_claimed_and_an_unclaimed_item_together_hides_one_and_deletes_the_other() {
        let world = World::new();
        world.add("first", &[]);
        world.add("second", &["first"]);
        world.claim("first", "tawny").unwrap();
        world.clock.advance(Duration::from_mins(5));
        world.withdraw("first", "kit").unwrap();
        world.delete(&["first", "second"]).unwrap();
        let kept = block_on(world.store.list()).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].item.name, name("first"));
        assert_eq!(kept[0].item.listing, Listing::Removed);
    }

    #[test]
    fn an_item_waiting_for_an_answer_or_done_is_not_withdrawn_or_edited() {
        let world = World::new();
        world.add("asked", &[]);
        world.claim("asked", "tawny").unwrap();
        let ask = AskQuestion {
            store: &world.store,
            clock: &world.clock,
        };
        let asking = Asking {
            statement: Statement {
                question: "Hello or hi?".parse().unwrap(),
                why_it_matters: "It shows first.".parse().unwrap(),
                facts: "Both are used.".parse().unwrap(),
                choices: Choices::default(),
            },
            so_far: None,
            branch: None,
            commit: Some(CommitId::parse(&"c".repeat(40)).unwrap()),
        };
        let asked = block_on(ask.run(&name("asked"), &plume("tawny"), &asking, None)).unwrap();
        assert!(matches!(
            world.withdraw("asked", "kit"),
            Err(WithdrawItemError::AwaitsAnswer { question }) if question == asked.id
        ));
        assert!(matches!(
            world.edit("asked", "kit", &checks("x")),
            Err(EditItemError::AwaitsAnswer { .. })
        ));
        world.add("first", &[]);
        let mut stored = block_on(world.store.get(&name("first"))).unwrap().unwrap();
        stored.item.state =
            plumage_backend_domain::ItemState::Done(plumage_backend_domain::Completion {
                craft: None,
                by: plume("tawny"),
                at: UnixMillis::new(1),
                verdict: None,
            });
        block_on(world.store.update(&stored.item, stored.revision)).unwrap();
        assert!(matches!(
            world.withdraw("first", "kit"),
            Err(WithdrawItemError::AlreadyDone)
        ));
        assert!(matches!(
            world.edit("first", "kit", &checks("x")),
            Err(EditItemError::AlreadyDone)
        ));
        assert_eq!(
            WithdrawItemError::AlreadyDone.to_string(),
            "this item is done and merged"
        );
    }

    #[test]
    fn done_work_that_waits_to_be_merged_can_be_withdrawn_and_keeps_its_history() {
        let world = World::new();
        world.add("first", &[]);
        let mut stored = block_on(world.store.get(&name("first"))).unwrap().unwrap();
        stored.item.state =
            plumage_backend_domain::ItemState::Done(plumage_backend_domain::Completion {
                craft: None,
                by: plume("tawny"),
                at: UnixMillis::new(1),
                verdict: None,
            });
        stored.item.claimed_before = true;
        stored.item.merge_wait = Some(Box::new(plumage_kernel::MergeWait {
            why: "guarded".parse().unwrap(),
            pull_request: "https://forge.test/pull/1".parse().unwrap(),
            gate: None,
        }));
        block_on(world.store.update(&stored.item, stored.revision)).unwrap();

        world.withdraw("first", "kit").unwrap();

        let after = block_on(world.store.get(&name("first")))
            .unwrap()
            .unwrap()
            .item;
        assert!(matches!(
            after.state,
            plumage_backend_domain::ItemState::Done(_)
        ));
        assert!(after.claimed_before);
        assert_eq!(after.merge_wait, None);
        assert_eq!(after.withdrawn.unwrap().by, plume("kit"));
    }

    #[test]
    fn the_board_lists_removed_done_work_withdrawn_for_a_closed_pull_request_apart_from_its_items()
    {
        let world = World::new();
        for raw in ["closed", "other"] {
            world.add(raw, &[]);
            let mut stored = block_on(world.store.get(&name(raw))).unwrap().unwrap();
            stored.item.state =
                plumage_backend_domain::ItemState::Done(plumage_backend_domain::Completion {
                    craft: None,
                    by: plume("tawny"),
                    at: UnixMillis::new(1),
                    verdict: None,
                });
            stored.item.claimed_before = true;
            stored.item.merge_wait = Some(Box::new(plumage_kernel::MergeWait {
                why: "guarded".parse().unwrap(),
                pull_request: "https://forge.test/pull/1".parse().unwrap(),
                gate: None,
            }));
            block_on(world.store.update(&stored.item, stored.revision)).unwrap();
        }
        let withdraw = WithdrawItem {
            store: &world.store,
            clock: &world.clock,
        };
        block_on(withdraw.run(
            &name("closed"),
            &plume("kit"),
            &Remark::pull_request_closed(),
        ))
        .unwrap();
        world.withdraw("other", "kit").unwrap();
        let listed = || {
            block_on(
                ListBoard {
                    store: &world.store,
                    clock: &world.clock,
                }
                .run(),
            )
            .unwrap()
        };
        assert_eq!(listed().removed_after_closed_pull, []);

        world.delete(&["closed", "other"]).unwrap();

        let board = listed();
        assert_eq!(board.items.len(), 0);
        assert_eq!(board.removed_after_closed_pull, [name("closed")]);
    }

    #[test]
    fn withdrawing_work_takes_off_the_follow_up_that_waited_for_it_and_only_that() {
        let world = World::new();
        world.add("page", &[]);
        world.add("other-page", &[]);
        world.add("follow-up", &["page"]);
        world.tag("follow-up", "small-differences");
        world.add("plain", &["page"]);

        world.withdraw("other-page", "kit").unwrap();
        assert!(!world.withdrawn("follow-up"));

        world.withdraw("page", "kit").unwrap();

        assert!(world.withdrawn("follow-up"));
        assert!(!world.withdrawn("plain"));
    }
}
