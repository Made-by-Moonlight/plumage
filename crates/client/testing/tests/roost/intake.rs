use plumage_client_app::{
    GitIdentity, LocalServices, Machine, Release, RoostControl, RoostStatus, Transcript, Updater,
};
use plumage_client_testing::{
    FakeBoardApi, FakeBoardBackup, FakePackages, FakeRoostControl, FakeServices, FakeUpdateNotes,
};
use std::future::{Future, ready};
use std::num::NonZeroU32;

use plumage_kernel::CheckCommand;

use super::*;

const CHECK: &str = "just test";

fn slow_builder() -> FakeAgent {
    agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        FakeStep::Wait(MINUTE * 5),
        submit(),
    ])
}

#[test]
fn a_closed_intake_lets_the_session_finish_and_takes_no_queued_work() {
    let world = World::with_item("a");
    world.add("b");
    world.0.harnesses.every_agent(slow_builder());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert!(world.is_held("a", "tawny"));
        roost.set_intake_closed(true);
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1, "the session is not cut off");

        world.wait(HOUR).await;
        assert!(world.is_done("a"));
        assert_eq!(world.item("b").card.state, CardState::Open);
        assert_eq!(world.sessions(), 1);
        assert_eq!(doing(roost), Doing::WaitingForUpdate);
        assert!(!doing(roost).is_at_work());

        roost.set_intake_closed(false);
        world.wait(HOUR).await;
        assert!(world.is_done("b"));
        assert_eq!(world.sessions(), 2);
    });
}

#[test]
fn a_person_s_pause_stays_as_it_was_while_intake_closes_and_opens() {
    let world = World::with_item("a");
    world.add("b");
    world.0.harnesses.every_agent(builder());
    world.while_running(async |roost| {
        world.wait(HOUR).await;
        roost.pause().await.unwrap();
        roost.set_intake_closed(true);
        roost.set_intake_closed(false);
        world.wait(HOUR).await;
        assert!(matches!(doing(roost), Doing::Paused { .. }));
        assert!(roost.status().paused.is_some());
        roost.resume().unwrap();
    });
}

#[test]
fn a_plume_added_while_intake_is_closed_takes_nothing_until_it_opens() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    world
        .0
        .clock
        .run(async {
            let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
            roost.set_intake_closed(true);
            let barn = roost.add(&setup("barn"), Some(&source())).unwrap();
            let person = async {
                world.wait(HOUR).await;
                assert_eq!(world.item("a").card.state, CardState::Open);
                assert_eq!(world.sessions(), 0);
                for status in roost.status().plumes {
                    assert_eq!(status.doing, Doing::WaitingForUpdate);
                }
                roost.set_intake_closed(false);
                world.wait(HOUR).await;
                assert!(world.is_done("a"));
                roost.stop();
            };
            both(both(keep(keepers), keep(vec![barn])), person).await;
        })
        .unwrap();
}

struct InThisRoost<'a> {
    running: &'a Roost<FakeRoostPorts>,
    service: &'a FakeRoostControl,
}

impl RoostControl for InThisRoost<'_> {
    fn spawn(
        &self,
        _: &PlumeSetup,
        _: Option<&RepoSource>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn add_repo(&self, _: &RepoSource) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn set_repo_checks(
        &self,
        _: &RepoName,
        _: &[CheckCommand],
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn remove_repo(&self, _: &RepoName) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    async fn status(&self) -> Result<RoostStatus, RoostControlError> {
        self.service.status().await?;
        Ok(self.running.status())
    }

    fn set_intake_closed(
        &self,
        closed: bool,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        self.running.set_intake_closed(closed);
        ready(Ok(()))
    }

    fn pause(&self) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn pause_design(&self) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn resume(&self) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn set_work_limit(
        &self,
        _: Option<NonZeroU32>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn set_toolchain(&self, _: &Toolchain) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn set_identity(
        &self,
        _: Option<&PlumeName>,
        _: Option<&GitIdentity>,
    ) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn watch(&self, _: &PlumeName) -> impl Future<Output = Result<Transcript, RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn retry(&self, _: &PlumeName) -> impl Future<Output = Result<(), RoostControlError>> {
        ready(Err(unreachable_here()))
    }

    fn remove(
        &self,
        _: &PlumeName,
        _: UnsavedWork,
    ) -> impl Future<Output = Result<Removed, RoostControlError>> {
        ready(Err(unreachable_here()))
    }
}

fn unreachable_here() -> RoostControlError {
    RoostControlError::Unavailable(Fault::new(InjectedFault))
}

#[test]
fn an_update_goes_in_while_work_is_queued_and_no_session_or_check_is_cut_off() {
    let world = World::new();
    world.knows("barn");
    world.add("a");
    world.add_checked("b", &[CHECK]);
    world.add("c");
    world.0.harnesses.every_agent(slow_builder());
    world.0.checks.on(CHECK, FakeCheck::Takes(MINUTE * 10));
    let (service, service_board) = (FakeRoostControl::default(), FakeBoardApi::default());
    let manager = FakeServices::running(&service, &service_board);
    let packages = FakePackages::at("0.8.2", &manager);
    packages.offer("0.9.0");
    let services = LocalServices {
        manager,
        server_is_here: true,
    };
    let (backup, notes) = (FakeBoardBackup::with(&["a"]), FakeUpdateNotes::default());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert!(world.is_held("a", "tawny") || world.is_held("a", "barn"));
        assert_eq!(world.sessions(), 2);
        let control = InThisRoost {
            running: roost,
            service: &service,
        };
        let updater = Updater {
            machine: Machine {
                roost: &control,
                board: &service_board,
                services: &services,
            },
            packages: &packages,
            backup: &backup,
            notes: &notes,
            clock: &world.0.clock,
            running: "0.8.2",
        };
        let release = Release {
            version: "0.9.0".to_owned(),
        };
        updater.install_in_turn(&release).await.unwrap().unwrap();

        assert_eq!(packages.version(), "0.9.0");
        assert!(world.is_done("a"));
        assert!(world.is_done("b"));
        assert_eq!(world.0.board.submissions(), 2);
        assert_eq!(world.sessions(), 2, "no session was cut off or restarted");
        assert_eq!(world.item("c").card.state, CardState::Open);

        world.wait(HOUR).await;
        assert!(world.is_done("c"));
        assert_eq!(world.sessions(), 3);
    });
}
