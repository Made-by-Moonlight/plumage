use std::time::Duration;

use futures_executor::block_on;
use plumage_client_app::{
    Doing, GitIdentity, IdentitySource, NO_IDENTITY, PlumeRecords as _, Roost, RoostControlError,
};
use plumage_client_testing::FakeRoostPorts;
use plumage_kernel::Craft;

use super::{World, builder, held_because, plume};

const HOUR: Duration = Duration::from_hours(1);

fn identity(name: &str) -> GitIdentity {
    GitIdentity::parse(name, &format!("{}@example.com", name.to_lowercase())).unwrap()
}

fn beforehand(world: &World, set: impl FnOnce(&Roost<FakeRoostPorts>)) {
    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    set(&roost);
}

fn source_of(world: &World) -> Option<IdentitySource> {
    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    let status = roost.status().plumes.remove(0);
    status.identity.map(|chosen| chosen.source)
}

fn every_launch_carried(world: &World, wanted: &GitIdentity) {
    let launches = world.0.harnesses.launches();
    assert_ne!(launches, []);
    assert!(launches.iter().all(|launch| launch.identity == *wanted));
    let used = world.0.workspaces.identity_of(&plume("tawny"));
    assert_eq!(used.as_ref(), Some(wanted));
}

#[test]
fn a_plumes_workspaces_commit_with_its_harness_and_model_as_trailers() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    assert_eq!(
        world.0.workspaces.craft_of(&plume("tawny")),
        Some(Craft::parse("fake", Some("small"), None).unwrap())
    );
}

#[test]
fn commits_carry_the_machines_git_identity_when_nothing_else_is_set() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    every_launch_carried(&world, &identity("Machine"));
    assert_eq!(source_of(&world), Some(IdentitySource::Machine));
    assert_eq!(world.0.records.identity().unwrap(), None);
}

#[test]
fn the_roosts_identity_takes_the_place_of_the_machines_and_outlives_a_restart() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    let roosts = identity("Roost");
    beforehand(&world, |roost| {
        roost.set_identity(None, Some(&roosts)).unwrap();
    });
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    every_launch_carried(&world, &roosts);
    assert_eq!(world.0.records.identity().unwrap(), Some(roosts));
    assert_eq!(source_of(&world), Some(IdentitySource::Roost));

    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    roost.set_identity(None, None).unwrap();
    assert_eq!(world.0.records.identity().unwrap(), None);
    assert_eq!(
        roost.status().plumes[0]
            .identity
            .as_ref()
            .map(|chosen| chosen.source),
        Some(IdentitySource::Machine)
    );
}

#[test]
fn a_plumes_own_identity_beats_the_roosts_and_is_written_in_its_record() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    let (roosts, plumes) = (identity("Roost"), identity("Tawny"));
    beforehand(&world, |roost| {
        roost.set_identity(None, Some(&roosts)).unwrap();
        roost
            .set_identity(Some(&plume("tawny")), Some(&plumes))
            .unwrap();
    });
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    every_launch_carried(&world, &plumes);
    assert_eq!(world.record().identity, Some(plumes));
    assert_eq!(source_of(&world), Some(IdentitySource::Plume));

    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    roost.set_identity(Some(&plume("tawny")), None).unwrap();
    assert_eq!(world.record().identity, None);
    assert_eq!(source_of(&world), Some(IdentitySource::Roost));
    assert!(matches!(
        roost.set_identity(Some(&plume("nobody")), Some(&identity("X"))),
        Err(RoostControlError::UnknownPlume)
    ));
}

#[test]
fn work_is_refused_with_how_to_set_an_identity_when_there_is_none_anywhere() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    world.0.workspaces.set_machine_identity(None);
    let status = world.doing_after(HOUR);
    assert_eq!(held_because(&status), NO_IDENTITY);
    assert!(NO_IDENTITY.contains("plumage identity"));
    assert!(NO_IDENTITY.contains("git config --global"));
    assert_eq!(status.identity, None);
    assert_eq!(world.sessions(), 0);
    assert_eq!(world.0.workspaces.identity_of(&plume("tawny")), None);
    assert!(!world.is_done("a"));

    beforehand(&world, |roost| {
        roost.set_identity(None, Some(&identity("Roost"))).unwrap();
    });
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    every_launch_carried(&world, &identity("Roost"));
}

#[test]
fn an_identity_set_in_git_afterwards_is_noticed_without_a_restart() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(builder());
    world.0.workspaces.set_machine_identity(None);
    let status = world.during(HOUR, |_| {
        let machine = Some(identity("Later"));
        world.0.workspaces.set_machine_identity(machine);
    });
    world.has_finished("a", &status.doing);
    assert!(matches!(status.doing, Doing::Idle));
    every_launch_carried(&world, &identity("Later"));
}

#[test]
fn a_fresh_roost_without_any_identity_still_opens() {
    let ports = FakeRoostPorts::default();
    ports.workspaces.set_machine_identity(None);
    let (roost, keepers) = block_on(Roost::open(ports)).unwrap();
    assert_eq!(keepers.len(), 0);
    assert_eq!(roost.status().identity, None);
}
