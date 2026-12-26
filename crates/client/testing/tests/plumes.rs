#[cfg(test)]
mod plumes {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        Clock as _, Doing, ListPlumesError, PlumeActivity, PlumeStatus, PlumesActions, PlumesView,
        total_text,
    };
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeRoostControl};
    use plumage_kernel::{
        ItemCost, ItemName, Micros, PlumeName, PlumePresence, PlumeRole, UnixMillis,
    };

    fn plume(name: &str) -> PlumeName {
        PlumeName::parse(name).unwrap()
    }

    fn status(name: &str, harness: &str, doing: Doing) -> PlumeStatus {
        PlumeStatus {
            plume: plume(name),
            harness: harness.to_owned(),
            repo: None,
            doing,
            identity: None,
            notices: Vec::new(),
        }
    }

    #[test]
    fn combines_local_roost_and_remote_plumes_with_today_costs() {
        let clock = FakeClock::at(UnixMillis::new(1_000_000));
        let board = FakeBoardApi::leasing(&clock, Duration::from_secs(60));
        let roost = FakeRoostControl::with(vec![
            status(
                "wren",
                "claude",
                Doing::Working {
                    item: ItemName::parse("token-rotation").unwrap(),
                },
            ),
            status("snowy", "codex", Doing::Idle),
        ]);
        board.note_plume(PlumePresence {
            craft: None,
            plume: plume("heron"),
            role: PlumeRole::Designer,
            repos: BTreeSet::new(),
            tags: BTreeSet::new(),
            asked_at: UnixMillis::new(940_000),
        });
        board.note_plume_cost(
            plume("wren"),
            ItemCost {
                priced: Micros(3_400_000),
                unpriced: 0,
                not_reported: 1,
            },
        );
        board.note_plume_cost(
            plume("finch"),
            ItemCost {
                priced: Micros(0),
                unpriced: 0,
                not_reported: 2,
            },
        );

        let midnight = UnixMillis::new(500_000);
        let view = block_on(
            PlumesActions {
                board: &board,
                roost: Some(&roost),
            }
            .load(midnight, clock.now()),
        )
        .unwrap();

        assert_eq!(board.last_plume_costs_since(), Some(midnight));
        assert!(view.roost_here);
        assert_eq!(view.work_limit, None);
        let names: Vec<&str> = view.plumes.iter().map(|row| row.plume.as_str()).collect();
        assert_eq!(names, ["finch", "heron", "snowy", "wren"]);

        let finch = &view.plumes[0];
        assert_eq!(finch.doing, "not running");
        assert_eq!(finch.running_on, None);
        assert_eq!(total_text(&finch.today.unwrap()), "2 not reported");

        let heron = &view.plumes[1];
        assert_eq!(heron.activity, PlumeActivity::Idle);
        assert_eq!(heron.doing, "designer, seen 1 min ago");
        assert_eq!(total_text(&heron.today.unwrap()), "$0.00");

        let snowy = &view.plumes[2];
        assert_eq!(snowy.activity, PlumeActivity::Idle);
        assert_eq!(snowy.running_on.as_deref(), Some("codex"));
        assert_eq!(total_text(&snowy.today.unwrap()), "$0.00");

        let wren = &view.plumes[3];
        assert_eq!(wren.activity, PlumeActivity::Working);
        assert_eq!(wren.doing, "working on token-rotation");
        assert_eq!(wren.running_on.as_deref(), Some("claude"));
        assert_eq!(total_text(&wren.today.unwrap()), "$3.40 + 1 not reported");
    }

    #[test]
    fn loads_server_plumes_when_no_roost_runs_here() {
        let clock = FakeClock::at(UnixMillis::new(100_000));
        let board = FakeBoardApi::leasing(&clock, Duration::from_secs(60));
        board.note_plume_cost(
            plume("wren"),
            ItemCost {
                priced: Micros(1_250_000),
                unpriced: 0,
                not_reported: 0,
            },
        );

        let view = block_on(
            PlumesActions::<FakeBoardApi, FakeRoostControl> {
                board: &board,
                roost: None,
            }
            .load(UnixMillis::new(0), clock.now()),
        )
        .unwrap();

        assert_eq!(view.plumes.len(), 1);
        assert_eq!(total_text(&view.plumes[0].today.unwrap()), "$1.25");
        assert!(!view.roost_here);
        assert_eq!(view.work_limit, None);
    }

    #[test]
    fn leaves_today_blank_when_costs_are_unknown_and_propagates_server_loss() {
        let clock = FakeClock::at(UnixMillis::new(100_000));
        let board = FakeBoardApi::leasing(&clock, Duration::from_secs(60));
        board.lose_plumes(true);

        let failed = block_on(
            PlumesActions::<FakeBoardApi, FakeRoostControl> {
                board: &board,
                roost: None,
            }
            .load(UnixMillis::new(0), clock.now()),
        );
        assert!(matches!(failed, Err(ListPlumesError::ServerUnreachable(_))));

        let view = PlumesView::build(
            None,
            &[PlumePresence {
                craft: None,
                plume: plume("wren"),
                role: PlumeRole::Builder,
                repos: BTreeSet::new(),
                tags: BTreeSet::new(),
                asked_at: UnixMillis::new(90_000),
            }],
            None,
            clock.now(),
        );
        assert_eq!(view.plumes[0].today, None);
    }
}
