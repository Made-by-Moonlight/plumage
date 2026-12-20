use plumage_kernel::Phase;

use super::*;

const SECRET: &str = "hunter2-from-the-command";
const PRINTED: &str = "hunter2-from-the-output";

fn call(id: &str, title: &str, status: ToolStatus, output: &str) -> FakeStep {
    FakeStep::Event(HarnessEvent::ToolStarted(ToolCall {
        id: id.to_owned(),
        title: title.to_owned(),
        kind: ToolKind::Execute,
        status,
        output: output.to_owned(),
    }))
}

#[test]
fn what_the_agent_does_is_sent_often_enough_but_not_too_often() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(agent([
        WHOAMI,
        call("1", SECRET, ToolStatus::Running, PRINTED),
        FakeStep::Wait(SECOND * 50),
        call("1", SECRET, ToolStatus::Succeeded, PRINTED),
        FakeStep::Write("feature", "done"),
        submit(),
    ]));
    world.during(SECOND * 40, |_roost| {
        let said = world.0.board.status_of(&name("a")).unwrap();
        assert_eq!(said.phase, Phase::Checking);
        assert!(said.line.as_str().starts_with("running a command"));
    });
    let reports = world.count("report_status");
    assert!(
        (2..=12).contains(&reports),
        "{reports} reports in under a minute"
    );
}

#[test]
fn the_summary_names_neither_the_command_nor_its_output() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(agent([
        WHOAMI,
        call("1", SECRET, ToolStatus::Running, PRINTED),
        FakeStep::Wait(SECOND * 30),
        call("1", SECRET, ToolStatus::Succeeded, PRINTED),
        FakeStep::Write("feature", "done"),
        submit(),
    ]));
    world.doing_after(MINUTE);
    let said = world.0.board.status_of(&name("a")).unwrap();
    let everything = format!("{said:?}");
    assert!(!everything.contains(SECRET), "{everything}");
    assert!(!everything.contains(PRINTED), "{everything}");
    assert!(world.count("report_status") > 0);
}

#[test]
fn an_agent_that_repeats_one_call_is_not_renewed() {
    let world = World::with_item("a");
    let repeats = (0..200).flat_map(|number| {
        [
            call(&number.to_string(), "same", ToolStatus::Running, ""),
            FakeStep::Wait(SECOND * 10),
            call(&number.to_string(), "same", ToolStatus::Succeeded, ""),
        ]
    });
    world
        .0
        .harnesses
        .every_agent(agent([WHOAMI].into_iter().chain(repeats)));
    world.0.clock.run(async {
        let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
        let person = async {
            world.0.clock.sleep(MINUTE * 10).await;
            let said = world.0.board.status_of(&name("a")).unwrap();
            assert_eq!(said.phase, Phase::Stuck);
            assert!(said.issue.is_some());
            let renewals = world.count("renew");
            world.0.clock.sleep(MINUTE).await;
            assert_eq!(world.count("renew"), renewals);
            assert!(world.0.board.is_lapsed(&name("a")));
            roost.stop();
        };
        both(keep(keepers), person).await;
    });
}

#[test]
fn an_agent_that_varies_its_calls_keeps_renewing() {
    let world = World::with_item("a");
    let varied = (0..200).flat_map(|number| {
        let title = format!("step {number}");
        [
            call(&number.to_string(), &title, ToolStatus::Running, ""),
            FakeStep::Wait(SECOND * 10),
            call(&number.to_string(), &title, ToolStatus::Succeeded, ""),
        ]
    });
    world
        .0
        .harnesses
        .every_agent(agent([WHOAMI].into_iter().chain(varied)));
    world.during(MINUTE * 10, |_roost| {
        let said = world.0.board.status_of(&name("a")).unwrap();
        assert_ne!(said.phase, Phase::Stuck);
    });
    assert!(world.count("renew") > 10);
}
