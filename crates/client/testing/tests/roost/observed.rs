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

fn renamed(id: &str, title: &str, status: ToolStatus) -> FakeStep {
    FakeStep::Event(HarnessEvent::ToolUpdated(ToolCall {
        id: id.to_owned(),
        title: title.to_owned(),
        kind: ToolKind::Execute,
        status,
        output: String::new(),
    }))
}

fn terminal_calls(command: impl Fn(u32) -> String) -> Vec<FakeStep> {
    (0..200)
        .flat_map(|number| {
            let id = number.to_string();
            [
                call(&id, "Terminal", ToolStatus::Running, ""),
                renamed(&id, &command(number), ToolStatus::Running),
                FakeStep::Wait(SECOND * 10),
                renamed(&id, &command(number), ToolStatus::Succeeded),
            ]
        })
        .collect()
}

#[test]
fn different_commands_started_as_terminal_keep_renewing() {
    let world = World::with_item("a");
    let steps = terminal_calls(|number| format!("command {number}"));
    world
        .0
        .harnesses
        .every_agent(agent([WHOAMI].into_iter().chain(steps)));
    world.during(MINUTE * 10, |_roost| {
        let said = world.0.board.status_of(&name("a")).unwrap();
        assert_ne!(said.phase, Phase::Stuck);
    });
    assert!(world.count("renew") > 10);
    assert!(!world.0.board.is_lapsed(&name("a")));
}

#[test]
fn one_command_started_as_terminal_again_and_again_is_not_renewed() {
    let world = World::with_item("a");
    let steps = terminal_calls(|_| "same command".to_owned());
    world
        .0
        .harnesses
        .every_agent(agent([WHOAMI].into_iter().chain(steps)));
    world.0.clock.run(async {
        let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
        let person = async {
            world.0.clock.sleep(MINUTE * 10).await;
            let said = world.0.board.status_of(&name("a")).unwrap();
            assert_eq!(said.phase, Phase::Stuck);
            let renewals = world.count("renew");
            world.0.clock.sleep(MINUTE).await;
            assert_eq!(world.count("renew"), renewals);
            roost.stop();
        };
        both(keep(keepers), person).await;
    });
}

#[test]
fn failures_are_counted_by_the_final_command() {
    let mixed = (0..10).flat_map(|number| {
        let id = number.to_string();
        let command = format!("command {number}");
        [
            call(&id, "Terminal", ToolStatus::Running, ""),
            renamed(&id, &command, ToolStatus::Failed),
            FakeStep::Wait(SECOND * 10),
        ]
    });
    let world = World::with_item("a");
    world
        .0
        .harnesses
        .every_agent(agent([WHOAMI].into_iter().chain(mixed)));
    world.doing_after(SECOND * 60);
    let said = world.0.board.status_of(&name("a")).unwrap();
    assert_ne!(said.phase, Phase::Stuck);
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

fn issue_after(steps: impl IntoIterator<Item = FakeStep>, wait: std::time::Duration) -> String {
    let world = World::with_item("a");
    world
        .0
        .harnesses
        .every_agent(agent([WHOAMI].into_iter().chain(steps)));
    world.doing_after(wait);
    let said = world.0.board.status_of(&name("a")).unwrap();
    said.issue
        .map_or_else(Default::default, |line| line.as_str().to_owned())
}

#[test]
fn an_agent_that_goes_quiet_is_flagged_before_it_is_stopped() {
    let issue = issue_after([FakeStep::Wait(MINUTE * 4)], MINUTE * 3);
    assert_eq!(issue, "gone quiet");
}

#[test]
fn an_agent_that_runs_long_is_flagged_while_it_still_runs() {
    let varied = (0..2000).flat_map(|number| {
        let title = format!("step {number}");
        [
            call(&number.to_string(), &title, ToolStatus::Running, ""),
            FakeStep::Wait(SECOND * 10),
            call(&number.to_string(), &title, ToolStatus::Succeeded, ""),
        ]
    });
    let issue = issue_after(varied, MINUTE * 60 * 5);
    assert_eq!(issue, "running for a long time");
}

#[test]
fn an_agent_whose_command_keeps_failing_is_flagged() {
    let failures = (0..10).flat_map(|number| {
        [
            call(&number.to_string(), "just check", ToolStatus::Running, ""),
            FakeStep::Wait(SECOND * 10),
            call(
                &number.to_string(),
                "just check",
                ToolStatus::Failed,
                "boom",
            ),
        ]
    });
    let world = World::with_item("a");
    world
        .0
        .harnesses
        .every_agent(agent([WHOAMI].into_iter().chain(failures)));
    world.doing_after(SECOND * 60);
    let said = world.0.board.status_of(&name("a")).unwrap();
    assert_eq!(said.phase, Phase::Stuck);
    assert_eq!(
        said.issue.map(|line| line.as_str().to_owned()).as_deref(),
        Some("the same command keeps failing")
    );
    assert!(!world.0.board.is_lapsed(&name("a")));
}

#[test]
fn a_command_that_passes_again_is_no_longer_flagged() {
    let steps = [
        call("1", "just check", ToolStatus::Failed, ""),
        call("2", "just check", ToolStatus::Failed, ""),
        call("3", "just check", ToolStatus::Succeeded, ""),
        call("4", "just check", ToolStatus::Failed, ""),
        FakeStep::Wait(SECOND * 20),
    ];
    assert_eq!(issue_after(steps, SECOND * 15), "");
}
