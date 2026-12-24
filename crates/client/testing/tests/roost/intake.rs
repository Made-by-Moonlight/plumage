use super::*;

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
fn a_plume_added_while_intake_is_closed_takes_nothing() {
    let world = World::with_item("a");
    world.while_running(async |roost| {
        roost.set_intake_closed(true);
        world.0.harnesses.every_agent(builder());
        roost.add(&setup("barn"), Some(&source())).unwrap();
        world.wait(HOUR).await;
        assert_eq!(world.item("a").card.state, CardState::Open);
    });
}
