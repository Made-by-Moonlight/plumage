#[cfg(test)]
mod top_bar {
    use std::time::Duration;

    use futures_executor::block_on;
    use plumage_client_app::{
        Asking, BoardApi as _, BoardApiError, Brief, Choice, Doing, Draft, Entry, Links,
        LocalServices, Look, Next, Panel, PlumeStatus, Program, RoostControl as _,
        RoostControlError, ServiceError, ServiceState, TopBar, Window,
    };
    use plumage_client_testing::{
        FakeBoardApi, FakeClock, FakeProjectApi, FakeRoostControl, FakeServices, InjectedFault,
    };
    use plumage_kernel::{
        Choices, Fault, ItemName, Line, MergeWait, Project, Statement, Title, UnixMillis,
    };

    const SERVER: &str = "plumage.test:7777";
    const VERSION: &str = "0.7.2";

    type Bar = TopBar<FakeRoostControl, FakeBoardApi, FakeProjectApi, FakeClock, FakeServices>;

    fn plume(name: &str, doing: Doing, notices: &[&str]) -> PlumeStatus {
        PlumeStatus {
            waiting: Vec::new(),
            plume: name.parse().unwrap(),
            harness: "claude".to_owned(),
            repo: Some("plumage".parse().unwrap()),
            doing,
            identity: None,
            notices: notices.iter().map(ToString::to_string).collect(),
        }
    }

    fn draft(name: &ItemName) -> Draft {
        Draft {
            name: name.clone(),
            title: Title::parse("Rotate plume tokens daily").unwrap(),
            verifies: Some(item()),
            level: plumage_kernel::ItemLevel::Standard,
            tags: Vec::new(),
            brief: Brief::default(),
            links: Links::default(),
        }
    }

    fn statement(asked: &str) -> Statement {
        Statement {
            question: asked.parse().unwrap(),
            why_it_matters: "Every page starts with it.".parse().unwrap(),
            facts: "README.md uses both.".parse().unwrap(),
            choices: Choices::default(),
        }
    }

    fn asking() -> Asking {
        Asking {
            statement: statement("Which one?"),
            explains: None,
            so_far: None,
            branch: None,
            commit: None,
        }
    }

    fn item() -> ItemName {
        ItemName::parse("token-rotation").unwrap()
    }

    fn working() -> Doing {
        Doing::Working { item: item() }
    }

    struct Scene {
        roost: FakeRoostControl,
        board: FakeBoardApi,
        clock: FakeClock,
        services: FakeServices,
        bar: Bar,
    }

    fn scene(plumes: Vec<PlumeStatus>) -> Scene {
        let roost = FakeRoostControl::with(plumes);
        let (board, clock) = (FakeBoardApi::default(), FakeClock::default());
        let projects = FakeProjectApi::new(&clock, Duration::from_secs(60));
        let services = FakeServices::running(&roost, &board);
        let known = LocalServices {
            manager: services.clone(),
            server_is_here: true,
        };
        let bar = TopBar::new(
            roost.clone(),
            board.clone(),
            projects.clone(),
            clock.clone(),
            SERVER.to_owned(),
            Some(known),
            VERSION,
        );
        bar.can_open(Some(Window::App));
        for (id, title) in [("plumage", "Plumage"), ("harbour", "Harbour")] {
            projects.start(Project {
                id: id.parse().unwrap(),
                title: Title::parse(title).unwrap(),
                created_at: UnixMillis::new(0),
                suspended: None,
            });
        }
        Scene {
            roost,
            board,
            clock,
            services,
            bar,
        }
    }

    fn without_services(roost: &FakeRoostControl) -> Bar {
        let board = FakeBoardApi::default();
        TopBar::new(
            roost.clone(),
            board,
            FakeProjectApi::new(&FakeClock::default(), Duration::from_secs(60)),
            FakeClock::default(),
            SERVER.to_owned(),
            None,
            VERSION,
        )
    }

    impl Scene {
        fn looked(&self) -> Panel {
            block_on(self.bar.ask_roost());
            block_on(self.bar.ask_server());
            self.bar.panel()
        }

        fn choose(&self, choice: Choice) -> Next {
            assert!(self.bar.accept(choice));
            block_on(self.bar.carry_out(choice))
        }

        fn failure(&self) -> Option<String> {
            let mut lines = lines(&self.bar.panel()).into_iter();
            lines.find(|line| line.starts_with("That did not work"))
        }
    }

    fn lines(panel: &Panel) -> Vec<String> {
        let words = |entry: &Entry| match entry {
            Entry::Text(words) => words.clone(),
            Entry::Choice {
                label,
                enabled: true,
                ..
            } => format!("[{label}]"),
            Entry::Choice { label, .. } => format!("({label})"),
            Entry::Line => "--".to_owned(),
        };
        panel.menu.iter().map(words).collect()
    }

    fn has(panel: &Panel, line: &str) -> bool {
        lines(panel).iter().any(|one| one == line)
    }

    #[test]
    fn shows_every_plume_the_server_and_what_can_be_done() {
        let checking = Doing::Checking {
            item: item(),
            check: "just test".parse().unwrap(),
            number: 2,
            of: 3,
        };
        let scene = scene(vec![
            plume("barn", Doing::Idle, &["work was saved"]),
            plume("snowy", working(), &[]),
            plume("tawny", checking, &["one", "two"]),
        ]);
        let panel = scene.looked();
        assert_eq!((panel.look, panel.waiting), (Look::Fine, 0));
        assert_eq!(panel.headline, "Plumage");
        assert_eq!(
            lines(&panel),
            [
                "Plumage",
                "Connected to plumage.test:7777",
                "On this computer",
                "token-rotation: being built",
                "token-rotation: being checked",
                "--",
                "Plumage 0.7.2",
                "[Pause all 3 on this computer]",
                "[Open Plumage]",
                "[Quit Plumage]",
            ]
        );
    }

    #[test]
    fn claims_no_connection_before_the_server_has_answered() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        block_on(scene.bar.ask_roost());
        let panel = scene.bar.panel();
        assert!(
            !lines(&panel)
                .iter()
                .any(|line| line.contains("plumage.test"))
        );
        assert_eq!(lines(&panel)[..2], ["Plumage", "On this computer"]);
    }

    fn project_draft(name: &ItemName, title: &str, project: &str) -> Draft {
        Draft {
            title: Title::parse(title).unwrap(),
            links: Links {
                project: Some(project.parse().unwrap()),
                ..Links::default()
            },
            ..draft(name)
        }
    }

    fn unmerged(scene: &Scene, raw: &str, title: &str, project: &str, address: &str, why: &str) {
        let name: ItemName = raw.parse().unwrap();
        let holder = "barn".parse().unwrap();
        block_on(scene.board.add(&project_draft(&name, title, project))).unwrap();
        block_on(scene.board.claim(&name, &holder)).unwrap();
        scene.board.finish(&name);
        let wait = MergeWait {
            why: Line::parse(why).unwrap(),
            pull_request: Line::parse(address).unwrap(),
            gate: None,
        };
        block_on(scene.board.report_merge(&name, Some(&wait), &[])).unwrap();
    }

    fn asked(scene: &Scene, raw: &str, title: &str, project: &str) {
        let name: ItemName = raw.parse().unwrap();
        let holder = "barn".parse().unwrap();
        block_on(scene.board.add(&project_draft(&name, title, project))).unwrap();
        block_on(scene.board.claim(&name, &holder)).unwrap();
        block_on(scene.board.ask(&name, &holder, &asking())).unwrap();
    }

    #[test]
    fn lists_each_pull_request_that_waits_with_its_project_number_and_reason_until_it_is_merged() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        let name: ItemName = "one".parse().unwrap();
        block_on(scene.board.add(&draft(&name))).unwrap();
        block_on(scene.board.claim(&name, &"barn".parse().unwrap())).unwrap();
        scene.board.finish(&name);
        assert_eq!(scene.looked().waiting, 0);

        unmerged(
            &scene,
            "two",
            "Sign in again without losing work",
            "plumage",
            "https://github.test/made/plumage/pull/212",
            "it changes guarded files: Cargo.toml, deny.toml",
        );
        unmerged(
            &scene,
            "three",
            "Drop the old session table",
            "harbour",
            "https://gitlab.test/made/harbour/-/merge_requests/48",
            "it deletes or converts stored data: migrations/0001.sql",
        );
        let panel = scene.looked();
        assert_eq!(panel.waiting, 2);
        assert_eq!(panel.face().number().as_deref(), Some("2"));
        assert_eq!(
            lines(&panel)[..5],
            [
                "Plumage",
                "Connected to plumage.test:7777",
                "Pull requests that need your approval (2)",
                "[Sign in again without losing work\nPlumage #212, changes protected files · Open]",
                "[Drop the old session table\nHarbour !48, deletes or converts stored data · Open]",
            ]
        );
        assert_eq!(lines(&panel)[5], "On this computer");
        assert!(!lines(&panel).iter().any(|line| line.contains("Questions")));
        assert_eq!(
            scene.choose(Choice::OpenPull(1)),
            Next::OpenPull("https://gitlab.test/made/harbour/-/merge_requests/48".to_owned())
        );
        assert_eq!(scene.choose(Choice::OpenPull(7)), Next::Stay);

        block_on(scene.board.report_merge(&"two".parse().unwrap(), None, &[])).unwrap();
        let panel = scene.looked();
        assert_eq!(panel.waiting, 1);
        assert!(has(&panel, "Pull requests that need your approval (1)"));
        assert!(!lines(&panel).iter().any(|line| line.contains("#212")));
        block_on(
            scene
                .board
                .report_merge(&"three".parse().unwrap(), None, &[]),
        )
        .unwrap();
        let panel = scene.looked();
        assert_eq!((panel.waiting, panel.face().number()), (0, None));
        assert!(!lines(&panel).iter().any(|line| line.contains("approval")));
    }

    #[test]
    fn a_project_the_server_does_not_list_shows_by_its_id() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        asked(&scene, "one", "Rotate tokens", "stray");
        assert!(has(
            &scene.looked(),
            "[Rotate tokens\nstray, asked 0 s ago · Answer]"
        ));
    }

    #[test]
    fn a_pull_request_that_is_not_a_web_address_is_listed_but_cannot_be_opened() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        unmerged(
            &scene,
            "one",
            "Rotate",
            "plumage",
            "file:///etc/passwd",
            "it costs too much",
        );
        let panel = scene.looked();
        assert!(has(&panel, "(Rotate\nPlumage, costs too much)"));
        assert_eq!(scene.choose(Choice::OpenPull(0)), Next::Stay);
    }

    #[test]
    fn long_lists_end_in_a_row_saying_how_many_more_and_the_icon_says_nine_plus() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        for number in 1..=7 {
            let address = format!("https://github.test/made/plumage/pull/{number}");
            unmerged(
                &scene,
                &format!("pr-{number}"),
                "Pull",
                "plumage",
                &address,
                "it is risky",
            );
        }
        for number in 1..=5 {
            asked(&scene, &format!("ask-{number}"), "Question", "plumage");
        }
        let panel = scene.looked();
        assert_eq!(panel.waiting, 12);
        assert_eq!(panel.face().number().as_deref(), Some("9+"));
        let rows = lines(&panel);
        let heading = rows
            .iter()
            .position(|row| row.ends_with("approval (7)"))
            .unwrap();
        assert_eq!(rows[heading + 1], "[Pull\nPlumage #1, is risky · Open]");
        assert_eq!(rows[heading + 5], "[Pull\nPlumage #5, is risky · Open]");
        assert_eq!(rows[heading + 6], "[and 2 more]");
        assert_eq!(rows[heading + 7], "Questions (5)");
        assert_eq!(
            rows[heading + 12],
            "[Question\nPlumage, asked 0 s ago · Answer]"
        );
        assert_eq!(rows[heading + 13], "On this computer");
        assert_eq!(scene.choose(Choice::MorePulls), Next::OpenQuestions);

        asked(&scene, "ask-6", "Question", "plumage");
        let rows = lines(&scene.looked());
        assert!(rows.contains(&"[and 1 more]".to_owned()));
        assert_eq!(scene.choose(Choice::OpenQuestions), Next::OpenQuestions);
        assert_eq!(
            scene.choose(Choice::OpenQuestion(2)),
            Next::OpenQuestion("ask-3-q1".parse().unwrap())
        );
    }

    #[test]
    fn nine_things_are_counted_as_nine_and_one_as_one() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        asked(&scene, "ask-1", "Question", "plumage");
        assert_eq!(scene.looked().face().number().as_deref(), Some("1"));
        for number in 2..=9 {
            asked(&scene, &format!("ask-{number}"), "Question", "plumage");
        }
        assert_eq!(scene.looked().face().number().as_deref(), Some("9"));
        asked(&scene, "ask-10", "Question", "plumage");
        assert_eq!(scene.looked().face().number().as_deref(), Some("9+"));
    }

    #[test]
    fn the_number_gives_way_to_the_unreachable_mark_while_the_server_cannot_be_reached() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        asked(&scene, "ask-1", "Question", "plumage");
        unmerged(
            &scene,
            "pr-1",
            "Pull",
            "plumage",
            "https://github.test/made/plumage/pull/3",
            "it is risky",
        );
        assert_eq!(scene.looked().waiting, 2);
        scene.board.go_offline(true);
        let panel = scene.looked();
        assert_eq!((panel.look, panel.waiting), (Look::Unreachable, 0));
        assert_eq!(panel.face().number(), None);
        assert!(!lines(&panel).iter().any(|line| line.contains("approval")));
        scene.board.go_offline(false);
        assert_eq!(scene.looked().waiting, 2);
    }

    #[test]
    fn a_paused_roost_still_counts_what_waits() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        asked(&scene, "ask-1", "Question", "plumage");
        assert_eq!(scene.choose(Choice::Pause), Next::Stay);
        let panel = scene.looked();
        assert_eq!((panel.look, panel.waiting), (Look::Paused, 1));
    }

    #[test]
    fn the_unreachable_mark_stays_while_plumes_are_paused() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        assert_eq!(scene.choose(Choice::Pause), Next::Stay);
        assert_eq!(scene.looked().look, Look::Paused);
        scene.board.go_offline(true);
        assert_eq!(scene.looked().look, Look::Unreachable);
    }

    #[test]
    fn counts_the_questions_that_wait_until_they_are_answered() {
        let scene = scene(vec![plume("barn", Doing::Idle, &[])]);
        let holder = "barn".parse().unwrap();
        asked(&scene, "one", "Rotate tokens", "plumage");
        asked(&scene, "two", "Rotate keys", "harbour");
        let panel = scene.looked();
        assert_eq!(panel.waiting, 2);
        assert_eq!(panel.headline, "Plumage");
        assert_eq!(
            lines(&panel)[..6],
            [
                "Plumage",
                "Connected to plumage.test:7777",
                "Questions (2)",
                "[Rotate tokens\nPlumage, asked 0 s ago · Answer]",
                "[Rotate keys\nHarbour, asked 0 s ago · Answer]",
                "On this computer",
            ]
        );
        assert_eq!(
            lines(&panel)[6],
            "Nothing is being built until you answer the waiting questions"
        );
        assert_eq!(
            scene.choose(Choice::OpenQuestion(1)),
            Next::OpenQuestion("two-q1".parse().unwrap())
        );
        assert_eq!(
            scene.choose(Choice::OpenQuestion(0)),
            Next::OpenQuestion("one-q1".parse().unwrap())
        );
        assert_eq!(scene.choose(Choice::OpenQuestion(7)), Next::OpenQuestions);
        scene.bar.can_open(Some(Window::Terminal));
        assert!(has(&scene.looked(), "Rotate tokens Plumage, asked 0 s ago"));
        scene.bar.can_open(Some(Window::App));

        let answer = |id: &str| {
            let answer = "That one.".parse().unwrap();
            block_on(scene.board.answer(&id.parse().unwrap(), &holder, &answer)).unwrap();
        };
        let unclear = "two-q1".parse().unwrap();
        block_on(scene.board.request_context(&unclear, &holder, None)).unwrap();
        assert_eq!(scene.looked().waiting, 1, "nothing to do for the person");
        block_on(scene.board.claim(&"two".parse().unwrap(), &holder)).unwrap();
        block_on(scene.board.ask(&"two".parse().unwrap(), &holder, &asking())).unwrap();
        assert_eq!(scene.looked().waiting, 2);
        answer("one-q1");
        assert!(has(
            &scene.looked(),
            "[Rotate keys\nHarbour, asked 0 s ago · Answer]"
        ));
        scene.board.go_offline(true);
        assert_eq!(scene.looked().waiting, 0);
        scene.board.go_offline(false);
        answer("two-q1");
        let panel = scene.looked();
        assert_eq!((panel.waiting, panel.face().number()), (0, None));
        assert!(!lines(&panel).iter().any(|line| line.contains("Questions")));
    }

    #[test]
    fn words_every_activity_by_state_and_marks_the_ones_in_trouble() {
        let removing = |waiting: Option<&str>| Doing::Removing {
            waiting: waiting.map(ToOwned::to_owned),
        };
        let held = Doing::Held {
            why: "the server is away".to_owned(),
            until: UnixMillis::new(40_000),
        };
        let faulty = Doing::Faulty {
            why: "its agent never called `whoami`".to_owned(),
        };
        let answering = Doing::Answering {
            work: "the-tray-menu".parse().unwrap(),
        };
        let starting = Doing::Starting { item: item() };
        let awaiting = Doing::AwaitingCheck { item: item() };
        let paused = |item| Doing::Paused { item, untold: None };
        for (doing, words, look) in [
            (Doing::ClearingUp, "Ending an earlier session", Look::Fine),
            (Doing::LookingForWork, "Looking for work", Look::Fine),
            (
                Doing::Idle,
                "Nothing is being built: no work is ready",
                Look::Fine,
            ),
            (starting, "token-rotation: being built", Look::Fine),
            (
                answering,
                "A reply in the design chat is being written",
                Look::Fine,
            ),
            (awaiting, "token-rotation: being checked", Look::Fine),
            (paused(None), "Paused, nothing in hand", Look::Fine),
            (
                paused(Some(item())),
                "Paused, keeping: token-rotation",
                Look::Fine,
            ),
            (held, "Nothing started, next try in 40 s", Look::Problem),
            (
                faulty,
                "Stuck until you step in: its agent never called `whoami`",
                Look::Problem,
            ),
            (removing(None), "Being removed", Look::Fine),
            (
                removing(Some("the server is away")),
                "Being removed",
                Look::Problem,
            ),
            (Doing::Stopped, "Stopped", Look::Fine),
        ] {
            let panel = scene(vec![plume("tawny", doing, &[])]).looked();
            assert_eq!(lines(&panel)[3], words);
            assert_eq!(panel.look, look, "{words}");
        }
    }

    #[test]
    fn a_server_that_cannot_be_reached_is_its_own_state_with_a_retry() {
        let scene = scene(vec![plume("tawny", working(), &[])]);
        scene.looked();
        scene.board.go_offline(true);
        let panel = scene.looked();
        assert_eq!(panel.headline, "Server unreachable");
        assert_eq!(panel.look, Look::Unreachable);
        assert_eq!(
            lines(&panel),
            [
                "Server unreachable",
                "Retrying plumage.test:7777",
                "Your 1 plume keeps its work and sends it when the server is back.",
                "On this computer",
                "token-rotation: being built",
                "--",
                "Plumage 0.7.2",
                "[Retry now]",
                "[Open Plumage]",
                "[Quit Plumage]",
            ]
        );
        assert_eq!(scene.choose(Choice::Retry), Next::Stay);
        assert_eq!(scene.bar.panel().headline, "Server unreachable");
        scene.board.go_offline(false);
        assert_eq!(scene.choose(Choice::Retry), Next::Stay);
        assert_eq!(scene.bar.panel().headline, "Plumage");
        assert!(has(&scene.bar.panel(), "Connected to plumage.test:7777"));
    }

    #[test]
    fn an_unreachable_server_promises_nothing_for_a_plume_that_needs_a_person() {
        let faulty = Doing::Faulty {
            why: "its agent never called `whoami`".to_owned(),
        };
        let scene = scene(vec![plume("tawny", faulty, &[])]);
        scene.board.go_offline(true);
        let panel = scene.looked();
        assert_eq!(panel.headline, "Server unreachable");
        assert!(!lines(&panel).iter().any(|line| line.starts_with("Your ")));
        assert!(has(&panel, "[Retry now]"));
    }

    #[test]
    fn a_roost_without_plumes_says_so_and_offers_nothing_to_pause() {
        let scene = scene(Vec::new());
        let panel = scene.looked();
        assert_eq!((panel.look, panel.waiting), (Look::Fine, 0));
        assert_eq!(
            lines(&panel),
            [
                "Plumage",
                "Plumage running, nothing here",
                "--",
                "Plumage 0.7.2",
                "[Open Plumage]",
                "[Quit Plumage]",
            ]
        );
    }

    #[test]
    fn the_server_and_the_roost_come_and_go_separately() {
        let scene = scene(vec![plume("tawny", working(), &[])]);
        assert_eq!(scene.bar.panel().look, Look::NoRoost);
        assert_eq!(
            lines(&scene.bar.panel()),
            [
                "Asking the roost…",
                "--",
                "Board server: asking…",
                "--",
                "Plumage 0.7.2",
                "[Open Plumage]",
                "[Quit Plumage]",
            ]
        );

        scene.board.go_offline(true);
        let panel = scene.looked();
        assert_eq!(panel.look, Look::Unreachable);
        assert_eq!(panel.headline, "Server unreachable");

        scene.board.go_offline(false);
        scene.roost.leave();
        let panel = scene.looked();
        assert_eq!((panel.look, panel.waiting), (Look::NoRoost, 0));
        assert_eq!(
            lines(&panel),
            [
                "The roost is not running",
                "--",
                "Board server: connected",
                "--",
                "Plumage 0.7.2",
                "[Open Plumage]",
                "[Quit Plumage]",
            ]
        );

        scene.roost.fall_silent();
        let panel = scene.looked();
        assert_eq!(panel.headline, "The roost does not answer");
        assert_eq!(panel.look, Look::NoRoost);

        scene.roost.come_back();
        assert_eq!(scene.looked().headline, "Plumage");
    }

    #[test]
    fn tells_a_broken_board_from_a_server_of_another_version() {
        let scene = scene(vec![plume("tawny", working(), &[])]);
        scene.board.fail_next(BoardApiError::BoardUnavailable);
        let broken = "plumage.test:7777 cannot read its board";
        assert!(has(&scene.looked(), broken));
        let odd = BoardApiError::BadResponse(Fault::new(InjectedFault));
        scene.board.fail_next(odd);
        let expected = "plumage.test:7777 does not fit this version of Plumage";
        assert!(has(&scene.looked(), expected));
    }

    #[test]
    fn logs_only_what_changed() {
        let scene = scene(Vec::new());
        let roost = || block_on(scene.bar.ask_roost());
        let server = || block_on(scene.bar.ask_server());
        assert_eq!(roost().as_deref(), Some("the roost answers"));
        assert_eq!(roost(), None);
        scene.roost.leave();
        let gone = roost().unwrap();
        assert!(gone.starts_with("no answer from the roost: no roost is running"));
        assert_eq!(roost(), None);
        assert_eq!(server().as_deref(), Some("the board's server answers"));
        assert_eq!(server(), None);
        scene.board.go_offline(true);
        assert!(server().unwrap().contains("could not reach the server"));
        assert_eq!(server(), None);
    }

    #[test]
    fn pausing_shows_at_once_and_can_be_undone() {
        let scene = scene(vec![plume("tawny", working(), &[])]);
        scene.looked();
        assert!(scene.bar.accept(Choice::Pause));
        assert!(has(&scene.bar.panel(), "(Pausing…)"));
        assert!(!scene.bar.accept(Choice::Pause));
        assert!(!scene.bar.accept(Choice::Resume));

        assert_eq!(block_on(scene.bar.carry_out(Choice::Pause)), Next::Stay);
        scene.clock.set(UnixMillis::new(7_200_000));
        let panel = scene.bar.panel();
        assert_eq!((panel.look, panel.waiting), (Look::Paused, 0));
        assert_eq!(panel.headline, "Paused for 2 h");
        assert_eq!(
            lines(&panel)[..4],
            [
                "Paused for 2 h",
                "Connected to plumage.test:7777",
                "Your plumes keep their claims and will pick up where they stopped.",
                "On this computer",
            ]
        );
        assert!(has(&panel, "Paused, nothing in hand"));
        assert!(has(&panel, "[Resume]"));

        assert!(scene.bar.accept(Choice::Resume));
        assert!(has(&scene.bar.panel(), "(Resuming…)"));
        assert_eq!(block_on(scene.bar.carry_out(Choice::Resume)), Next::Stay);
        assert_eq!(scene.bar.panel().look, Look::Fine);
        assert_eq!(scene.roost.orders(), ["pause", "resume"]);
    }

    #[test]
    fn says_for_a_while_why_pausing_failed() {
        let scene = scene(vec![plume("tawny", working(), &[])]);
        scene.looked();
        let left = "a process\nthat does not end ".repeat(9);
        let refusal = RoostControlError::StillRunning(left);
        scene.roost.refuse_next(refusal);
        assert_eq!(scene.choose(Choice::Pause), Next::Stay);
        let line = scene.failure().unwrap();
        assert!(line.starts_with("That did not work: the roost is paused, but some"));
        assert!(line.ends_with('…') && line.chars().count() <= 72, "{line}");
        assert!(has(&scene.bar.panel(), "[Pause all 1 on this computer]"));
        let later = UnixMillis::new(0).plus(Duration::from_mins(1));
        scene.clock.set(later);
        assert_eq!(scene.failure(), None);

        scene.bar.could_not_open("there is no terminal");
        assert!(scene.failure().unwrap().ends_with("there is no terminal"));
        assert_eq!(scene.choose(Choice::Pause), Next::Stay);
        assert_eq!(scene.failure(), None);
    }

    fn status(scene: &Scene) -> (Option<UnixMillis>, Doing) {
        scene.roost.come_back();
        let status = block_on(scene.roost.status()).unwrap();
        (status.paused, status.plumes[0].doing.clone())
    }

    #[test]
    fn quitting_stops_the_services_and_leaves_plumes_as_the_person_last_left_them() {
        let stops = [("stop", Program::Roost), ("stop", Program::Server)];
        let running = scene(vec![plume("tawny", working(), &[])]);
        running.looked();
        assert_eq!(running.choose(Choice::Quit), Next::Leave);
        assert_eq!(running.services.orders(), stops);
        assert_eq!(running.roost.orders(), [""; 0]);
        assert_eq!(status(&running), (None, working()));

        let paused = scene(vec![plume("tawny", working(), &[])]);
        assert_eq!(paused.choose(Choice::Pause), Next::Stay);
        assert_eq!(paused.choose(Choice::Quit), Next::Leave);
        assert_eq!(paused.roost.orders(), ["pause"]);
        assert!(status(&paused).0.is_some());
    }

    #[test]
    fn quitting_shows_at_once_and_nothing_else_can_be_chosen_meanwhile() {
        let scene = scene(vec![plume("tawny", working(), &[])]);
        scene.looked();
        assert!(scene.bar.accept(Choice::Quit));
        let panel = scene.bar.panel();
        assert_eq!(panel.headline, "Quitting Plumage…");
        let menu = lines(&panel);
        let choices = [
            "(Pause all 1 on this computer)",
            "(Open Plumage)",
            "(Quitting…)",
        ];
        assert!(menu.ends_with(&choices.map(str::to_owned)), "{menu:?}");
        for choice in [
            Choice::Pause,
            Choice::Resume,
            Choice::Open,
            Choice::Quit,
            Choice::Leave,
        ] {
            assert!(!scene.bar.accept(choice), "{choice:?}");
        }
    }

    #[test]
    fn quitting_does_not_wait_for_a_pause_and_outlives_its_end() {
        let scene = scene(vec![plume("tawny", working(), &[])]);
        scene.looked();
        assert!(scene.bar.accept(Choice::Pause));
        assert!(scene.bar.accept(Choice::Quit));
        scene.roost.refuse_next(RoostControlError::Stopping);
        assert_eq!(block_on(scene.bar.carry_out(Choice::Pause)), Next::Stay);
        assert!(has(&scene.bar.panel(), "(Quitting…)"));
        assert_eq!(scene.failure(), None);
        assert_eq!(block_on(scene.bar.carry_out(Choice::Quit)), Next::Leave);
    }

    #[test]
    fn says_for_longer_why_it_did_not_quit() {
        let scene = scene(vec![plume("tawny", working(), &[])]);
        let refusal = ServiceError::Refused("Job canceled.".to_owned());
        scene.services.refuse_next(refusal);
        let why = "Plumage did not quit: the roost did not stop: Job canceled.";
        assert_eq!(scene.choose(Choice::Quit), Next::Report(why.to_owned()));
        let later = |minutes| UnixMillis::new(0).plus(Duration::from_mins(minutes));
        scene.clock.set(later(9));
        let panel = scene.looked();
        assert_eq!(panel.headline, "Plumage");
        assert!(has(&panel, why));
        let ways_out = ["[Quit Plumage]", "[Quit this icon only]"];
        assert!(lines(&panel).ends_with(&ways_out.map(str::to_owned)));
        assert!(scene.bar.accept(Choice::Leave));
        scene.clock.set(later(10));
        assert!(!has(&scene.bar.panel(), why));
        assert!(!has(&scene.bar.panel(), "[Quit this icon only]"));
        scene.clock.set(later(9));

        assert!(scene.bar.accept(Choice::Quit));
        assert!(!has(&scene.bar.panel(), why));
        assert!(!has(&scene.bar.panel(), "(Quit this icon only)"));
        assert_eq!(block_on(scene.bar.carry_out(Choice::Quit)), Next::Leave);
    }

    #[test]
    fn what_was_not_started_as_a_service_is_named_and_left_alone() {
        let by_hand = "It is not one of its services; stop it where it was started";
        let scene = scene(vec![plume("tawny", working(), &[])]);
        scene.services.set(Program::Roost, ServiceState::Stopped);
        let why = "Plumage did not quit: the roost still runs";
        assert_eq!(scene.choose(Choice::Quit), Next::Report(why.to_owned()));
        assert_eq!(scene.services.orders(), []);
        assert!(has(&scene.bar.panel(), why) && has(&scene.bar.panel(), by_hand));

        scene.services.set(Program::Roost, ServiceState::Running);
        scene
            .services
            .set(Program::Server, ServiceState::NotInstalled);
        let why = "Plumage did not quit: the board server still runs";
        assert_eq!(scene.choose(Choice::Quit), Next::Report(why.to_owned()));
        assert_eq!(scene.services.orders(), [("stop", Program::Roost)]);
        let panel = scene.looked();
        assert_eq!(panel.headline, "The roost is not running");
        assert!(has(&panel, why) && has(&panel, by_hand));
    }

    #[test]
    fn only_the_icon_can_go_where_nothing_names_the_services() {
        let roost = FakeRoostControl::with(vec![plume("tawny", working(), &[])]);
        let bar = without_services(&roost);
        assert!(has(&bar.panel(), "[Quit this icon]"));
        block_on(bar.ask_roost());
        assert!(has(&bar.panel(), "[Quit this icon; plumes carry on]"));
        for choice in [Choice::Leave, Choice::Quit] {
            assert!(bar.accept(choice));
            assert_eq!(block_on(bar.carry_out(choice)), Next::Leave);
        }
        assert!(block_on(roost.status()).is_ok());
    }

    #[test]
    fn names_the_version_of_plumage_that_runs_whatever_else_is_away() {
        let roost = FakeRoostControl::default();
        roost.leave();
        let bar: Bar = TopBar::new(
            roost,
            FakeBoardApi::default(),
            FakeProjectApi::new(&FakeClock::default(), Duration::from_secs(60)),
            FakeClock::default(),
            SERVER.to_owned(),
            None,
            "1.2.3",
        );
        block_on(bar.ask_roost());
        assert!(has(&bar.panel(), "Plumage 1.2.3"));
    }

    #[test]
    fn a_machine_without_plumes_harness_or_window_still_has_a_menu() {
        let roost = FakeRoostControl::default();
        roost.advise("no harness is installed on this machine");
        let bar = without_services(&roost);
        block_on(bar.ask_roost());
        assert_eq!(bar.panel().look, Look::Problem);
        assert_eq!(
            lines(&bar.panel()),
            [
                "Plumage",
                "Plumage running, nothing here",
                "This machine needs setting up: see `plumage plumes`",
                "--",
                "Plumage 0.7.2",
                "[Quit this icon]",
            ]
        );
        assert!(bar.accept(Choice::Pause));
        block_on(bar.carry_out(Choice::Pause));
        let headline = bar.panel().headline;
        assert_eq!(headline, "Paused for 0 s");
    }

    #[test]
    fn opens_the_board_in_a_terminal_where_there_is_no_app() {
        let bar = without_services(&FakeRoostControl::default());
        bar.can_open(Some(Window::Terminal));
        assert!(has(&bar.panel(), "[Open Plumage in a terminal]"));
        assert!(bar.accept(Choice::Open));
        assert_eq!(block_on(bar.carry_out(Choice::Open)), Next::Open);
    }

    #[test]
    fn says_in_one_line_that_updates_keep_failing_until_a_look_succeeds() {
        let roost = FakeRoostControl::default();
        let bar = without_services(&roost);
        let watch = bar.update_watch();
        let line = "Updates keep failing: run `brew update` in a terminal to see why";
        let says = |bar: &Bar| {
            let menu = bar.panel().menu;
            let said = menu
                .iter()
                .filter(|entry| matches!(entry, Entry::Text(words) if words == line));
            said.count()
        };
        watch.looked(false);
        watch.looked(false);
        assert_eq!(says(&bar), 0);
        watch.looked(false);
        assert_eq!(says(&bar), 1);
        watch.looked(false);
        assert_eq!(says(&bar), 1);
        watch.looked(true);
        assert_eq!(says(&bar), 0);
        watch.looked(false);
        watch.looked(false);
        assert_eq!(says(&bar), 0);
    }
}
