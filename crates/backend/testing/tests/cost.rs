#[cfg(test)]
mod cost {
    use std::collections::BTreeSet;

    use futures_executor::block_on;
    use plumage_backend_app::{
        AddItem, ChatStore, GetItem, GetItemError, ListPlumeCosts, ListPlumeCostsError, ListPrices,
        ListPricesError, NewItem, NewPrice, ReportDesignUsage, ReportDesignUsageError, ReportUsage,
        ReportUsageError, SetPrice, SetPriceError, UsageStore,
    };
    use plumage_backend_domain::{
        Brief, DefaultChecks, DesignUsage, Links, ModelPrice, SessionUsage, Task,
    };
    use plumage_backend_testing::{FixedClock, InMemoryItemStore, usage_store_contract};
    use plumage_kernel::{
        DecisionId, ItemName, Micros, Outcome, PlumeName, Project, ProjectId, SessionCost,
        StepKind, Title, TokenUsage, UnixMillis, Work, WorkId, WorkState,
    };

    fn name(raw: &str) -> ItemName {
        ItemName::parse(raw).unwrap()
    }

    fn world() -> (InMemoryItemStore, FixedClock) {
        let store = InMemoryItemStore::new();
        let clock = FixedClock::at(UnixMillis::new(0));
        let add = AddItem {
            store: &store,
            clock: &clock,
            default_checks: &DefaultChecks::default(),
        };
        let brief = plumage_backend_domain::Brief {
            outcome: Some(Outcome::parse("It works.").unwrap()),
            ..plumage_backend_domain::Brief::default()
        };
        block_on(add.run(NewItem {
            name: name("an-item"),
            title: Title::parse("Do the thing").unwrap(),
            task: Task::Work,
            level: plumage_kernel::ItemLevel::Standard,
            tags: BTreeSet::new(),
            brief,
            links: Links::default(),
        }))
        .unwrap();
        (store, clock)
    }

    fn price(input: u64) -> ModelPrice {
        ModelPrice {
            model: "m".to_owned(),
            input: Micros(input),
            output: Micros(0),
            cache_read: Some(Micros(0)),
            cache_write: Some(Micros(0)),
            set_at: UnixMillis::new(1),
        }
    }

    fn run(session: &str, started: i64, tokens: Option<u64>) -> SessionUsage {
        SessionUsage {
            item: name("an-item"),
            plume: PlumeName::parse("wren").unwrap(),
            session: session.to_owned(),
            started_at: UnixMillis::new(started),
            ended_at: None,
            harness: "claude".to_owned(),
            model: Some("m".to_owned()),
            usage: tokens.map(|input| TokenUsage {
                input,
                ..TokenUsage::default()
            }),
        }
    }

    fn view(store: &InMemoryItemStore, clock: &FixedClock) -> plumage_backend_app::ItemView {
        block_on(GetItem { store, clock }.run(&name("an-item"))).unwrap()
    }

    #[test]
    fn the_in_memory_store_keeps_the_usage_store_contract() {
        let store = InMemoryItemStore::new();
        assert_eq!(block_on(usage_store_contract::run(&store)), Ok(()));
    }

    #[test]
    fn an_item_shows_its_cost_summed_over_every_session_that_reported() {
        let (store, clock) = world();
        store.set_price(price(2_000_000));
        let report = ReportUsage { store: &store };
        block_on(report.run(&run("s1", 1, Some(1_000_000)))).unwrap();
        block_on(report.run(&run("s2", 2, Some(500_000)))).unwrap();

        let shown = view(&store, &clock);
        assert_eq!(shown.cost.priced, Micros(3_000_000));
        assert_eq!((shown.cost.not_reported, shown.cost.unpriced), (0, 0));
        assert_eq!(shown.sessions.len(), 2);
    }

    #[test]
    fn an_item_shows_each_step_with_its_kind_ends_who_did_it_and_what_it_cost() {
        let (store, clock) = world();
        store.set_price(price(2_000_000));
        let report = ReportUsage { store: &store };
        let mut built = run("s1", 10, Some(1_000_000));
        built.ended_at = Some(UnixMillis::new(20));
        block_on(report.run(&built)).unwrap();
        block_on(report.run(&run("s2", 30, None))).unwrap();

        let steps = view(&store, &clock).steps;
        let shown: Vec<_> = steps
            .iter()
            .map(|step| {
                (
                    step.kind,
                    step.started_at.get(),
                    step.ended_at.map(UnixMillis::get),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (StepKind::Waiting, 0, None),
                (StepKind::Built, 10, Some(20)),
                (StepKind::Built, 30, None),
            ]
        );
        assert_eq!(steps[1].by, Some(PlumeName::parse("wren").unwrap()));
        assert_eq!(steps[1].harness.as_deref(), Some("claude"));
        assert_eq!(steps[1].model.as_deref(), Some("m"));
        assert_eq!(steps[1].cost, Some(SessionCost::Priced(Micros(2_000_000))));
        assert_eq!(steps[2].cost, Some(SessionCost::NotReported));
    }

    #[test]
    fn a_session_that_reported_nothing_is_not_reported_and_adds_nothing() {
        let (store, clock) = world();
        store.set_price(price(2_000_000));
        let report = ReportUsage { store: &store };
        block_on(report.run(&run("s1", 1, Some(1_000_000)))).unwrap();
        block_on(report.run(&run("s2", 2, None))).unwrap();

        let shown = view(&store, &clock);
        assert_eq!(shown.cost.priced, Micros(2_000_000));
        assert_eq!(shown.cost.not_reported, 1);
        assert_eq!(shown.sessions[1].cost, SessionCost::NotReported);
    }

    #[test]
    fn tokens_of_a_model_with_no_price_are_unpriced() {
        let (store, clock) = world();
        let report = ReportUsage { store: &store };
        block_on(report.run(&run("s1", 1, Some(10)))).unwrap();

        let shown = view(&store, &clock);
        assert_eq!(shown.cost.priced, Micros(0));
        assert_eq!(shown.cost.unpriced, 1);
        assert_eq!(shown.sessions[0].cost, SessionCost::Unpriced);
    }

    #[test]
    fn a_new_price_recomputes_the_cost_of_what_was_reported_before() {
        let (store, clock) = world();
        store.set_price(price(2_000_000));
        let report = ReportUsage { store: &store };
        block_on(report.run(&run("s1", 1, Some(1_000_000)))).unwrap();
        assert_eq!(view(&store, &clock).cost.priced, Micros(2_000_000));

        store.set_price(price(5_000_000));
        assert_eq!(view(&store, &clock).cost.priced, Micros(5_000_000));
    }

    #[test]
    fn reporting_a_run_again_replaces_its_tokens_instead_of_adding_them() {
        let (store, clock) = world();
        store.set_price(price(1_000_000));
        let report = ReportUsage { store: &store };
        block_on(report.run(&run("s1", 1, Some(1_000_000)))).unwrap();
        block_on(report.run(&run("s1", 1, Some(3_000_000)))).unwrap();

        assert_eq!(view(&store, &clock).cost.priced, Micros(3_000_000));
    }

    #[test]
    fn usage_of_an_item_that_does_not_exist_is_refused() {
        let store = InMemoryItemStore::new();
        let report = ReportUsage { store: &store };
        assert!(matches!(
            block_on(report.run(&run("s1", 1, Some(1)))),
            Err(ReportUsageError::NotFound)
        ));
    }

    #[test]
    fn usage_cannot_be_reported_while_the_board_is_unavailable() {
        let (store, clock) = world();
        store.set_unavailable(true);
        let report = ReportUsage { store: &store };
        assert!(matches!(
            block_on(report.run(&run("s1", 1, Some(1)))),
            Err(ReportUsageError::Unavailable(_))
        ));
        let read = block_on(
            GetItem {
                store: &store,
                clock: &clock,
            }
            .run(&name("an-item")),
        );
        assert!(matches!(read, Err(GetItemError::Unavailable(_))));
    }

    fn add(store: &InMemoryItemStore, clock: &FixedClock, item: &str, task: Task, links: Links) {
        let brief = Brief {
            outcome: Some(Outcome::parse("It works.").unwrap()),
            ..Brief::default()
        };
        let add = AddItem {
            store,
            clock,
            default_checks: &DefaultChecks::default(),
        };
        block_on(add.run(NewItem {
            name: name(item),
            title: Title::parse("Do the thing").unwrap(),
            task,
            level: plumage_kernel::ItemLevel::Standard,
            tags: BTreeSet::new(),
            brief,
            links,
        }))
        .unwrap();
    }

    fn run_on(item: &str, session: &str, started: i64, tokens: Option<u64>) -> SessionUsage {
        SessionUsage {
            item: name(item),
            ..run(session, started, tokens)
        }
    }

    fn design_run(work: &str, session: &str, tokens: Option<u64>) -> DesignUsage {
        DesignUsage {
            work: WorkId::parse(work).unwrap(),
            plume: PlumeName::parse("finch").unwrap(),
            session: session.to_owned(),
            started_at: UnixMillis::new(5),
            ended_at: None,
            harness: "claude".to_owned(),
            model: Some("m".to_owned()),
            usage: tokens.map(|input| TokenUsage {
                input,
                ..TokenUsage::default()
            }),
        }
    }

    fn open_works(store: &InMemoryItemStore, ids: &[&str]) {
        let project = ProjectId::parse("plumage").unwrap();
        block_on(store.add_project(&Project {
            id: project.clone(),
            title: Title::parse("Plumage").unwrap(),
            created_at: UnixMillis::new(1),
        }))
        .unwrap();
        for id in ids {
            block_on(store.add_work(&Work {
                id: WorkId::parse(id).unwrap(),
                project: project.clone(),
                label: Title::parse("Some work").unwrap(),
                state: WorkState::Open,
                waiting: None,
                archived: false,
                awaited: None,
            }))
            .unwrap();
        }
    }

    #[test]
    fn what_verified_and_reworked_an_item_is_part_of_its_cost() {
        let (store, clock) = world();
        store.set_price(price(1_000_000));
        let own = Links::default();
        add(
            &store,
            &clock,
            "verify-an-item",
            Task::Verify(name("an-item")),
            own.clone(),
        );
        let reworks = Links {
            reworks: Some(name("verify-an-item")),
            ..Links::default()
        };
        add(&store, &clock, "an-item-rework-1", Task::Work, reworks);
        add(
            &store,
            &clock,
            "verify-an-item-rework-1",
            Task::Verify(name("an-item-rework-1")),
            own,
        );
        let report = ReportUsage { store: &store };
        for (item, tokens) in [
            ("an-item", Some(1_000_000)),
            ("verify-an-item", Some(2_000_000)),
            ("an-item-rework-1", Some(4_000_000)),
            ("verify-an-item-rework-1", None),
        ] {
            block_on(report.run(&run_on(item, "s", 1, tokens))).unwrap();
        }

        let whole = view(&store, &clock);
        assert_eq!(whole.cost.priced, Micros(7_000_000));
        assert_eq!(whole.cost.not_reported, 1);
        assert_eq!(whole.sessions.len(), 4);
        let checked = block_on(
            GetItem {
                store: &store,
                clock: &clock,
            }
            .run(&name("verify-an-item")),
        )
        .unwrap();
        assert_eq!(checked.cost.priced, Micros(2_000_000));
        assert_eq!(checked.sessions.len(), 1);
    }

    #[test]
    fn work_that_sent_one_item_rolls_fully_into_it_and_work_that_sent_several_stays_apart() {
        let (store, clock) = world();
        store.set_price(price(1_000_000));
        let from = |work: &str| Links {
            decided_in: Some(DecisionId::of(&WorkId::parse(work).unwrap(), 1)),
            ..Links::default()
        };
        add(&store, &clock, "alone", Task::Work, from("one-item"));
        add(&store, &clock, "first", Task::Work, from("many-items"));
        add(&store, &clock, "second", Task::Work, from("many-items"));
        open_works(&store, &["one-item", "many-items"]);
        let report = ReportDesignUsage { store: &store };
        block_on(report.run(&design_run("one-item", "d1", Some(2_000_000)))).unwrap();
        block_on(report.run(&design_run("many-items", "d1", Some(5_000_000)))).unwrap();
        block_on(report.run(&design_run("many-items", "d2", None))).unwrap();
        let read = |item: &str| {
            block_on(
                GetItem {
                    store: &store,
                    clock: &clock,
                }
                .run(&name(item)),
            )
            .unwrap()
        };

        let alone = read("alone");
        assert_eq!(alone.cost.priced, Micros(2_000_000));
        assert_eq!(alone.shared_design.len(), 0);
        for item in ["first", "second"] {
            let shown = read(item);
            assert_eq!(shown.cost.priced, Micros(0));
            assert_eq!(shown.cost.not_reported, 0);
            assert_eq!(shown.shared_design.len(), 1);
            let shared = &shown.shared_design[0];
            assert_eq!(shared.work.as_str(), "many-items");
            assert_eq!(shared.items, 2);
            assert_eq!(shared.cost.priced, Micros(5_000_000));
            assert_eq!(shared.cost.not_reported, 1);
        }
    }

    #[test]
    fn design_usage_of_work_that_does_not_exist_is_refused() {
        let store = InMemoryItemStore::new();
        let report = ReportDesignUsage { store: &store };
        assert!(matches!(
            block_on(report.run(&design_run("nowhere", "d1", Some(1)))),
            Err(ReportDesignUsageError::NotFound)
        ));
        store.set_unavailable(true);
        assert!(matches!(
            block_on(report.run(&design_run("nowhere", "d1", Some(1)))),
            Err(ReportDesignUsageError::Unavailable(_))
        ));
    }

    const DAY: i64 = 86_400_000;

    fn on_plume(plume: &str, run: SessionUsage) -> SessionUsage {
        SessionUsage {
            plume: PlumeName::parse(plume).unwrap(),
            ..run
        }
    }

    fn costs_since(
        store: &InMemoryItemStore,
        since: Option<UnixMillis>,
    ) -> Vec<(String, Micros, u32, u32)> {
        let clock = FixedClock::at(UnixMillis::new(DAY * 3 + 5_000));
        let listed = block_on(
            ListPlumeCosts {
                store,
                clock: &clock,
            }
            .run(since),
        )
        .unwrap();
        listed
            .into_iter()
            .map(|(plume, cost)| {
                (
                    plume.to_string(),
                    cost.priced,
                    cost.unpriced,
                    cost.not_reported,
                )
            })
            .collect()
    }

    fn costs_today(store: &InMemoryItemStore) -> Vec<(String, Micros, u32, u32)> {
        costs_since(store, None)
    }

    #[test]
    fn each_plume_shows_what_its_runs_cost_since_local_midnight() {
        let (store, _clock) = world();
        store.set_price(price(2_000_000));
        let report = ReportUsage { store: &store };
        let local_midnight = DAY * 3 - 5 * 3_600_000;
        block_on(report.run(&on_plume(
            "wren",
            run("before-midnight", local_midnight - 1, Some(9_000_000)),
        )))
        .unwrap();
        block_on(report.run(&on_plume(
            "wren",
            run("after-local-midnight", local_midnight, Some(1_000_000)),
        )))
        .unwrap();
        block_on(report.run(&on_plume(
            "finch",
            run("after-utc-midnight", DAY * 3 + 10, Some(250_000)),
        )))
        .unwrap();

        assert_eq!(
            costs_since(&store, Some(UnixMillis::new(local_midnight))),
            [
                ("finch".to_owned(), Micros(500_000), 0, 0),
                ("wren".to_owned(), Micros(2_000_000), 0, 0),
            ]
        );
    }

    #[test]
    fn each_plume_shows_what_its_runs_cost_since_midnight_utc() {
        let (store, _clock) = world();
        store.set_price(price(2_000_000));
        let report = ReportUsage { store: &store };
        let today = DAY * 3;
        block_on(report.run(&on_plume("wren", run("s1", today, Some(1_000_000))))).unwrap();
        block_on(report.run(&on_plume("wren", run("s2", today + 1, Some(500_000))))).unwrap();
        block_on(report.run(&on_plume("finch", run("s3", today + 2, Some(250_000))))).unwrap();
        block_on(report.run(&on_plume("wren", run("old", today - 1, Some(9_000_000))))).unwrap();

        assert_eq!(
            costs_today(&store),
            [
                ("finch".to_owned(), Micros(500_000), 0, 0),
                ("wren".to_owned(), Micros(3_000_000), 0, 0),
            ]
        );
    }

    #[test]
    fn a_run_that_reported_nothing_today_is_counted_as_not_reported() {
        let (store, _clock) = world();
        store.set_price(price(2_000_000));
        let report = ReportUsage { store: &store };
        let today = DAY * 3;
        block_on(report.run(&run("s1", today, Some(1_000_000)))).unwrap();
        block_on(report.run(&run("s2", today + 1, None))).unwrap();

        assert_eq!(
            costs_today(&store),
            [("wren".to_owned(), Micros(2_000_000), 0, 1)]
        );
    }

    #[test]
    fn a_plume_with_no_run_today_is_not_listed() {
        let (store, _clock) = world();
        store.set_price(price(2_000_000));
        let report = ReportUsage { store: &store };
        block_on(report.run(&run("s1", DAY * 2, Some(1_000_000)))).unwrap();

        assert_eq!(costs_today(&store), []);
    }

    #[test]
    fn design_replies_count_toward_the_plume_that_gave_them() {
        let (store, _clock) = world();
        store.set_price(price(2_000_000));
        let design = DesignUsage {
            started_at: UnixMillis::new(DAY * 3),
            ended_at: None,
            ..design_run("frame-it", "d1", Some(1_000_000))
        };
        block_on(store.record_design_usage(&design)).unwrap();

        assert_eq!(
            costs_today(&store),
            [(design.plume.to_string(), Micros(2_000_000), 0, 0)]
        );
    }

    #[test]
    fn plume_costs_cannot_be_read_while_the_board_is_unavailable() {
        let store = InMemoryItemStore::new();
        store.set_unavailable(true);
        let clock = FixedClock::at(UnixMillis::new(0));
        assert!(matches!(
            block_on(
                ListPlumeCosts {
                    store: &store,
                    clock: &clock
                }
                .run(None)
            ),
            Err(ListPlumeCostsError::Unavailable(_))
        ));
    }

    fn new_price(model: &str, input: u64) -> NewPrice {
        NewPrice {
            model: model.to_owned(),
            input: Micros(input),
            output: Micros(0),
            cache_read: Some(Micros(0)),
            cache_write: Some(Micros(0)),
        }
    }

    #[test]
    fn setting_a_price_dates_it_now_and_recomputes_an_items_cost() {
        let (store, clock) = world();
        store.set_price(price(2_000_000));
        block_on(ReportUsage { store: &store }.run(&run("s1", 1, Some(1_000_000)))).unwrap();
        assert_eq!(view(&store, &clock).cost.priced, Micros(2_000_000));

        let later = FixedClock::at(UnixMillis::new(77));
        let set = SetPrice {
            store: &store,
            clock: &later,
        };
        let kept = block_on(set.run(new_price("m", 5_000_000))).unwrap();

        assert_eq!(kept.set_at, UnixMillis::new(77));
        assert_eq!(view(&store, &clock).cost.priced, Micros(5_000_000));
        let listed = block_on(ListPrices { store: &store }.run()).unwrap();
        assert_eq!(listed, vec![kept]);
    }

    #[test]
    fn a_price_needs_a_model_name() {
        let (store, clock) = world();
        let set = SetPrice {
            store: &store,
            clock: &clock,
        };
        assert!(matches!(
            block_on(set.run(new_price("  ", 1))),
            Err(SetPriceError::Unnamed)
        ));
    }

    #[test]
    fn prices_cannot_be_read_or_set_while_the_board_is_unavailable() {
        let (store, clock) = world();
        store.set_unavailable(true);
        assert!(matches!(
            block_on(ListPrices { store: &store }.run()),
            Err(ListPricesError::Unavailable(_))
        ));
        let set = SetPrice {
            store: &store,
            clock: &clock,
        };
        assert!(matches!(
            block_on(set.run(new_price("m", 1))),
            Err(SetPriceError::Unavailable(_))
        ));
    }
}
