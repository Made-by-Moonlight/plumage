#[cfg(test)]
mod watching {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        Doing, HarnessEvent, Pace, PlumeStatus, Pulse, ToolCall, ToolKind, ToolStatus, Transcript,
        WatchActions, WatchedWhat,
    };
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeRoostControl};
    use plumage_kernel::{ItemName, PlumeName, PlumePresence, PlumeRole, UnixMillis};

    fn plume(name: &str) -> PlumeName {
        PlumeName::parse(name).unwrap()
    }

    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1000)
    }

    fn status(name: &str, doing: Doing) -> PlumeStatus {
        PlumeStatus {
            plume: plume(name),
            harness: "claude".to_owned(),
            repo: None,
            doing,
            identity: None,
            notices: Vec::new(),
        }
    }

    fn working(name: &str, item: &str) -> PlumeStatus {
        status(
            name,
            Doing::Working {
                item: ItemName::parse(item).unwrap(),
            },
        )
    }

    fn call(status: ToolStatus, output: &str) -> ToolCall {
        ToolCall {
            id: "t".to_owned(),
            title: "just test".to_owned(),
            kind: ToolKind::Execute,
            status,
            output: output.to_owned(),
        }
    }

    struct Fixture {
        board: FakeBoardApi,
        roost: FakeRoostControl,
        pace: Pace,
    }

    impl Fixture {
        fn new(plumes: Vec<PlumeStatus>) -> Self {
            let clock = FakeClock::at(at(0));
            Self {
                board: FakeBoardApi::leasing(&clock, Duration::from_secs(60)),
                roost: FakeRoostControl::with(plumes),
                pace: Pace::default(),
            }
        }

        fn actions(&self) -> WatchActions<'_, FakeBoardApi, FakeRoostControl> {
            WatchActions {
                board: &self.board,
                roost: Some(&self.roost),
                pace: &self.pace,
            }
        }
    }

    #[test]
    fn the_list_names_each_plume_by_its_work_and_says_what_it_is_doing() {
        let fixture = Fixture::new(vec![
            working("wren", "token-rotation"),
            working("kite", "search-the-brain"),
            status("snowy", Doing::Idle),
        ]);
        let mut thinking = Transcript::default();
        thinking.hear(&HarnessEvent::Thought("hm".to_owned()), at(100));
        fixture.roost.show(&plume("wren"), thinking);
        let mut stuck = Transcript::default();
        stuck.hear(
            &HarnessEvent::ToolStarted(call(ToolStatus::Running, "")),
            at(0),
        );
        fixture.roost.show(&plume("kite"), stuck);

        let entries = block_on(fixture.actions().list(at(0), at(101))).unwrap();

        let by_name = |name: &str| entries.iter().find(|entry| entry.plume == plume(name));
        let wren = by_name("wren").unwrap();
        assert_eq!(wren.work.as_deref(), Some("token-rotation"));
        assert_eq!((wren.doing.as_str(), wren.is_quiet), ("Thinking", false));
        let kite = by_name("kite").unwrap();
        assert_eq!(kite.doing, "Quiet for 1 min");
        assert!(kite.is_quiet);
        assert!(by_name("snowy").is_none());
    }

    #[test]
    fn a_session_shows_new_output_each_time_it_is_opened() {
        let fixture = Fixture::new(vec![working("wren", "token-rotation")]);
        let mut transcript = Transcript::default();
        transcript.hear(
            &HarnessEvent::ToolStarted(call(ToolStatus::Running, "a")),
            at(1),
        );
        fixture.roost.show(&plume("wren"), transcript.clone());
        let first = block_on(fixture.actions().open(&plume("wren"), at(0), at(2))).unwrap();
        let before = first.session.unwrap().lines.len();

        transcript.hear(
            &HarnessEvent::ToolUpdated(call(ToolStatus::Succeeded, "a\nb")),
            at(3),
        );
        transcript.hear(&HarnessEvent::Text("done".to_owned()), at(4));
        fixture.roost.show(&plume("wren"), transcript);
        let second = block_on(fixture.actions().open(&plume("wren"), at(0), at(5))).unwrap();
        let session = second.session.unwrap();

        assert_eq!((before, session.lines.len()), (1, 2));
        assert_eq!(session.lines[1].what, WatchedWhat::Said("done".to_owned()));
        assert_eq!(session.pulse, Pulse::Live);
    }

    #[test]
    fn a_plume_on_another_machine_shows_only_its_status() {
        let fixture = Fixture::new(vec![working("wren", "token-rotation")]);
        fixture.board.note_plume(PlumePresence {
            craft: None,
            plume: plume("heron"),
            role: PlumeRole::Designer,
            repos: BTreeSet::new(),
            tags: BTreeSet::new(),
            asked_at: at(0),
        });

        let opened = block_on(fixture.actions().open(&plume("heron"), at(0), at(60))).unwrap();

        assert_eq!(opened.session, None);
        assert_eq!(opened.status, "designer, seen 1 min ago");
        let entries = block_on(fixture.actions().list(at(0), at(60))).unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.plume == plume("heron") && !entry.here)
        );
    }

    #[test]
    fn watching_gives_the_roost_no_order() {
        let fixture = Fixture::new(vec![working("wren", "token-rotation")]);
        block_on(fixture.actions().list(at(0), at(5))).unwrap();
        block_on(fixture.actions().open(&plume("wren"), at(0), at(5))).unwrap();
        assert_eq!(fixture.roost.orders(), Vec::<&str>::new());
    }

    #[test]
    fn a_plume_that_left_its_session_is_over_not_quiet() {
        let fixture = Fixture::new(vec![status("wren", Doing::Idle)]);
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Text("bye".to_owned()), at(0));
        fixture.roost.show(&plume("wren"), transcript);
        let opened = block_on(fixture.actions().open(&plume("wren"), at(0), at(7200))).unwrap();
        assert_eq!(opened.session.unwrap().pulse, Pulse::Over);
    }
}
