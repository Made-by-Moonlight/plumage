use plumage_client_app::{Heard, RoostControlError};
use plumage_kernel::UnixMillis;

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

fn thinking(text: &str) -> FakeStep {
    FakeStep::Event(HarnessEvent::Thought(text.to_owned()))
}

#[test]
fn thoughts_are_watched_apart_from_what_is_said_and_a_long_think_does_not_end_the_session() {
    let world = World::with_item("a");
    let long_think = (0..6).flat_map(|number| {
        [
            thinking(&format!("idea {number} ")),
            FakeStep::Wait(MINUTE * 3),
        ]
    });
    world.0.harnesses.next_agent(agent(
        [WHOAMI, say("starting")]
            .into_iter()
            .chain(long_think)
            .chain([say("done"), FakeStep::Write("feature", "done"), submit()]),
    ));
    world.while_running(async |roost| {
        world.wait(MINUTE * 10).await;
        let heard = roost.watch(&plume("tawny")).unwrap();
        let thoughts: Vec<&Heard> = heard
            .moments
            .iter()
            .map(|moment| &moment.heard)
            .filter(|heard| matches!(heard, Heard::Thought(_)))
            .collect();
        assert!(matches!(thoughts.as_slice(), [Heard::Thought(all)] if all.contains("idea 0 idea 1")));
        assert!(heard.moments.iter().any(|moment| matches!(&moment.heard, Heard::Said(said) if said.contains("starting") && !said.contains("idea"))));
        world.wait(MINUTE * 20).await;
    });
    assert_eq!(world.0.board.submissions(), 1);
}

#[test]
fn a_session_that_ended_can_still_be_read_by_when_it_began() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(working());
    world.while_running(async |roost| {
        world.wait(MINUTE * 2).await;
        let began = world.item("a").sessions[0].started_at;
        let read = roost.read_session(&plume("tawny"), began).unwrap();
        assert!(
            read.moments.iter().any(
                |moment| matches!(&moment.heard, Heard::Said(said) if said.contains("starting"))
            )
        );
        let other = roost
            .read_session(&plume("tawny"), UnixMillis::new(began.get() + 1))
            .unwrap();
        assert!(other.moments.is_empty());
    });
}

#[test]
fn only_a_plume_here_has_sessions_to_read() {
    let world = World::new();
    world.while_running(async |roost| {
        assert!(matches!(
            roost.read_session(&plume("nobody"), UnixMillis::new(0)),
            Err(RoostControlError::UnknownPlume)
        ));
    });
}
