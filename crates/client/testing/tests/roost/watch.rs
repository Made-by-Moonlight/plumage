use plumage_client_app::{Heard, RoostControlError};

use super::*;

fn working() -> FakeAgent {
    agent([
        WHOAMI,
        say("starting"),
        tool(ToolStatus::Running),
        FakeStep::Wait(SECOND * 30),
        tool(ToolStatus::Succeeded),
        say("done"),
        FakeStep::Write("feature", "done"),
        submit(),
    ])
}

#[test]
fn a_watcher_sees_what_the_session_does_while_it_does_it() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(working());
    world.while_running(async |roost| {
        world.wait(SECOND * 10).await;
        let midway = roost.watch(&plume("tawny")).unwrap();
        assert!(matches!(
            midway.moments.back().map(|moment| &moment.heard),
            Some(Heard::Tool(call)) if call.status == ToolStatus::Running
        ));
        world.wait(MINUTE).await;
        let heard = roost.watch(&plume("tawny")).unwrap();
        let said: Vec<&Heard> = heard.moments.iter().map(|moment| &moment.heard).collect();
        assert!(matches!(said.first(), Some(Heard::Said(first)) if first.contains("starting")));
        assert!(
            said.iter().any(
                |one| matches!(one, Heard::Tool(call) if call.status == ToolStatus::Succeeded)
            )
        );
    });
}

#[test]
fn watching_never_reaches_the_session() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(working());
    world.while_running(async |roost| {
        world.wait(SECOND * 10).await;
        let (prompts, status) = (world.0.harnesses.prompts(), roost.status());
        for _ in 0..5 {
            roost.watch(&plume("tawny")).unwrap();
            world.wait(SECOND).await;
        }
        assert_eq!(world.0.harnesses.prompts(), prompts);
        assert_eq!(roost.status().plumes[0].plume, status.plumes[0].plume);
        world.wait(MINUTE).await;
    });
    assert_eq!(world.0.board.submissions(), 1);
}

#[test]
fn only_a_plume_here_can_be_watched() {
    let world = World::new();
    world.while_running(async |roost| {
        assert!(matches!(
            roost.watch(&plume("nobody")),
            Err(RoostControlError::UnknownPlume)
        ));
    });
}
