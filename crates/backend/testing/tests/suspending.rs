#[cfg(test)]
mod suspending {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        ActOnClaim, ActOnClaimError, AddItem, AssignItem, ChatStore, ClaimAction, ClaimItem,
        ClaimItemError, EditItem, GetItem, ItemStore, ListBoard, NewItem, ReportChecks,
        SayInProject, Submission, SubmitItem, SuspendProject, SuspendProjectError, Suspended,
        TakeWork, UnsuspendProject, UnsuspendProjectError, WithdrawItem,
    };
    use plumage_backend_domain::{
        Assignee, Backlog, Brief, CheckRuns, DefaultChecks, Item, ItemChanges, ItemState, Lease,
        Links, PauseLimit, Task, Term,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore, suspension_contract};
    use plumage_kernel::{
        CommitId, ItemName, Outcome, PlumeName, Project, ProjectId, Prose, ReleaseReason, RepoName,
        Suspension, Title, UnixMillis, Verdict, Work, WorkId, WorkState,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };
    const DAY: Duration = Duration::from_hours(24);

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn project(raw: &str) -> ProjectId {
        ProjectId::parse(raw).unwrap()
    }

    fn commit() -> CommitId {
        CommitId::parse(&"a".repeat(40)).unwrap()
    }

    fn assignee(raw: &str) -> Assignee {
        Assignee {
            plume: plume(raw),
            repos: [RepoName::parse("shared").unwrap()].into(),
            tags: BTreeSet::new(),
            explains_questions: true,
            craft: None,
        }
    }

    struct World {
        store: InMemoryItemStore,
        clock: FixedClock,
    }

    impl World {
        fn new() -> Self {
            let world = Self {
                store: InMemoryItemStore::new(),
                clock: FixedClock::at(UnixMillis::new(1_000)),
            };
            for id in ["finch", "wren"] {
                block_on(world.store.add_project(&Project {
                    id: project(id),
                    title: Title::parse(id).unwrap(),
                    created_at: UnixMillis::new(1),
                    suspended: None,
                }))
                .unwrap();
            }
            world
        }

        fn add_linked(&self, raw: &str, of: &str, links: Links) {
            self.clock.advance(Duration::from_millis(1));
            let add = AddItem {
                store: &self.store,
                clock: &self.clock,
                default_checks: &DefaultChecks::default(),
            };
            block_on(add.run(NewItem {
                name: name(raw),
                title: Title::parse("Sing").unwrap(),
                task: Task::Work,
                tags: BTreeSet::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("It sings.").unwrap()),
                    repo: Some(RepoName::parse("shared").unwrap()),
                    ..Brief::default()
                },
                links: Links {
                    project: Some(project(of)),
                    ..links
                },
                level: plumage_kernel::ItemLevel::Standard,
            }))
            .unwrap();
        }

        fn add(&self, raw: &str, of: &str) {
            self.add_linked(raw, of, Links::default());
        }

        fn add_needing(&self, raw: &str, of: &str, need: &str) {
            self.add_linked(
                raw,
                of,
                Links {
                    needs: [name(need)].into(),
                    ..Links::default()
                },
            );
        }

        fn suspend(&self, id: &str, ends_sessions: bool) -> Result<Suspended, SuspendProjectError> {
            let suspend = SuspendProject {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(suspend.run(&project(id), &plume("tawny"), ends_sessions))
        }

        fn unsuspend(&self, id: &str) -> Result<Option<Suspension>, UnsuspendProjectError> {
            let unsuspend = UnsuspendProject {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(unsuspend.run(&project(id), &plume("tawny")))
        }

        fn assign(&self, who: &str) -> Option<String> {
            let assign = AssignItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            block_on(assign.run(&assignee(who)))
                .unwrap()
                .map(|item| item.name.to_string())
        }

        fn claim(&self, raw: &str, who: &str) -> Result<Item, ClaimItemError> {
            let claim = ClaimItem {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
            };
            block_on(claim.run(&name(raw), &plume(who)))
        }

        fn act(&self, raw: &str, who: &str, action: ClaimAction) -> Result<Item, ActOnClaimError> {
            let act = ActOnClaim {
                store: &self.store,
                clock: &self.clock,
                lease: LEASE,
                pause_limit: PauseLimit {
                    most: Duration::from_hours(8),
                },
            };
            block_on(act.run(&name(raw), &plume(who), action))
        }

        fn submit(&self, raw: &str, who: &str, verdict: Option<Verdict>) -> Option<ItemName> {
            let submission = Submission {
                summary: Prose::parse("Done.").unwrap(),
                final_commit: Some(commit()),
                verdict,
                results: None,
            };
            let submit = SubmitItem {
                store: &self.store,
                clock: &self.clock,
            };
            block_on(submit.run(&name(raw), &plume(who), &submission)).unwrap()
        }

        fn hand_in(&self, raw: &str, who: &str) -> String {
            self.submit(raw, who, None);
            let report = ReportChecks {
                store: &self.store,
                clock: &self.clock,
            };
            let runs = CheckRuns::new(Vec::new()).unwrap();
            let reported =
                block_on(report.run(&name(raw), &plume(who), Some(&commit()), &runs, None));
            reported.unwrap().verification.unwrap().to_string()
        }

        fn item(&self, raw: &str) -> Item {
            block_on(self.store.get(&name(raw))).unwrap().unwrap().item
        }

        fn has_landed(&self, raw: &str) -> bool {
            let all = block_on(self.store.list()).unwrap();
            Backlog::new(all.iter().map(|stored| &stored.item), self.now()).has_landed(&name(raw))
        }

        fn now(&self) -> UnixMillis {
            use plumage_backend_app::Clock as _;
            self.clock.now()
        }

        fn behind(&self, raw: &str) -> Vec<(String, String)> {
            let list = ListBoard {
                store: &self.store,
                clock: &self.clock,
            };
            let board = block_on(list.run()).unwrap();
            let listed = board.waits_on_suspended.get(&name(raw)).cloned();
            let get = GetItem {
                store: &self.store,
                clock: &self.clock,
            };
            let shown = block_on(get.run(&name(raw))).unwrap().waits_on_suspended;
            assert_eq!(listed.unwrap_or_default(), shown);
            shown
                .into_iter()
                .map(|(item, of)| (item.to_string(), of.to_string()))
                .collect()
        }

        fn say(&self, thread: &str) {
            let say = SayInProject {
                store: &self.store,
                clock: &self.clock,
            };
            let words = Prose::parse("How is it going?").unwrap();
            let thread = WorkId::parse(thread).unwrap();
            block_on(say.run(
                &project("finch"),
                Some(&thread),
                &plume("tawny"),
                &words,
                Vec::new(),
            ))
            .unwrap();
        }

        fn thread(&self, raw: &str) {
            block_on(self.store.add_work(&Work {
                id: WorkId::parse(raw).unwrap(),
                project: project("finch"),
                label: Title::parse("Songs").unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            }))
            .unwrap();
        }

        fn designer_takes(&self) -> Option<String> {
            let take = TakeWork {
                store: &self.store,
                clock: &self.clock,
                lease: &LEASE,
            };
            block_on(take.run(&assignee("owl")))
                .unwrap()
                .map(|brief| brief.work.id.to_string())
        }
    }

    #[test]
    fn the_in_memory_store_keeps_the_suspension_contract() {
        let store = InMemoryItemStore::new();
        assert_eq!(
            block_on(suspension_contract::puts_a_project_aside_and_takes_it_up_again(&store)),
            Ok(())
        );
    }

    #[test]
    fn only_the_other_project_of_a_shared_repo_goes_on_and_afterwards_all_does_in_the_same_order() {
        let order = |world: &World| {
            let plumes = ["a", "b", "c", "d"];
            let taken: Vec<Option<String>> = plumes.map(|who| world.assign(who)).into();
            taken
        };
        let filled = || {
            let world = World::new();
            for (raw, of) in [
                ("one", "finch"),
                ("two", "wren"),
                ("three", "finch"),
                ("four", "wren"),
            ] {
                world.add(raw, of);
            }
            let edit = EditItem {
                store: &world.store,
                clock: &world.clock,
            };
            let changes = ItemChanges {
                priority: Some(true),
                ..ItemChanges::default()
            };
            block_on(edit.run(&name("three"), &plume("tawny"), &changes)).unwrap();
            world
        };
        let usual = order(&filled());
        assert_eq!(usual[0].as_deref(), Some("three"));

        let world = filled();
        world.suspend("finch", false).unwrap();
        assert_eq!(world.assign("x").as_deref(), Some("two"));
        world
            .act("two", "x", ClaimAction::Release(ReleaseReason::Split))
            .unwrap();
        assert_eq!(world.assign("x").as_deref(), Some("two"));
        assert_eq!(world.assign("y").as_deref(), Some("four"));
        assert_eq!(world.assign("z"), None);
        for (raw, who) in [("two", "x"), ("four", "y")] {
            world
                .act(raw, who, ClaimAction::Release(ReleaseReason::Split))
                .unwrap();
        }
        world.unsuspend("finch").unwrap();
        assert_eq!(order(&world), usual);
    }

    #[test]
    fn who_suspended_it_and_when_stays_when_it_is_asked_again() {
        let world = World::new();
        let first = world.suspend("finch", false).unwrap();
        assert!(first.began);
        assert_eq!(first.suspension.at, UnixMillis::new(1_000));
        world.clock.advance(DAY);
        let again = world.suspend("finch", false).unwrap();
        assert!(!again.began);
        assert_eq!(again.suspension, first.suspension);
        let ending = world.suspend("finch", true).unwrap();
        assert!(!ending.began && ending.suspension.ends_sessions);
        assert_eq!(ending.suspension.at, first.suspension.at);
        assert_eq!(world.suspend("finch", false).unwrap(), ending);

        assert_eq!(world.unsuspend("finch").unwrap(), Some(ending.suspension));
        assert_eq!(world.unsuspend("finch").unwrap(), None);
        let ended = block_on(world.store.suspensions(&project("finch"))).unwrap();
        assert_eq!(
            ended[0].ended,
            Some((plume("tawny"), UnixMillis::new(1_000).plus(DAY)))
        );
    }

    #[test]
    fn work_under_way_is_finished_and_its_check_waits_until_the_project_goes_on() {
        let world = World::new();
        world.add("song", "finch");
        world.claim("song", "a").unwrap();
        world.suspend("finch", false).unwrap();
        assert_eq!(world.assign("a").as_deref(), Some("song"));
        world.clock.advance(Duration::from_secs(50));
        world.act("song", "a", ClaimAction::Renew).unwrap();
        world.clock.advance(Duration::from_secs(50));

        let check = world.hand_in("song", "a");
        assert_eq!(world.assign("b"), None);
        assert!(matches!(
            world.claim(&check, "b"),
            Err(ClaimItemError::Suspended { by }) if by == plume("tawny")
        ));
        world.unsuspend("finch").unwrap();
        assert_eq!(world.assign("b"), Some(check));
    }

    #[test]
    fn a_check_under_way_is_finished_and_what_it_passes_lands_but_what_it_fails_waits() {
        for (verdict, lands) in [(Verdict::Pass, true), (Verdict::Fail, false)] {
            let world = World::new();
            world.add("song", "finch");
            world.claim("song", "a").unwrap();
            let check = world.hand_in("song", "a");
            world.claim(&check, "b").unwrap();
            world.suspend("finch", false).unwrap();
            let rework = world.submit(&check, "b", Some(verdict));
            assert_eq!(world.has_landed("song"), lands);
            assert_eq!(rework.is_some(), !lands);
            assert_eq!(world.assign("c"), None);
            if let Some(rework) = rework {
                world.unsuspend("finch").unwrap();
                assert_eq!(world.assign("c"), Some(rework.to_string()));
            }
        }
    }

    #[test]
    fn a_piece_given_back_for_the_suspension_is_not_held_against_its_plume() {
        let world = World::new();
        world.add("song", "finch");
        world.claim("song", "a").unwrap();
        world.suspend("finch", true).unwrap();
        let told = world.act("song", "a", ClaimAction::Renew).unwrap();
        assert!(told.suspended.is_some_and(|aside| aside.ends_sessions));
        let release = ClaimAction::Release(ReleaseReason::ProjectSuspended);
        world.act("song", "a", release).unwrap();
        assert_eq!(world.item("song").state, ItemState::Open);
        assert_eq!(world.assign("a"), None);
        world.unsuspend("finch").unwrap();
        assert_eq!(world.assign("a").as_deref(), Some("song"));
    }

    #[test]
    fn other_projects_work_that_needs_suspended_work_names_it_and_does_not_start() {
        let world = World::new();
        world.add("song", "finch");
        world.add_needing("choir", "wren", "song");
        world.add_needing("solo", "finch", "song");
        assert_eq!(world.behind("choir"), Vec::new());
        world.suspend("finch", false).unwrap();
        let named = |raw: &str| vec![(raw.to_owned(), "finch".to_owned())];
        assert_eq!(world.behind("choir"), named("song"));
        assert_eq!(world.behind("solo"), Vec::new());
        assert_eq!(world.assign("a"), None);

        world.unsuspend("finch").unwrap();
        world.claim("song", "a").unwrap();
        world.suspend("finch", false).unwrap();
        assert_eq!(world.behind("choir"), Vec::new());
        let check = world.hand_in("song", "a");
        assert_eq!(world.behind("choir"), named(&check));
    }

    #[test]
    fn no_lease_or_pause_runs_out_meanwhile_and_each_has_as_long_left_afterwards() {
        let world = World::new();
        world.add("song", "finch");
        world.add("tune", "finch");
        world.claim("song", "a").unwrap();
        world.claim("tune", "b").unwrap();
        world.act("tune", "b", ClaimAction::Pause).unwrap();
        world.clock.advance(Duration::from_secs(20));
        world.suspend("finch", false).unwrap();
        world.clock.advance(DAY * 3);

        let seen = world.act("tune", "b", ClaimAction::Pause).unwrap();
        let ItemState::Claimed(claim) = &seen.state else {
            panic!("the pause ran out");
        };
        let Term::Paused { until, .. } = claim.term else {
            panic!("the pause ended");
        };
        let left = Duration::from_hours(8) - Duration::from_secs(20);
        assert_eq!(until.since(world.now()), left);

        world.unsuspend("finch").unwrap();
        world.clock.advance(Duration::from_secs(39));
        world.act("song", "a", ClaimAction::Renew).unwrap();
        world
            .clock
            .advance(left.saturating_sub(Duration::from_secs(40)));
        world.act("tune", "b", ClaimAction::Renew).unwrap();
    }

    #[test]
    fn an_item_moved_out_of_a_suspended_project_goes_on() {
        let world = World::new();
        world.add("song", "finch");
        world.suspend("finch", false).unwrap();
        assert_eq!(world.assign("a"), None);
        let edit = EditItem {
            store: &world.store,
            clock: &world.clock,
        };
        let changes = ItemChanges {
            project: Some(project("wren")),
            ..ItemChanges::default()
        };
        block_on(edit.run(&name("song"), &plume("tawny"), &changes)).unwrap();
        assert_eq!(world.assign("a").as_deref(), Some("song"));
    }

    #[test]
    fn a_held_item_moved_out_of_a_suspended_project_has_as_long_left_as_it_had() {
        let world = World::new();
        world.add("song", "finch");
        world.claim("song", "a").unwrap();
        world.suspend("finch", false).unwrap();
        world.clock.advance(DAY);
        let edit = EditItem {
            store: &world.store,
            clock: &world.clock,
        };
        let changes = ItemChanges {
            project: Some(project("wren")),
            ..ItemChanges::default()
        };
        block_on(edit.run(&name("song"), &plume("tawny"), &changes)).unwrap();
        world.clock.advance(Duration::from_secs(50));
        world.act("song", "a", ClaimAction::Renew).unwrap();
    }

    #[test]
    fn a_person_still_changes_and_withdraws_suspended_work_and_work_added_to_it_waits() {
        let world = World::new();
        world.suspend("finch", false).unwrap();
        world.add("song", "finch");
        assert_eq!(world.assign("a"), None);
        let withdraw = WithdrawItem {
            store: &world.store,
            clock: &world.clock,
        };
        let reason = "Not now.".parse().unwrap();
        block_on(withdraw.run(&name("song"), &plume("tawny"), &reason)).unwrap();
        assert!(world.item("song").withdrawn.is_some());
    }

    #[test]
    fn the_designer_still_answers_a_person_in_a_suspended_project() {
        let world = World::new();
        world.thread("songs");
        world.suspend("finch", false).unwrap();
        assert_eq!(world.designer_takes(), None);
        world.clock.advance(Duration::from_secs(1));
        world.say("songs");
        assert_eq!(world.designer_takes().as_deref(), Some("songs"));
    }

    #[test]
    fn a_plume_cannot_suspend_a_project_or_take_it_up_again() {
        let world = World::new();
        assert_eq!(world.assign("snowy"), None);
        let suspend = SuspendProject {
            store: &world.store,
            clock: &world.clock,
        };
        assert!(matches!(
            block_on(suspend.run(&project("finch"), &plume("snowy"), true)),
            Err(SuspendProjectError::NotAPersonOrDesigner { by }) if by == plume("snowy")
        ));
        let unsuspend = UnsuspendProject {
            store: &world.store,
            clock: &world.clock,
        };
        assert!(matches!(
            block_on(unsuspend.run(&project("finch"), &plume("snowy"))),
            Err(UnsuspendProjectError::NotAPersonOrDesigner { by }) if by == plume("snowy")
        ));
        let designer = plume("kite-for-tawny");
        block_on(suspend.run(&project("finch"), &designer, false)).unwrap();
    }

    #[test]
    fn suspending_says_why_it_failed() {
        let world = World::new();
        assert!(matches!(
            world.suspend("nowhere", false),
            Err(SuspendProjectError::UnknownProject)
        ));
        assert!(matches!(
            world.unsuspend("nowhere"),
            Err(UnsuspendProjectError::UnknownProject)
        ));
        world.store.set_unavailable(true);
        assert!(matches!(
            world.suspend("finch", false),
            Err(SuspendProjectError::Unavailable(_))
        ));
        assert!(matches!(
            world.unsuspend("finch"),
            Err(UnsuspendProjectError::Unavailable(_))
        ));
        world.store.set_unavailable(false);
        world.store.lose_next_suspensions(20);
        assert!(matches!(
            world.suspend("finch", false),
            Err(SuspendProjectError::Contended)
        ));
        world.store.lose_next_suspensions(0);
        world.suspend("finch", false).unwrap();
        world.store.lose_next_suspensions(20);
        assert!(matches!(
            world.unsuspend("finch"),
            Err(UnsuspendProjectError::Contended)
        ));
    }
}
