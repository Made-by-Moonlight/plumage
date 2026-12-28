use std::num::NonZeroU32;

use plumage_client_app::{Enforcement, PlumeRecords as _, ResourceLimit};

use super::*;

fn limit(count: u32) -> Option<NonZeroU32> {
    NonZeroU32::new(count)
}

fn slow_builder() -> FakeAgent {
    agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        FakeStep::Wait(MINUTE * 5),
        submit(),
    ])
}

fn two_plumes_and_two_items() -> World {
    let world = World::with_item("a");
    world.knows("snowy");
    world.add("b");
    world.0.harnesses.every_agent(slow_builder());
    world
}

#[test]
fn without_a_limit_every_plume_works_at_once() {
    let world = two_plumes_and_two_items();
    world.while_running(async |_| {
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 2);
    });
}

#[test]
fn a_limit_keeps_the_other_plumes_waiting_until_one_is_free() {
    let world = two_plumes_and_two_items();
    world.0.records.set_work_limit(limit(1)).unwrap();
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
        assert_eq!(roost.status().work_limit, limit(1));
        let waiting: Vec<_> = roost
            .status()
            .plumes
            .into_iter()
            .filter(|status| matches!(status.doing, Doing::WaitingForPlace { .. }))
            .collect();
        assert_eq!(waiting.len(), 1);
        assert_eq!(
            waiting[0].doing,
            Doing::WaitingForPlace {
                limit: limit(1).unwrap()
            }
        );
        assert!(!waiting[0].doing.is_in_trouble());
        assert_eq!(
            waiting[0].doing.words(world.0.clock.now()),
            "waiting for a free place, at most 1 plume at work at once"
        );

        world.wait(HOUR).await;
        assert!(world.is_done("a"));
        assert!(world.is_done("b"));
        assert_eq!(world.sessions(), 2);
    });
}

#[test]
fn lowering_the_limit_ends_nothing_and_new_work_waits_for_a_free_plume() {
    let world = two_plumes_and_two_items();
    world.add("c");
    world.0.records.set_work_limit(limit(2)).unwrap();
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 2);
        roost.set_work_limit(limit(1)).unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 2, "nothing was interrupted");
        assert_eq!(world.item("c").card.state, CardState::Open);

        world.wait(HOUR).await;
        assert!(world.is_done("c"));
    });
}

#[test]
fn raising_the_limit_lets_waiting_plumes_start_and_it_is_kept() {
    let world = two_plumes_and_two_items();
    world.0.records.set_work_limit(limit(1)).unwrap();
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
        roost.set_work_limit(None).unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 2);
    });
    assert_eq!(world.0.records.work_limit().unwrap(), None);
}

#[test]
fn a_limit_is_written_down_before_it_holds() {
    let world = World::new();
    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    roost.set_work_limit(limit(3)).unwrap();
    assert_eq!(world.0.records.work_limit().unwrap(), limit(3));
    let (reopened, _) = block_on(Roost::open(world.0.clone())).unwrap();
    assert_eq!(reopened.status().work_limit, limit(3));
}

#[test]
fn a_plume_halted_while_taking_work_does_not_keep_its_place() {
    let world = two_plumes_and_two_items();
    world.0.records.set_work_limit(limit(1)).unwrap();
    world.0.board.answer_after(MINUTE * 10);
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        roost.pause().await.unwrap();
        roost
            .remove(&plume("tawny"), UnsavedWork::Keep)
            .await
            .unwrap();
        world.0.board.answer_after(Duration::ZERO);
        roost.resume().unwrap();
        world.wait(HOUR).await;
        assert!(world.is_done("a"));
        assert!(world.is_done("b"));
    });
}

#[test]
fn the_limit_on_the_machine_is_written_down_and_shown() {
    let world = World::with_item("a");
    let machine = ResourceLimit {
        cores: NonZeroU32::new(4).unwrap(),
        memory_mib: std::num::NonZeroU64::new(8192).unwrap(),
    };
    world.while_running(async |roost| {
        assert_eq!(roost.status().resource_limit, None);
        roost.set_resource_limit(machine).unwrap();
        roost.note_enforcement(Enforcement::Enforced);
        let status = roost.status();
        assert_eq!(status.resource_limit, Some(machine));
        assert_eq!(status.enforcement, Some(Enforcement::Enforced));
    });
    assert_eq!(world.0.records.resource_limit().unwrap(), Some(machine));
}
