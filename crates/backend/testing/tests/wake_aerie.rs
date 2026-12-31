#[cfg(test)]
mod wake_aerie {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AddItem, AerieStore, AskQuestion, Change, ChatStore, ClaimItem, ItemStore, NewItem,
        SuspendProject, WakeAerie, WakeAerieError, Woke,
    };
    use plumage_backend_domain::{
        Asking, Brief, Completion, DefaultChecks, Item, ItemState, Lease, Links, SCREEN_PIECE_TAG,
        Task, WorkResult,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore};
    use plumage_kernel::{
        AERIE_WAKER, AerieKind, AerieWake, Choices, ItemLevel, ItemName, Outcome, PlumeName,
        Project, ProjectId, Prose, QuestionText, Remark, RepoName, Statement, Title, UnixMillis,
        Verdict, Withdrawal,
    };

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn project() -> ProjectId {
        ProjectId::parse("plumage").unwrap()
    }

    fn item(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn clock() -> FixedClock {
        FixedClock::at(UnixMillis::new(1_000))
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
        store
    }

    fn add(store: &InMemoryItemStore, raw: &str, needs: &[&str], in_project: bool) {
        block_on(
            AddItem {
                store,
                clock: &clock(),
                default_checks: &DefaultChecks::default(),
            }
            .run(NewItem {
                name: item(raw),
                title: Title::parse("Rotate tokens").unwrap(),
                task: Task::Work,
                level: ItemLevel::Standard,
                tags: BTreeSet::new(),
                brief: Brief {
                    outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                    repo: Some(RepoName::parse("made-by-moonlight/plumage").unwrap()),
                    ..Brief::default()
                },
                links: Links {
                    project: in_project.then(project),
                    needs: needs.iter().map(|need| item(need)).collect(),
                    ..Links::default()
                },
            }),
        )
        .unwrap();
    }

    fn ask(store: &InMemoryItemStore, raw: &str, by: &str) {
        block_on(
            ClaimItem {
                store,
                clock: &clock(),
                lease: LEASE,
            }
            .run(&item(raw), &plume(by)),
        )
        .unwrap();
        block_on(
            AskQuestion {
                store,
                clock: &clock(),
            }
            .run(
                &item(raw),
                &plume(by),
                &Asking {
                    statement: Statement {
                        question: QuestionText::parse("Do tokens rotate daily or hourly?").unwrap(),
                        why_it_matters: Prose::parse("Every token needs it.").unwrap(),
                        facts: Prose::parse("Both are used today.").unwrap(),
                        choices: Choices::default(),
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

    fn change(store: &InMemoryItemStore, raw: &str, edit: impl FnOnce(&mut Item)) {
        let mut stored = block_on(store.get(&item(raw))).unwrap().unwrap();
        edit(&mut stored.item);
        block_on(store.update(&stored.item, stored.revision)).unwrap();
    }

    fn withdraw(store: &InMemoryItemStore, raw: &str, by: &str) {
        change(store, raw, |found| {
            found.withdrawn = Some(Withdrawal {
                by: plume(by),
                at: UnixMillis::new(900),
                reason: Remark::parse("Not needed any more.").unwrap(),
            });
        });
    }

    fn give_up(store: &InMemoryItemStore, raw: &str, at: i64) {
        change(store, raw, |found| {
            found.needs_person = true;
            found.given_up_by = [(plume("kite"), UnixMillis::new(at))].into();
        });
    }

    fn look(store: &InMemoryItemStore, clock: &FixedClock) -> Woke {
        block_on(WakeAerie { store, clock }.run()).unwrap()
    }

    fn threads(store: &InMemoryItemStore) -> Vec<plumage_kernel::Work> {
        block_on(store.project_work(&project())).unwrap()
    }

    fn said(store: &InMemoryItemStore) -> Vec<plumage_kernel::ChatMessage> {
        block_on(store.chat_messages(&project(), None)).unwrap()
    }

    fn acts(store: &InMemoryItemStore) -> Vec<plumage_kernel::AerieAct> {
        block_on(store.aerie_acts(&project(), 50)).unwrap()
    }

    #[test]
    fn a_plumes_question_wakes_aerie_once_in_a_thread_holding_only_that_item() {
        let store = stocked();
        add(&store, "rotate", &[], true);
        add(&store, "other", &[], true);
        ask(&store, "rotate", "wren");
        let clock = clock();
        assert_eq!(
            look(&store, &clock),
            Woke {
                sessions: 1,
                settled: 0
            }
        );
        let work = threads(&store);
        assert_eq!(work.len(), 1);
        assert!(work[0].awaited.is_some(), "a designer is asked to answer");
        let messages = said(&store);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].by.as_str(), AERIE_WAKER);
        let text = messages[0].text.as_str();
        assert!(text.contains("rotate"));
        assert!(text.contains("Do tokens rotate daily or hourly?"));
        assert!(!text.contains("other"), "nothing of other items is given");
        let kept = acts(&store);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].kind, AerieKind::AnswerQuestions);
        assert_eq!(look(&store, &clock), Woke::default());
        assert_eq!(said(&store).len(), 1, "the same question wakes it once");
        assert_eq!(acts(&store).len(), 1);
    }

    fn verified(store: &InMemoryItemStore, raw: &str, of: &str, at: i64, said: &str) {
        add(store, raw, &[], true);
        change(store, raw, |found| {
            found.task = Task::Verify(item(of));
            found.state = ItemState::Done(Completion {
                by: plume("finch"),
                at: UnixMillis::new(at),
                verdict: Some(Verdict::Fail),
                craft: None,
            });
        });
        let stored = block_on(store.get(&item(raw))).unwrap().unwrap();
        block_on(store.apply(&[Change {
            result: Some(WorkResult {
                by: Some(plume("finch")),
                summary: Prose::parse(said).unwrap(),
                final_commit: None,
                checked: None,
                results: None,
            }),
            ..Change::to(stored.item, Some(stored.revision))
        }]))
        .unwrap();
    }

    #[test]
    fn the_session_is_given_the_latest_verdict_on_the_item_or_the_work_it_reworks_and_no_other() {
        let store = stocked();
        add(&store, "first", &[], true);
        add(&store, "rotate", &[], true);
        add(&store, "unrelated", &[], true);
        change(&store, "rotate", |found| {
            found.links.reworks = Some(item("first"));
        });
        verified(
            &store,
            "check-first",
            "first",
            100,
            "Old verdict on the first try.",
        );
        verified(
            &store,
            "check-unrelated",
            "unrelated",
            900,
            "Verdict on something else.",
        );
        ask(&store, "rotate", "wren");
        look(&store, &clock());
        let text = said(&store).remove(0).text;
        assert!(text.as_str().contains("Old verdict on the first try."));
        assert!(!text.as_str().contains("Verdict on something else."));
    }

    #[test]
    fn a_newer_verdict_on_the_item_itself_is_given_before_an_older_one_on_the_work_it_reworks() {
        let store = stocked();
        add(&store, "first", &[], true);
        add(&store, "rotate", &[], true);
        change(&store, "rotate", |found| {
            found.links.reworks = Some(item("first"));
        });
        verified(
            &store,
            "check-first",
            "first",
            100,
            "Old verdict on the first try.",
        );
        verified(
            &store,
            "check-rotate",
            "rotate",
            200,
            "Newer verdict on the rework.",
        );
        ask(&store, "rotate", "wren");
        look(&store, &clock());
        let text = said(&store).remove(0).text;
        assert!(text.as_str().contains("Newer verdict on the rework."));
        assert!(!text.as_str().contains("Old verdict on the first try."));
    }

    #[test]
    fn a_board_with_nothing_to_decide_wakes_nothing() {
        let store = stocked();
        add(&store, "rotate", &[], true);
        assert_eq!(look(&store, &clock()), Woke::default());
        assert_eq!(threads(&store).len(), 0);
        assert_eq!(acts(&store).len(), 0);
    }

    #[test]
    fn an_item_in_no_project_wakes_nothing() {
        let store = stocked();
        add(&store, "rotate", &[], false);
        ask(&store, "rotate", "wren");
        assert_eq!(look(&store, &clock()), Woke::default());
        assert_eq!(threads(&store).len(), 0);
    }

    #[test]
    fn work_given_up_again_and_again_is_let_go_on_by_a_rule_before_aerie_is_woken() {
        let store = stocked();
        add(&store, "rotate", &[], true);
        give_up(&store, "rotate", 100);
        let clock = clock();
        assert_eq!(
            look(&store, &clock),
            Woke {
                sessions: 0,
                settled: 1
            }
        );
        let stored = block_on(store.get(&item("rotate"))).unwrap().unwrap();
        assert!(!stored.item.needs_person, "a rule allowed it again");
        assert_eq!(threads(&store).len(), 0, "no model was woken");
        assert_eq!(acts(&store)[0].kind, AerieKind::GetStuckWorkGoing);
        give_up(&store, "rotate", 200);
        assert_eq!(
            look(&store, &clock),
            Woke {
                sessions: 1,
                settled: 0
            }
        );
        assert!(said(&store)[0].text.as_str().contains("kite"));
        give_up(&store, "rotate", 300);
        assert_eq!(
            look(&store, &clock).sessions,
            1,
            "a new fault is a new event"
        );
        assert_eq!(threads(&store).len(), 2);
    }

    #[test]
    fn work_waiting_on_withdrawn_work_wakes_aerie_with_events_on_the_same_item_together() {
        let store = stocked();
        add(&store, "base", &[], true);
        add(&store, "next", &["base"], true);
        withdraw(&store, "base", "sam");
        give_up(&store, "next", 100);
        block_on(store.keep_aerie_wake(
            &project(),
            &AerieWake {
                key: "retry:next".to_owned(),
                at: UnixMillis::new(1),
                session: false,
            },
        ))
        .unwrap();
        assert_eq!(
            look(&store, &clock()),
            Woke {
                sessions: 1,
                settled: 0
            }
        );
        assert_eq!(threads(&store).len(), 1, "one session for the item");
        let text = said(&store).remove(0).text;
        assert!(text.as_str().contains("withdrawn"));
        assert!(text.as_str().contains("gave it up"));
    }

    #[test]
    fn what_aerie_withdrew_itself_wakes_nothing() {
        let store = stocked();
        add(&store, "base", &[], true);
        add(&store, "next", &["base"], true);
        withdraw(&store, "base", "designer-for-sam");
        assert_eq!(look(&store, &clock()), Woke::default());
        assert_eq!(threads(&store).len(), 0);
    }

    #[test]
    fn a_kind_a_person_turned_off_is_neither_woken_nor_settled() {
        let store = stocked();
        add(&store, "rotate", &[], true);
        add(&store, "stuck", &[], true);
        ask(&store, "rotate", "wren");
        give_up(&store, "stuck", 100);
        block_on(store.set_aerie_allowed(&project(), AerieKind::AnswerQuestions, false)).unwrap();
        block_on(store.set_aerie_allowed(&project(), AerieKind::GetStuckWorkGoing, false)).unwrap();
        assert_eq!(look(&store, &clock()), Woke::default());
        assert_eq!(threads(&store).len(), 0);
        assert_eq!(acts(&store).len(), 0);
        let stored = block_on(store.get(&item("stuck"))).unwrap().unwrap();
        assert!(stored.item.needs_person);
    }

    #[test]
    fn the_projects_limit_for_a_day_keeps_the_rest_for_the_person_until_the_day_ends() {
        let store = stocked();
        for raw in ["one", "two"] {
            add(&store, raw, &[], true);
            ask(&store, raw, "wren");
        }
        block_on(store.set_aerie_limit(&project(), 1)).unwrap();
        let clock = clock();
        assert_eq!(look(&store, &clock).sessions, 1);
        assert_eq!(look(&store, &clock).sessions, 0, "the limit is reached");
        assert_eq!(threads(&store).len(), 1);
        clock.advance(Duration::from_hours(25));
        assert_eq!(look(&store, &clock).sessions, 1, "a new day");
        assert_eq!(threads(&store).len(), 2);
    }

    #[test]
    fn a_limit_of_zero_never_wakes_aerie() {
        let store = stocked();
        add(&store, "rotate", &[], true);
        ask(&store, "rotate", "wren");
        block_on(store.set_aerie_limit(&project(), 0)).unwrap();
        assert_eq!(look(&store, &clock()), Woke::default());
        assert_eq!(threads(&store).len(), 0);
    }

    #[test]
    fn a_question_asked_by_the_designer_acting_for_a_person_wakes_nothing() {
        let store = stocked();
        add(&store, "rotate", &[], true);
        ask(&store, "rotate", "designer-for-sam");
        assert_eq!(look(&store, &clock()), Woke::default());
    }

    #[test]
    fn an_unavailable_board_is_reported() {
        let store = stocked();
        store.set_unavailable(true);
        assert!(matches!(
            block_on(
                WakeAerie {
                    store: &store,
                    clock: &clock()
                }
                .run()
            ),
            Err(WakeAerieError::Unavailable(_))
        ));
    }

    #[test]
    fn a_project_that_is_suspended_wakes_nothing() {
        let store = stocked();
        add(&store, "rotate", &[], true);
        ask(&store, "rotate", "wren");
        block_on(
            SuspendProject {
                store: &store,
                clock: &clock(),
            }
            .run(&project(), &plume("sam"), false),
        )
        .unwrap();
        change(&store, "rotate", |found| found.suspended = None);
        assert_eq!(look(&store, &clock()), Woke::default());
        assert_eq!(threads(&store).len(), 0);
    }

    #[test]
    fn what_a_designer_named_aerie_withdrew_or_asked_wakes_nothing() {
        let store = stocked();
        add(&store, "base", &[], true);
        add(&store, "next", &["base"], true);
        add(&store, "rotate", &[], true);
        withdraw(&store, "base", AERIE_WAKER);
        ask(&store, "rotate", AERIE_WAKER);
        assert_eq!(look(&store, &clock()), Woke::default());
        assert_eq!(threads(&store).len(), 0);
    }

    fn screen_work(store: &InMemoryItemStore, raw: &str) {
        add(store, raw, &[], true);
        change(store, raw, |found| {
            found.brief.reads =
                [RepoName::parse("made-by-moonlight/plumage-design").unwrap()].into();
        });
    }

    fn check_of(store: &InMemoryItemStore, raw: &str, of: &str, at: i64, verdict: Verdict) {
        add(store, raw, &[], true);
        change(store, raw, |found| {
            found.task = Task::Verify(item(of));
            found.state = ItemState::Done(Completion {
                by: plume("finch"),
                at: UnixMillis::new(at),
                verdict: Some(verdict),
                craft: None,
            });
        });
    }

    #[test]
    fn screen_work_that_passed_its_check_wakes_aerie_with_only_the_pictures_to_compare() {
        let store = stocked();
        screen_work(&store, "paint");
        check_of(&store, "paint-check", "paint", 900, Verdict::Pass);
        let clock = clock();
        assert_eq!(
            look(&store, &clock),
            Woke {
                sessions: 1,
                settled: 0
            }
        );
        let messages = said(&store);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].by.as_str(), AERIE_WAKER);
        let text = messages[0].text.as_str();
        assert!(text.contains("paint"));
        assert!(text.contains("kept picture"));
        assert!(text.contains("design's picture"));
        assert!(text.contains("as one piece"));
        assert!(text.contains("screen-differences"));
        assert!(
            !text.contains("No token lives longer than a day."),
            "the outcome of the work is not given"
        );
        let kept = acts(&store);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].kind, AerieKind::PutFixesOnBoard);
        assert_eq!(look(&store, &clock), Woke::default());
        assert_eq!(said(&store).len(), 1, "the same check wakes it once");
    }

    #[test]
    fn work_that_failed_or_reads_no_design_or_is_a_piece_of_aerie_wakes_nothing() {
        let store = stocked();
        screen_work(&store, "failed");
        check_of(&store, "failed-check", "failed", 900, Verdict::Fail);
        add(&store, "plain", &[], true);
        check_of(&store, "plain-check", "plain", 900, Verdict::Pass);
        screen_work(&store, "piece");
        change(&store, "piece", |found| {
            found.tags = [plumage_kernel::Tag::parse(SCREEN_PIECE_TAG).unwrap()].into();
        });
        check_of(&store, "piece-check", "piece", 900, Verdict::Pass);
        assert_eq!(look(&store, &clock()), Woke::default());
        assert_eq!(said(&store).len(), 0);
    }

    #[test]
    fn a_check_passed_over_a_day_ago_wakes_nothing_and_a_turned_off_kind_stays_quiet() {
        let store = stocked();
        screen_work(&store, "old");
        let day = 24 * 60 * 60 * 1000;
        check_of(&store, "old-check", "old", 10, Verdict::Pass);
        let late = FixedClock::at(UnixMillis::new(2 * day));
        assert_eq!(look(&store, &late), Woke::default());
        screen_work(&store, "new");
        check_of(&store, "new-check", "new", 2 * day - 5, Verdict::Pass);
        block_on(store.set_aerie_allowed(&project(), AerieKind::PutFixesOnBoard, false)).unwrap();
        assert_eq!(look(&store, &late), Woke::default());
        assert_eq!(said(&store).len(), 0);
    }
}
