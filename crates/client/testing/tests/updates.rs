#[cfg(test)]
mod updates {
    use plumage_client_app::{
        BoardBackupError, Doing, InstallUpdateError, LocalServices, LookForUpdateError, Machine,
        PackagesError, PlumeStatus, Program, Release, UpdateNotes, UpdateNotesError, UpdateOutcome,
        Updater, UpdatesView,
    };
    use plumage_client_testing::{
        FakeBoardApi, FakeBoardBackup, FakeClock, FakePackages, FakeRoostControl, FakeServices,
        FakeUpdateNotes, InjectedFault,
    };
    use plumage_kernel::{Fault, UnixMillis};

    struct Scene {
        roost: FakeRoostControl,
        board: FakeBoardApi,
        services: LocalServices<FakeServices>,
        packages: FakePackages,
        backup: FakeBoardBackup,
        notes: FakeUpdateNotes,
        clock: FakeClock,
    }

    type Fakes<'a> = Updater<
        'a,
        FakeRoostControl,
        FakeBoardApi,
        FakeServices,
        FakePackages,
        FakeBoardBackup,
        FakeUpdateNotes,
        FakeClock,
    >;

    fn scene(plumes: Vec<PlumeStatus>) -> Scene {
        let (roost, board) = (FakeRoostControl::with(plumes), FakeBoardApi::default());
        let manager = FakeServices::running(&roost, &board);
        let packages = FakePackages::at("0.8.2", &manager);
        packages.offer("0.9.0");
        Scene {
            roost,
            board,
            services: LocalServices {
                manager,
                server_is_here: true,
            },
            packages,
            backup: FakeBoardBackup::with(&["fix-login", "add-search"]),
            notes: FakeUpdateNotes::default(),
            clock: FakeClock::at(UnixMillis::new(1_000)),
        }
    }

    impl Scene {
        fn updater(&self) -> Fakes<'_> {
            Updater {
                machine: Machine {
                    roost: &self.roost,
                    board: &self.board,
                    services: &self.services,
                },
                packages: &self.packages,
                backup: &self.backup,
                notes: &self.notes,
                clock: &self.clock,
                running: "0.8.2",
            }
        }

        fn look(&self) -> Result<Option<Release>, LookForUpdateError> {
            self.clock.run(self.updater().look()).unwrap()
        }

        fn install(&self) -> Result<Option<PackagesError>, InstallUpdateError> {
            let release = Release {
                version: "0.9.0".to_owned(),
            };
            self.clock.run(self.updater().install(&release)).unwrap()
        }

        fn orders(&self) -> Vec<(&'static str, Program)> {
            self.services.manager.orders()
        }
    }

    fn plume(doing: Doing) -> PlumeStatus {
        PlumeStatus {
            waiting: Vec::new(),
            plume: "tawny".parse().unwrap(),
            harness: "claude".to_owned(),
            repo: None,
            doing,
            identity: None,
            notices: Vec::new(),
        }
    }

    const STOP: [(&str, Program); 2] = [("stop", Program::Roost), ("stop", Program::Server)];
    const START: [(&str, Program); 3] = [
        ("start", Program::Server),
        ("start", Program::Roost),
        ("start", Program::Icon),
    ];

    fn stopped_then_started() -> Vec<(&'static str, Program)> {
        let mut orders = STOP.to_vec();
        orders.extend(
            START
                .iter()
                .filter(|(_, program)| *program != Program::Icon),
        );
        orders
    }

    #[test]
    fn installs_a_new_release_with_the_board_backed_up_and_says_so() {
        let scene = scene(Vec::new());
        let release = scene.look().unwrap().unwrap();
        assert_eq!(release.version, "0.9.0");
        scene.install().unwrap();
        assert_eq!(scene.packages.version(), "0.9.0");
        assert_eq!(scene.orders(), stopped_then_started());
        assert_eq!(
            scene.notes.last_outcome(),
            Some(UpdateOutcome::Installed {
                version: "0.9.0".to_owned(),
                at: UnixMillis::new(1_000),
            })
        );
        assert_eq!(scene.look().unwrap(), None);
        assert!(scene.clock.run(scene.updater().restart_icon()).unwrap());
        assert_eq!(scene.orders().last(), Some(&("restart", Program::Icon)));
    }

    #[test]
    fn a_release_that_does_not_come_up_leaves_the_old_version_running_with_its_board() {
        let scene = scene(Vec::new());
        scene.packages.breaking(Program::Server);
        scene.packages.migrating(&scene.backup);
        let before = scene.backup.data();
        let error = scene.install().unwrap_err();
        let InstallUpdateError::RolledBack { version, kept, why } = &error else {
            panic!("{error}");
        };
        assert_eq!((version.as_str(), kept.as_str()), ("0.9.0", "0.8.2"));
        assert_eq!(why, "the board server did not answer within 90 seconds");
        assert_eq!(scene.packages.version(), "0.8.2");
        assert_eq!(
            scene.packages.orders(),
            ["install 0.9.0", "roll back to 0.8.2"]
        );
        assert_eq!(scene.backup.data(), before);
        let mut orders = stopped_then_started();
        orders.extend(stopped_then_started());
        assert_eq!(scene.orders(), orders);
        assert!(scene.clock.run(scene.updater().is_quiet()).unwrap());
        let answers = scene.clock.run(scene.updater().machine.server());
        assert!(answers.unwrap().is_ok());
        assert!(matches!(
            scene.notes.last_outcome(),
            Some(UpdateOutcome::RolledBack { ref version, .. }) if version == "0.9.0"
        ));
        assert_eq!(scene.look().unwrap(), None, "it is not tried again");
        scene.packages.offer("0.9.1");
        assert_eq!(scene.look().unwrap().unwrap().version, "0.9.1");
        let view = UpdatesView::new(true, scene.notes.last_outcome().as_ref(), "0.8.2");
        assert_eq!(view.restart_into, None);
        assert_eq!(
            view.last.unwrap(),
            "Plumage 0.9.0 did not come up, so 0.8.2 was put back with the board as it was: the \
             board server did not answer within 90 seconds"
        );
    }

    #[test]
    fn an_install_that_fails_half_way_is_rolled_back_too() {
        let scene = scene(Vec::new());
        let refused = PackagesError::Refused("Error: plumage-server: download failed".to_owned());
        scene.packages.refuse_next(refused);
        let error = scene.install().unwrap_err();
        assert!(matches!(error, InstallUpdateError::RolledBack { .. }));
        assert_eq!(scene.packages.version(), "0.8.2");

        let scene = self::scene(Vec::new());
        let broken = PackagesError::DoesNotRun {
            program: "plumage-roost".to_owned(),
            why: "it says it is plumage-roost 0.8.2".to_owned(),
        };
        scene.packages.refuse_next(broken);
        let error = scene.install().unwrap_err();
        assert_eq!(
            error.to_string(),
            "Plumage 0.9.0 did not come up, so 0.8.2 is back with the board as it was: \
             plumage-roost does not run: it says it is plumage-roost 0.8.2"
        );
    }

    #[test]
    fn older_versions_are_removed_once_the_release_runs_keeping_the_one_before() {
        let scene = scene(Vec::new());
        scene.install().unwrap();
        assert_eq!(
            scene.packages.orders().last().map(String::as_str),
            Some("clean up, keeping 0.9.0 and 0.8.2")
        );
    }

    #[test]
    fn nothing_is_removed_when_the_release_is_rolled_back() {
        let scene = scene(Vec::new());
        scene.packages.breaking(Program::Roost);
        scene.install().unwrap_err();
        assert!(
            !scene
                .packages
                .orders()
                .iter()
                .any(|order| order.starts_with("clean up"))
        );
    }

    #[test]
    fn a_failing_clean_up_leaves_the_update_installed() {
        let scene = scene(Vec::new());
        let fault = PackagesError::Unavailable(Fault::new(InjectedFault));
        scene.packages.refuse_clean_up(fault);
        let failure = scene.install().unwrap();
        assert!(matches!(failure, Some(PackagesError::Unavailable(_))));
        assert_eq!(scene.packages.version(), "0.9.0");
        assert!(matches!(
            scene.notes.last_outcome(),
            Some(UpdateOutcome::Installed { .. })
        ));
    }

    #[test]
    fn says_so_when_even_the_old_version_cannot_come_back() {
        let scene = scene(Vec::new());
        let fault = || PackagesError::Unavailable(Fault::new(InjectedFault));
        scene.packages.refuse_next(fault());
        scene.packages.refuse_next(fault());
        let error = scene.install().unwrap_err();
        let InstallUpdateError::NotRolledBack { failure, .. } = &error else {
            panic!("{error}");
        };
        assert!(failure.starts_with("the package manager could not be asked"));

        let scene = self::scene(Vec::new());
        scene.packages.breaking(Program::Roost);
        let error = scene.install().unwrap_err();
        assert!(matches!(error, InstallUpdateError::RolledBack { .. }));
    }

    #[test]
    fn changes_nothing_when_the_board_cannot_be_backed_up() {
        let scene = scene(Vec::new());
        let refusal = BoardBackupError::NotCopied(Fault::new(InjectedFault));
        scene.backup.refuse_next(refusal);
        let error = scene.install().unwrap_err();
        assert!(matches!(error, InstallUpdateError::NotBegun { .. }));
        assert_eq!(scene.packages.orders(), Vec::<String>::new());
        let mut orders = STOP.to_vec();
        orders.extend(
            START
                .iter()
                .filter(|(_, program)| *program != Program::Icon),
        );
        assert_eq!(scene.orders(), orders);

        let scene = self::scene(Vec::new());
        scene.packages.breaking(Program::Server);
        let refusal = BoardBackupError::NotRestored(Fault::new(InjectedFault));
        scene.backup.refuse_to_restore(refusal);
        let error = scene.install().unwrap_err();
        let InstallUpdateError::NotRolledBack { failure, .. } = &error else {
            panic!("{error}");
        };
        assert_eq!(
            failure,
            "the board's files could not be put back: fault injected by a test"
        );
    }

    #[test]
    fn waits_while_a_session_or_a_check_runs() {
        let busy = scene(vec![plume(Doing::Working {
            item: "fix-login".parse().unwrap(),
        })]);
        assert!(!busy.clock.run(busy.updater().is_quiet()).unwrap());
        let clearing = scene(vec![plume(Doing::ClearingUp)]);
        assert!(!clearing.clock.run(clearing.updater().is_quiet()).unwrap());
        let idle = scene(vec![plume(Doing::LookingForWork), plume(Doing::Idle)]);
        assert!(idle.clock.run(idle.updater().is_quiet()).unwrap());
        idle.roost.leave();
        assert!(idle.clock.run(idle.updater().is_quiet()).unwrap());
    }

    #[test]
    fn an_update_goes_in_once_what_runs_has_finished_and_plumes_take_nothing_meanwhile() {
        let scene = scene(vec![
            plume(Doing::Working {
                item: "fix-login".parse().unwrap(),
            }),
            plume(Doing::Checking {
                item: "add-search".parse().unwrap(),
                check: "just test".parse().unwrap(),
                number: 1,
                of: 2,
            }),
        ]);
        scene.roost.finish_after_looks(5);
        let release = scene.look().unwrap().unwrap();
        let updater = scene.updater();
        let installed = scene.clock.run(updater.install_in_turn(&release)).unwrap();
        installed.unwrap().unwrap();
        assert!(!scene.roost.was_cut_off());
        assert_eq!(scene.packages.version(), "0.9.0");
        assert_eq!(
            scene.roost.orders(),
            ["close_intake", "close_design", "open_design", "open_intake"]
        );
        assert!(!scene.roost.is_intake_closed());
    }

    #[test]
    fn a_release_that_came_out_during_the_wait_is_installed_in_one_go() {
        let scene = scene(vec![plume(Doing::Idle)]);
        let found = scene.look().unwrap().unwrap();
        scene.packages.offer("0.10.0");
        let updater = scene.updater();
        let installed = scene.clock.run(updater.install_in_turn(&found)).unwrap();
        assert_eq!(installed.unwrap().unwrap().release.version, "0.10.0");
        assert_eq!(scene.packages.version(), "0.10.0");
        assert_eq!(scene.look().unwrap(), None);
        assert_eq!(scene.orders(), stopped_then_started());
    }

    #[test]
    fn a_failed_second_look_installs_the_release_found_first() {
        let scene = scene(vec![plume(Doing::Idle)]);
        let found = scene.look().unwrap().unwrap();
        scene
            .packages
            .refuse_next(PackagesError::Unavailable(Fault::new(InjectedFault)));
        let updater = scene.updater();
        let installed = scene.clock.run(updater.install_in_turn(&found)).unwrap();
        assert_eq!(installed.unwrap().unwrap().release.version, "0.9.0");
        assert_eq!(scene.packages.version(), "0.9.0");
    }

    #[test]
    fn a_newer_release_that_was_rolled_back_before_is_not_installed() {
        let scene = scene(vec![plume(Doing::Idle)]);
        let found = scene.look().unwrap().unwrap();
        scene.packages.offer("0.10.0");
        scene
            .clock
            .run(scene.notes.write(&UpdateOutcome::RolledBack {
                version: "0.10.0".to_owned(),
                kept: "0.8.2".to_owned(),
                why: "did not come up".to_owned(),
                at: UnixMillis::new(1),
            }))
            .unwrap()
            .unwrap();
        let updater = scene.updater();
        let installed = scene.clock.run(updater.install_in_turn(&found)).unwrap();
        assert!(installed.is_none());
        assert_eq!(scene.packages.version(), "0.8.2");
        assert_eq!(scene.orders().len(), 0);
        assert!(matches!(
            scene.notes.last_outcome(),
            Some(UpdateOutcome::RolledBack { ref version, .. }) if version == "0.10.0"
        ));
        assert!(!scene.roost.is_intake_closed());
        assert!(!scene.roost.is_design_closed());
    }

    #[test]
    fn plumes_take_work_again_when_the_update_is_rolled_back_or_turned_off() {
        let scene = scene(vec![plume(Doing::Idle)]);
        scene.packages.breaking(Program::Server);
        let release = scene.look().unwrap().unwrap();
        let updater = scene.updater();
        let tried = scene.clock.run(updater.install_in_turn(&release)).unwrap();
        assert!(matches!(
            tried,
            Some(Err(InstallUpdateError::RolledBack { .. }))
        ));
        assert!(!scene.roost.is_intake_closed());

        let off = self::scene(vec![plume(Doing::Idle)]);
        off.clock.run(off.notes.turn(false)).unwrap().unwrap();
        let release = Release {
            version: "0.9.0".to_owned(),
        };
        let updater = off.updater();
        assert!(
            off.clock
                .run(updater.install_in_turn(&release))
                .unwrap()
                .is_none()
        );
        assert_eq!(off.packages.version(), "0.8.2");
        assert!(!off.roost.is_intake_closed());
    }

    #[test]
    fn looks_for_nothing_once_updates_are_turned_off() {
        let scene = scene(Vec::new());
        scene.clock.run(scene.notes.turn(false)).unwrap().unwrap();
        assert_eq!(scene.look().unwrap(), None);
        assert_eq!(scene.packages.orders(), Vec::<String>::new());

        scene
            .notes
            .refuse_next(UpdateNotesError::Unreadable(Fault::new(InjectedFault)));
        let error = scene.look().unwrap_err();
        assert!(matches!(
            error,
            LookForUpdateError::Notes(UpdateNotesError::Unreadable(_))
        ));
        scene.clock.run(scene.notes.turn(true)).unwrap().unwrap();
        let fault = PackagesError::Unavailable(Fault::new(InjectedFault));
        scene.packages.refuse_next(fault);
        let error = scene.look().unwrap_err();
        assert!(matches!(error, LookForUpdateError::Packages(_)));
    }

    #[test]
    fn an_update_is_kept_even_when_it_cannot_be_written_down() {
        let scene = scene(Vec::new());
        let fault = UpdateNotesError::NotWritten(Fault::new(InjectedFault));
        scene.notes.refuse_next(fault);
        scene.install().unwrap();
        assert_eq!(scene.packages.version(), "0.9.0");
        assert_eq!(scene.notes.last_outcome(), None);
    }

    #[test]
    fn offers_to_restart_into_a_version_installed_since() {
        let installed = UpdateOutcome::Installed {
            version: "0.9.0".to_owned(),
            at: UnixMillis::new(0),
        };
        let old = UpdatesView::new(true, Some(&installed), "0.8.2");
        assert_eq!(old.restart_into.as_deref(), Some("0.9.0"));
        assert_eq!(old.last.as_deref(), Some("Plumage 0.9.0 was installed"));
        let new = UpdatesView::new(false, Some(&installed), "0.9.0");
        assert_eq!(new.restart_into, None);
        assert!(!new.is_on);
        assert_eq!(UpdatesView::new(true, None, "0.9.0").last, None);
        assert_eq!(
            UpdatesView::restart_words("0.9.0"),
            "Plumage 0.9.0 is installed. Restart the app to use it."
        );
    }
}
