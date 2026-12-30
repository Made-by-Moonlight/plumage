#[cfg(test)]
mod watching {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        BoardActions, Doing, Draft, HarnessEvent, Pace, PlumeStatus, Pulse, SessionRead, ToolCall,
        ToolKind, ToolStatus, Transcript, WatchActions, WatchedWhat,
    };
    use plumage_client_domain::{Brief, Links};
    use plumage_client_testing::{FakeBoardApi, FakeClock, FakeRoostControl};
    use plumage_kernel::{
        ItemLevel, ItemName, Outcome, PlumeName, PlumePresence, PlumeRole, Title, UnixMillis,
    };

    fn plume(name: &str) -> PlumeName {
        PlumeName::parse(name).unwrap()
    }

    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1000)
    }

    fn status(name: &str, doing: Doing) -> PlumeStatus {
        PlumeStatus {
            waiting: Vec::new(),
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
            role: PlumeRole::Builder,
            repos: BTreeSet::new(),
            tags: BTreeSet::new(),
            asked_at: at(0),
        });

        let opened = block_on(fixture.actions().open(&plume("heron"), at(0), at(60))).unwrap();

        assert_eq!(opened.session, None);
        assert_eq!(opened.status, "builder, seen 1 min ago");
        let entries = block_on(fixture.actions().list(at(0), at(60))).unwrap();
        assert!(entries.iter().all(|entry| entry.plume != plume("heron")));
    }

    fn add_item(fixture: &Fixture, item: &str, title: &str) {
        let draft = Draft {
            name: ItemName::parse(item).unwrap(),
            title: Title::parse(title).unwrap(),
            verifies: None,
            level: ItemLevel::Standard,
            tags: Vec::new(),
            brief: Brief {
                outcome: Some(Outcome::parse("Tokens rotate.").unwrap()),
                ..Brief::default()
            },
            links: Links::default(),
        };
        block_on(
            BoardActions {
                api: &fixture.board,
            }
            .add(&draft),
        )
        .unwrap();
    }

    #[test]
    fn the_work_is_named_by_its_title_and_who_builds_it() {
        let fixture = Fixture::new(vec![working("wren", "token-rotation")]);
        add_item(&fixture, "token-rotation", "Rotate plume tokens daily");
        fixture.roost.show(&plume("wren"), Transcript::default());

        let entries = block_on(fixture.actions().list(at(0), at(5))).unwrap();
        let opened = block_on(fixture.actions().open(&plume("wren"), at(0), at(5))).unwrap();

        assert_eq!(
            entries[0].work.as_deref(),
            Some("Rotate plume tokens daily")
        );
        let work = opened.work.unwrap();
        assert_eq!(work.title, "Rotate plume tokens daily");
        assert!(!work.checking);
        assert_eq!(work.cost.as_deref(), Some("$0.00"));
    }

    #[test]
    fn a_plume_on_another_machine_holding_work_is_listed_with_its_title() {
        let fixture = Fixture::new(Vec::new());
        add_item(&fixture, "token-rotation", "Rotate plume tokens daily");
        block_on(
            BoardActions {
                api: &fixture.board,
            }
            .claim(&ItemName::parse("token-rotation").unwrap(), &plume("heron")),
        )
        .unwrap();
        fixture.board.note_plume(PlumePresence {
            craft: None,
            plume: plume("heron"),
            role: PlumeRole::Builder,
            repos: BTreeSet::new(),
            tags: BTreeSet::new(),
            asked_at: at(0),
        });

        let entries = block_on(fixture.actions().list(at(0), at(60))).unwrap();

        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].work.as_deref(),
            Some("Rotate plume tokens daily")
        );
        assert!(!entries[0].here);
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

    #[test]
    fn a_finished_session_is_read_on_the_machine_that_ran_it() {
        let fixture = Fixture::new(vec![status("wren", Doing::Idle)]);
        let mut transcript = Transcript::default();
        transcript.hear(&HarnessEvent::Text("handed in".to_owned()), at(5));
        fixture.roost.keep(&plume("wren"), at(3), transcript);

        let read = block_on(
            fixture
                .actions()
                .read_session(&plume("wren"), at(3), at(0), at(60)),
        )
        .unwrap();

        let SessionRead::Kept(kept) = read else {
            panic!("the session was kept here");
        };
        assert_eq!(kept.pulse, Pulse::Over);
        assert_eq!(
            kept.lines[0].what,
            WatchedWhat::Said("handed in".to_owned())
        );
        assert_eq!(fixture.roost.orders(), Vec::<&str>::new());
    }

    #[test]
    fn a_session_this_machine_no_longer_has_says_so() {
        let fixture = Fixture::new(vec![status("wren", Doing::Idle)]);
        let read = block_on(
            fixture
                .actions()
                .read_session(&plume("wren"), at(3), at(0), at(60)),
        )
        .unwrap();
        assert_eq!(read, SessionRead::NotKept);
    }

    #[test]
    fn a_session_that_ran_on_another_machine_cannot_be_read_here() {
        let fixture = Fixture::new(vec![status("wren", Doing::Idle)]);
        let read = block_on(
            fixture
                .actions()
                .read_session(&plume("heron"), at(3), at(0), at(60)),
        )
        .unwrap();
        assert_eq!(read, SessionRead::Elsewhere);
    }
}
