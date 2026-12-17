#[cfg(test)]
mod machine {
    use futures_executor::block_on;
    use plumage_client_app::{
        LocalServices, Machine, Program, QuitPlumageError, ServiceError, ServiceState,
        StartPlumageError,
    };
    use plumage_client_testing::{FakeBoardApi, FakeRoostControl, FakeServices, InjectedFault};
    use plumage_kernel::Fault;

    struct Scene {
        roost: FakeRoostControl,
        board: FakeBoardApi,
        services: LocalServices<FakeServices>,
    }

    fn scene(server_is_here: bool) -> Scene {
        let (roost, board) = (FakeRoostControl::default(), FakeBoardApi::default());
        let manager = FakeServices::running(&roost, &board);
        Scene {
            roost,
            board,
            services: LocalServices {
                manager,
                server_is_here,
            },
        }
    }

    impl Scene {
        fn machine(&self) -> Machine<'_, FakeRoostControl, FakeBoardApi, FakeServices> {
            Machine {
                roost: &self.roost,
                board: &self.board,
                services: &self.services,
            }
        }

        fn quit(&self) -> Result<(), QuitPlumageError> {
            block_on(self.machine().quit())
        }

        fn start(&self) -> Result<(), StartPlumageError> {
            block_on(self.machine().start())
        }

        fn orders(&self) -> Vec<(&'static str, Program)> {
            self.services.manager.orders()
        }

        fn set(&self, program: Program, state: ServiceState) {
            self.services.manager.set(program, state);
        }

        fn refuse_next(&self) {
            let error = ServiceError::Unavailable(Fault::new(InjectedFault));
            self.services.manager.refuse_next(error);
        }
    }

    const STOPS: [(&str, Program); 2] = [("stop", Program::Roost), ("stop", Program::Server)];

    #[test]
    fn starts_again_what_was_quit_and_leaves_what_runs_alone() {
        let scene = scene(true);
        scene.quit().unwrap();
        assert_eq!(scene.orders(), STOPS);
        let server = block_on(scene.machine().server()).unwrap();
        assert_eq!(server, ServiceState::Stopped);
        scene.set(Program::Icon, ServiceState::Stopped);

        for _ in ["one click", "another"] {
            scene.start().unwrap();
            let starts = [Program::Server, Program::Roost, Program::Icon];
            assert_eq!(
                scene.orders()[2..],
                starts.map(|program| ("start", program))
            );
        }
    }

    #[test]
    fn a_server_on_another_machine_is_left_alone() {
        let scene = scene(false);
        let server = block_on(scene.machine().server()).unwrap();
        assert_eq!(server, ServiceState::NotInstalled);
        scene.quit().unwrap();
        assert_eq!(scene.orders(), [("stop", Program::Roost)]);
        scene.set(Program::Server, ServiceState::Stopped);
        scene.start().unwrap();
        assert_eq!(scene.orders()[1..], [("start", Program::Roost)]);
    }

    #[test]
    fn the_server_stays_if_the_roost_does() {
        let scene = scene(true);
        scene.refuse_next();
        let error = scene.quit().unwrap_err();
        assert!(matches!(
            error,
            QuitPlumageError::NotStopped {
                program: Program::Roost,
                source: ServiceError::Unavailable(_),
            }
        ));
        assert_eq!(scene.orders(), [("stop", Program::Roost)]);

        scene.set(Program::Roost, ServiceState::Stopped);
        scene.roost.fall_silent();
        let error = scene.quit().unwrap_err();
        assert!(matches!(error, QuitPlumageError::StillRuns(Program::Roost)));
        assert_eq!(scene.orders().len(), 1);
    }

    #[test]
    fn a_program_started_by_hand_gets_no_second_one_beside_it() {
        let scene = scene(true);
        for program in [Program::Server, Program::Roost] {
            scene.set(program, ServiceState::Stopped);
        }
        scene.start().unwrap();
        assert_eq!(scene.orders(), []);
    }

    #[test]
    fn a_start_takes_the_place_of_a_stop_under_way() {
        let scene = scene(true);
        scene.set(Program::Server, ServiceState::Stopping);
        scene.start().unwrap();
        assert_eq!(scene.orders(), [("start", Program::Server)]);
        scene.set(Program::Roost, ServiceState::Stopping);
        scene.quit().unwrap();
        assert_eq!(scene.orders()[1..], STOPS);
    }

    #[test]
    fn one_that_does_not_start_holds_up_no_other() {
        let scene = scene(true);
        scene.quit().unwrap();
        scene.refuse_next();
        let error = scene.start().unwrap_err();
        assert!(matches!(
            error,
            StartPlumageError::NotStarted {
                program: Program::Server,
                ..
            }
        ));
        assert_eq!(scene.orders().last(), Some(&("start", Program::Roost)));
    }

    #[test]
    fn says_if_there_is_nothing_to_start() {
        let scene = scene(true);
        for program in [Program::Server, Program::Roost, Program::Icon] {
            scene.set(program, ServiceState::NotInstalled);
        }
        let error = scene.start().unwrap_err();
        assert!(matches!(error, StartPlumageError::NothingInstalled));
    }
}
