use plumage_client_app::{
    CheckEnd, CheckoutError, Conversation, Inquiry, PromptError, RoostControlError, RunCheckError,
    Tally, Toolchain, ToolchainVariable, Workspaces,
};
use plumage_client_testing::{FakeChecks, check_contract};
use plumage_kernel::{CheckOutput, Choices, CommitId, Statement};

use super::*;

const CHECK: &str = "just test";

pub(super) fn writes(text: &'static str) -> FakeAgent {
    agent([WHOAMI, FakeStep::Write("feature", text), submit()])
}

fn handoff() -> FakeStep {
    FakeStep::Call(AgentCall::SaveHandoff(Handoff {
        done: prose("Some."),
        learned: None,
        left: Some(prose("The rest.")),
    }))
}

impl World {
    pub(super) fn with_check() -> Self {
        let world = Self::new();
        world.add_checked("a", &[CHECK]);
        let check = FakeCheck::Expects("feature", "done");
        world.0.checks.on(CHECK, check);
        world
    }

    fn tries(&self, raw: &str) -> u32 {
        match self.item(raw).card.state {
            CardState::Claimed { failed_tries, .. } => failed_tries,
            CardState::Open | CardState::Waiting(_) | CardState::Done { .. } => 0,
        }
    }

    fn output(&self, raw: &str) -> String {
        let checked = self.item(raw).result.unwrap().checked.unwrap();
        checked.runs[0]
            .output
            .as_ref()
            .map_or_else(Default::default, CheckOutput::to_string)
    }

    fn submitted(&self, raw: &str) -> Option<CommitId> {
        self.item(raw).result.and_then(|result| result.final_commit)
    }
}

#[test]
fn the_fake_runner_keeps_the_contract() {
    let checks = FakeChecks::default();
    for (command, check) in check_contract::scripted() {
        checks.on(command, check);
    }
    let folder = std::path::Path::new("/checks");
    let kept = block_on(check_contract::run(&checks, folder, MINUTE));
    assert_eq!(kept, Ok(()));
}

#[test]
fn passing_checks_close_the_item_and_free_the_plume() {
    let world = World::with_check();
    world.add("b");
    world.0.harnesses.every_agent(writes("done"));
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    world.has_finished("b", &status.doing);
    assert_eq!(world.output("a"), "as expected");
    assert_eq!((world.sessions(), world.0.board.reports()), (2, 2));
    assert_eq!(world.0.checks.ran().len(), 1);
    assert_eq!(world.0.workspaces.checkouts(), 0, "no disk space is kept");
}

#[test]
fn every_check_runs_in_a_checkout_of_its_own_and_one_failure_fails_the_work() {
    let world = World::new();
    world.add_checked("a", &["just check", CHECK, "just lint"]);
    let fails = FakeCheck::Ends(CheckEnd::Exited(1), b"\x1b[31mred\x1b[0m".to_vec());
    world.0.checks.on("just check", fails);
    world.0.harnesses.next_agent(builder());
    world.0.harnesses.next_agent(endless([]));
    world.doing_after(MINUTE);
    let folder = &world.0.harnesses.launches()[0].workspace;
    let ran = world.0.checks.ran();
    assert_eq!(ran.len(), 3);
    assert!(ran.iter().all(|order| order.folder != *folder));
    assert_eq!(ran[0].limit, HOUR);
    assert_eq!(world.count("open_checkout"), 3, "made whole for each check");
    assert_eq!(world.output("a"), "red\n[it exited with 1]");
    assert_eq!(world.tries("a"), 1);
}

#[test]
fn a_failure_goes_back_to_the_same_session_until_it_passes() {
    let world = World::with_check();
    world.0.harnesses.next_agent(writes("half"));
    world.0.harnesses.next_agent(writes("more"));
    world.0.harnesses.next_agent(writes("done"));

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    assert_eq!(world.record().tally, Tally::default());
    assert_eq!(world.record().conversation, None);
    assert_eq!((world.sessions(), world.0.board.reports()), (3, 3));
    let launches = world.0.harnesses.launches();
    let resumed: Vec<_> = launches
        .iter()
        .map(|launch| launch.resume.as_ref().map(|id| id.as_str().to_owned()))
        .collect();
    let first = Some("fake-1".to_owned());
    assert_eq!(resumed, [None, first.clone(), first]);
    let prompts = world.0.harnesses.prompts();
    for (prompt, told) in [(&prompts[1], "try 1 of 3"), (&prompts[2], "try 2 of 3")] {
        assert!(
            prompt.contains(told)
                && prompt.contains("| $ just test\n| feature must say done\n| [it exited with 1]")
                && prompt.contains("`whoami`")
                && prompt.contains("`submit`"),
            "{prompt}"
        );
    }
    assert_eq!(world.count("release"), 0);
}

#[test]
fn an_agent_is_told_the_end_of_long_output_and_never_too_much() {
    let world = World::new();
    let names: Vec<String> = (0..20)
        .map(|number| format!("just part-{number}"))
        .collect();
    let checks: Vec<&str> = names.iter().map(String::as_str).collect();
    world.add_checked("a", &checks);
    for check in &checks {
        let printed = format!("{}the end", "noise\n".repeat(50_000));
        let fails = FakeCheck::Ends(CheckEnd::Exited(1), printed.into_bytes());
        world.0.checks.on(check, fails);
    }
    world.0.harnesses.next_agent(builder());
    world.0.harnesses.next_agent(endless([]));
    world.doing_after(MINUTE);
    let prompt = &world.0.harnesses.prompts()[1];
    assert!(prompt.chars().count() < 7_000, "{}", prompt.len());
    assert!(prompt.contains("the end") && prompt.contains("(15 more failed)"));
}

#[test]
fn an_identical_submission_is_checked_again_and_counts() {
    let world = World::with_check();
    world.0.harnesses.every_agent(writes("half"));
    world.doing_after(HOUR);
    assert_eq!((world.0.board.reports(), world.sessions()), (3, 3));
    assert_eq!(world.record().duty, Duty::Free);
}

#[test]
fn after_three_tries_the_work_is_saved_and_given_back_with_the_reason() {
    let world = World::with_check();
    world.0.harnesses.every_agent(writes("half"));

    let status = world.doing_after(HOUR * 24);

    assert_eq!(status.doing, Doing::Idle);
    assert_eq!((world.sessions(), world.0.board.reports()), (3, 3));
    let item = world.item("a");
    assert_eq!(item.card.state, CardState::Open);
    let note = item.progress.last().unwrap();
    assert!(note.done.as_str().contains("its checks failed 3 times"));
    let left = note.left.as_ref().unwrap().as_str();
    assert!(
        left.contains("$ just test\nfeature must say done"),
        "{left}"
    );
    assert_eq!(world.record().tally.given_back, 1);
    assert_eq!(world.record().conversation, None);
}

#[test]
fn a_plume_whose_items_keep_failing_stops_spending() {
    let world = World::new();
    let check = FakeCheck::Expects("feature", "done");
    world.0.checks.on(CHECK, check);
    for raw in ["a", "b", "c"] {
        world.add_checked(raw, &[CHECK]);
    }
    world.0.harnesses.every_agent(writes("half"));
    let status = world.doing_after(MINUTE * 50);
    assert!(held_because(&status).contains("the checks of b failed 3 times"));
    assert_eq!(world.sessions(), 6);
    assert_eq!(world.item("c").card.state, CardState::Open);
}

#[test]
fn a_plume_whose_items_kept_failing_tries_one_later_and_carries_on_if_it_works() {
    let world = World::new();
    let check = FakeCheck::Expects("feature", "done");
    world.0.checks.on(CHECK, check);
    for raw in ["a", "b", "c"] {
        world.add_checked(raw, &[CHECK]);
    }
    for _ in 0..6 {
        world.0.harnesses.next_agent(writes("half"));
    }
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR * 3);

    world.has_finished("c", &status.doing);
    assert_eq!(world.sessions(), 7);
    assert_eq!(world.record().faulty, None);
    assert_eq!(world.record().tally.given_back, 0);
}

#[test]
fn each_trial_that_fails_doubles_the_wait_for_the_next() {
    let world = World::new();
    let check = FakeCheck::Expects("feature", "done");
    world.0.checks.on(CHECK, check);
    for raw in ["a", "b", "c", "d"] {
        world.add_checked(raw, &[CHECK]);
    }
    world.0.harnesses.every_agent(writes("half"));

    let status = world.doing_after(MINUTE * 150);

    assert!(held_because(&status).contains("the checks of c failed 3 times"));
    assert_eq!(world.sessions(), 9);
    assert_eq!(world.record().tally.given_back, 3);
    assert_eq!(world.item("d").card.state, CardState::Open);
}

#[test]
fn unfinished_sessions_between_failures_are_still_bounded() {
    let world = World::with_check();
    world.0.harnesses.next_agent(writes("half"));
    world.0.harnesses.every_agent(agent([WHOAMI]));
    world.doing_after(HOUR * 24);
    assert_eq!(
        world.sessions(),
        4,
        "one that submitted and three that did not"
    );
    let note = &world.item("a").progress[0];
    assert!(note.done.as_str().contains("3 sessions in a row"));
}

#[test]
fn a_harness_that_cannot_go_on_gets_a_fresh_session_that_is_told_what_failed() {
    let world = World::with_check();
    world.0.harnesses.next_agent(writes("half"));
    world.0.harnesses.next_agent(writes("done"));
    world.0.harnesses.start_after(SECOND);
    world.while_running(async |roost| {
        let outage = StartSessionError::CannotResume;
        world.wait(SECOND / 2).await;
        world.0.harnesses.fail_next_start(outage);
        world.wait(MINUTE).await;
        world.has_finished("a", &doing(roost));
    });
    let launches = world.0.harnesses.launches();
    assert_eq!(launches.len(), 3);
    assert!(launches[1].resume.is_some() && launches[2].resume.is_none());
    assert_eq!(
        world.0.harnesses.prompts()[1],
        world.0.harnesses.prompts()[0],
        "`whoami` tells the rest"
    );
}

#[test]
fn a_check_that_takes_too_long_failed_and_says_so() {
    let world = World::with_check();
    world.0.checks.on(CHECK, FakeCheck::Takes(HOUR * 2));
    world.0.harnesses.next_agent(builder());
    world.0.harnesses.next_agent(endless([]));
    world.while_running(async |roost| {
        world.wait(MINUTE * 59).await;
        let Doing::Checking {
            item,
            check,
            number,
            of,
        } = doing(roost)
        else {
            panic!("{:?}", doing(roost));
        };
        assert_eq!((item, check.as_str(), number, of), (name("a"), CHECK, 1, 1));
        assert!(world.is_held("a", "tawny"), "its claim was renewed");
        world.wait(MINUTE * 2).await;
    });
    assert_eq!(world.tries("a"), 1);
    assert!(world.output("a").contains("still running after 3600s"));
}

#[test]
fn a_check_that_could_not_run_is_not_a_failed_try() {
    let world = World::with_check();
    world.0.harnesses.every_agent(writes("done"));
    let refused = || Fault::new(InjectedFault);
    world.0.checks.fail_next(RunCheckError::NoSpace { left: 5 });
    world
        .0
        .checks
        .fail_next(RunCheckError::CannotLaunch(refused()));
    let gone = RunCheckError::BadFolder("gone".into());
    world.0.checks.fail_next(gone);
    let stuck = StopSessionError::StillRunning(vec![7]);
    world.0.checks.fail_next(RunCheckError::NotEnded(stuck));
    let full = SaveRecordError::Unavailable(refused());
    world.0.checks.fail_next(RunCheckError::NotRecorded(full));
    let files = &world.0.workspaces;
    let remote = CheckoutError::RemoteUnreachable("no route".to_owned());
    let commit = CommitId::parse(&"ab".repeat(20)).unwrap();
    for error in [
        remote,
        CheckoutError::Busy,
        CheckoutError::UnknownCommit(commit),
        CheckoutError::Unavailable(refused()),
    ] {
        files.fail_next_checkout(error);
    }

    world.while_running(async |roost| {
        world.wait(SECOND * 12).await;
        let Doing::Held { why, .. } = doing(roost) else {
            panic!("{:?}", doing(roost));
        };
        assert!(
            why.contains("could not be checked") || why.contains("remote"),
            "{why}"
        );
        assert_eq!((world.tries("a"), world.0.board.reports()), (0, 0));
        world.wait(HOUR * 2).await;
        world.has_finished("a", &doing(roost));
    });
    assert_eq!((world.sessions(), world.0.board.reports()), (1, 1));
}

#[test]
fn a_claim_is_kept_while_checks_have_to_wait() {
    let world = World::with_check();
    world.0.harnesses.every_agent(writes("done"));
    for _ in 0..200 {
        world.0.checks.fail_next(RunCheckError::NoSpace { left: 5 });
    }
    world.while_running(async |roost| {
        for _ in 0..60 {
            world.wait(MINUTE).await;
            assert!(world.is_held("a", "tawny") && !world.0.board.is_lapsed(&name("a")));
        }
        assert!(matches!(doing(roost), Doing::Held { .. }));
        world.0.board.finish(&name("a"));
        world.wait(MINUTE / 2).await;
        world.has_finished("a", &doing(roost));
    });
}

#[test]
fn results_wait_for_a_server_that_is_away_and_are_not_run_again() {
    let world = World::with_check();
    world.0.checks.on(CHECK, FakeCheck::Takes(SECOND * 20));
    world.0.harnesses.every_agent(writes("done"));
    world.while_running(async |roost| {
        world.wait(SECOND * 10).await;
        world.0.board.go_offline(true);
        world.wait(MINUTE * 10).await;
        assert!(matches!(doing(roost), Doing::Held { .. }));
        world.0.board.go_offline(false);
        world.0.board.lose_next_report();
        world.wait(MINUTE * 20).await;
        world.has_finished("a", &doing(roost));
    });
    assert_eq!(world.0.checks.ran().len(), 1);
    assert_eq!(world.0.board.reports(), 1, "what was reported counts once");
}

#[test]
fn a_pause_stops_checks_at_once_and_they_run_again_later() {
    for moment in 1..25 {
        let world = World::with_check();
        world.0.checks.on(CHECK, FakeCheck::Takes(SECOND * 10));
        world.0.board.answer_after(SECOND / 2);
        world.0.harnesses.every_agent(builder());
        world.while_running(async |roost| {
            world.wait(SECOND * moment).await;
            let asked = world.0.clock.now();
            roost.pause().await.unwrap();
            assert_eq!(world.0.clock.now(), asked, "a pause waits for nothing");
            assert_eq!(world.0.harnesses.running(), 0, "after {moment} s");
            world.wait(HOUR).await;
            assert!(matches!(doing(roost), Doing::Paused { .. }));
            assert_eq!(world.0.harnesses.running(), 0);
            roost.resume().unwrap();
            world.wait(MINUTE).await;
            world.has_finished("a", &doing(roost));
        });
        assert_eq!(world.0.board.reports(), 1, "after {moment} s");
        assert_eq!(world.record().tally, Tally::default());
    }
}

#[test]
fn a_lapsed_claim_is_taken_again_and_a_lost_one_ends_the_checks_and_keeps_the_work() {
    for taken in [false, true] {
        let world = World::with_check();
        world.0.checks.on(CHECK, FakeCheck::Takes(MINUTE * 30));
        world.0.harnesses.every_agent(builder());
        world.while_running(async |roost| {
            world.wait(MINUTE).await;
            world.0.board.go_offline(true);
            world.wait(MINUTE * 2).await;
            assert!(world.0.harnesses.running() == 1, "the check goes on");
            world.0.board.go_offline(false);
            assert!(world.0.board.is_lapsed(&name("a")));
            if taken {
                world.give_to_barn("a").await;
            }
            world.wait(MINUTE / 2).await;
            assert_eq!(world.0.harnesses.running(), usize::from(!taken));
            world.wait(MINUTE * 40).await;
            assert_eq!(doing(roost), Doing::Idle);
        });
        assert_eq!(world.is_done("a"), !taken);
        assert_eq!(world.0.board.reports(), usize::from(!taken));
        assert!(world.submitted("a").is_some());
        assert_eq!(world.record().tally.lost, u32::from(taken));
        assert_eq!(world.0.workspaces.checkouts(), 0);
    }
}

#[test]
fn a_person_may_say_how_the_checks_went_while_they_run() {
    for failed in [false, true] {
        let world = World::with_check();
        world.0.checks.on(CHECK, FakeCheck::Takes(HOUR / 2));
        world.0.harnesses.next_agent(writes("half"));
        world.0.harnesses.next_agent(endless([WHOAMI]));
        world.while_running(async |roost| {
            world.wait(MINUTE).await;
            assert!(matches!(doing(roost), Doing::Checking { .. }));
            let actions = plumage_client_app::BoardActions {
                api: &world.0.board,
            };
            let failed = if failed {
                vec![CHECK.parse().unwrap()]
            } else {
                Vec::new()
            };
            let (item, tawny) = (name("a"), plume("tawny"));
            let reported = actions.report_checks_by_hand(&item, &tawny, &failed);
            reported.await.unwrap();
            world.wait(MINUTE / 2).await;
            if failed.is_empty() {
                world.has_finished("a", &doing(roost));
            } else {
                assert_eq!(doing(roost), Doing::Working { item: name("a") });
                assert!(world.0.harnesses.prompts()[1].contains("try 1 of 3"));
            }
        });
        assert_eq!(world.0.board.reports(), 1);
        assert_eq!(world.tries("a"), u32::from(failed));
    }
}

#[test]
fn work_changed_after_it_was_checked_is_checked_again() {
    let world = World::with_check();
    world.0.checks.on(CHECK, FakeCheck::Takes(SECOND * 8));
    world.0.harnesses.every_agent(writes("done"));
    let other = world
        .0
        .workspaces
        .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "feature", "other")
        .unwrap();
    world.while_running(async |roost| {
        world.wait(SECOND * 4).await;
        let submission = Submission {
            summary: prose("Another."),
            final_commit: Some(other.clone()),
        };
        let tawny = plume("tawny");
        world
            .0
            .board
            .submit(&name("a"), &tawny, &submission)
            .await
            .unwrap();
        world.wait(MINUTE).await;
        world.has_finished("a", &doing(roost));
    });
    assert_eq!(world.submitted("a"), Some(other));
    assert_eq!(
        (world.0.checks.ran().len(), world.0.board.reports()),
        (2, 1)
    );
}

#[test]
fn a_roost_killed_anywhere_checks_reports_and_counts_each_try_once() {
    let mut steps = 0;
    for number in 0.. {
        let mut reached = false;
        for kill in [Kill::BeforeWriting, Kill::AfterWriting] {
            let world = World::with_check();
            world.0.harnesses.outlive_the_roost();
            world.0.harnesses.next_agent(writes("half"));
            world.0.harnesses.next_agent(writes("more"));
            world.0.harnesses.every_agent(writes("done"));
            let kill = kill(world.0.records.writes() + number);
            world.0.records.kill_the_roost(Some(kill));
            let clock = world.0.clock.clone();
            let killed = catch_unwind(AssertUnwindSafe(|| {
                clock.run(async {
                    let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
                    let person = async {
                        clock.sleep(MINUTE * 10).await;
                        roost.stop();
                    };
                    both(keep(keepers), person).await;
                });
            }));
            world.0.records.kill_the_roost(None);
            let Err(payload) = killed else { continue };
            assert!(payload.is::<Killed>());
            reached = true;

            let opened = block_on(Roost::open(world.0.clone())).unwrap();
            assert_eq!(world.0.harnesses.running(), 0, "{kill:?}");
            drop(opened);
            let status = world.doing_after(HOUR);

            world.has_finished("a", &status.doing);
            let (submitted, reported) = (world.0.board.submissions(), world.0.board.reports());
            assert!((3..=4).contains(&submitted), "{kill:?}");
            assert_eq!(reported, 3, "{kill:?}");
            assert_eq!(world.record().tally, Tally::default(), "{kill:?}");
            assert_eq!(world.count("release"), 0, "{kill:?}");
            assert_eq!(world.0.workspaces.checkouts(), 0, "{kill:?}");
        }
        if !reached {
            steps = number;
            break;
        }
    }
    assert!(steps > 20, "only {steps} writes");
}

#[test]
fn a_roost_killed_while_giving_back_still_gives_back_once() {
    let mut killed_after_the_last_report = 0;
    for number in 0.. {
        let world = World::with_check();
        world.0.harnesses.every_agent(writes("half"));
        let kill = Kill::BeforeWriting(world.0.records.writes() + number);
        world.0.records.kill_the_roost(Some(kill));
        let clock = world.0.clock.clone();
        let killed = catch_unwind(AssertUnwindSafe(|| {
            clock.run(async {
                let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
                let person = async {
                    clock.sleep(MINUTE * 10).await;
                    roost.stop();
                };
                both(keep(keepers), person).await;
            });
        }));
        world.0.records.kill_the_roost(None);
        if killed.is_ok() {
            break;
        }
        killed_after_the_last_report += usize::from(world.0.board.reports() == 3);
        let status = world.doing_after(HOUR);
        assert_eq!(status.doing, Doing::Idle, "{kill:?}");
        assert_eq!(world.0.board.reports(), 3, "{kill:?}");
        assert_eq!(world.count("release"), 1, "{kill:?}");
        assert_eq!(world.item("a").progress.len(), 1, "{kill:?}");
    }
    assert!(killed_after_the_last_report > 0);
}

#[test]
fn work_left_unchecked_by_an_earlier_roost_is_checked() {
    let world = World::with_check();
    world.0.checks.on(CHECK, FakeCheck::Takes(HOUR / 2));
    world.0.harnesses.every_agent(writes("done"));
    world.doing_after(MINUTE);
    let mut record = world.record();
    assert_eq!(
        record.duty,
        Duty::Submitted {
            item: name("a"),
            repo: repo()
        }
    );
    record.conversation = None;
    plumage_client_app::PlumeRecords::store(&world.0.records, &record).unwrap();
    world.0.clock.set(world.0.clock.now().plus(HOUR));
    world
        .0
        .checks
        .on(CHECK, FakeCheck::Expects("feature", "done"));
    let status = world.doing_after(MINUTE);
    world.has_finished("a", &status.doing);
    assert_eq!(world.sessions(), 1);
}

#[test]
fn an_agent_that_just_stops_is_asked_to_carry_on_in_the_same_session() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(agent([WHOAMI]));
    world.0.harnesses.next_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        submit(),
    ]));
    let status = world.doing_after(MINUTE);
    world.has_finished("a", &status.doing);
    assert_eq!(world.sessions(), 1);
    let prompts = world.0.harnesses.prompts();
    assert_eq!(prompts.len(), 2);
    for choice in ["`submit`", "`save_handoff`", "`ask`", "`release`"] {
        assert!(prompts[1].contains(choice));
    }

    let world = World::with_item("a");
    world.0.harnesses.every_agent(agent([WHOAMI]));
    world.doing_after(HOUR * 5);
    assert_eq!(
        (world.sessions(), world.0.harnesses.prompts().len()),
        (3, 13)
    );
    assert_eq!(world.item("a").card.state, CardState::Open);
}

#[test]
fn a_turn_that_changed_the_files_does_not_count_toward_giving_up() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(agent([WHOAMI]));
    for text in ["one", "two", "three", "four", "five", "six"] {
        world
            .0
            .harnesses
            .next_agent(agent([FakeStep::Write("feature", text)]));
    }
    world.0.harnesses.next_agent(agent([submit()]));
    let status = world.doing_after(MINUTE);
    world.has_finished("a", &status.doing);
    assert_eq!(world.sessions(), 1);
    assert_eq!(world.0.harnesses.prompts().len(), 8);
}

#[test]
fn a_handoff_is_an_answer_and_the_next_session_starts_fresh() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(agent([WHOAMI, handoff()]));
    world.0.harnesses.next_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        submit(),
    ]));
    let status = world.doing_after(MINUTE);
    world.has_finished("a", &status.doing);
    assert_eq!(
        (world.sessions(), world.0.harnesses.prompts().len()),
        (2, 2)
    );
    assert_eq!(world.0.harnesses.launches()[1].resume, None);
    assert_eq!(world.count("prepare"), 1, "in the same files");

    let world = World::with_item("a");
    let more = FakeStep::Write("draft", "half");
    world
        .0
        .harnesses
        .next_agent(agent([WHOAMI, handoff(), more]));
    world.0.harnesses.next_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        submit(),
    ]));
    world.doing_after(MINUTE);
    assert_eq!(world.sessions(), 2, "files written later do not undo it");
}

#[test]
fn nobody_is_asked_who_was_cut_off_or_could_not_reach_the_server() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(FakeAgent {
        ending: FakeEnding::Ends(TurnEnd::Refused),
        ..agent([WHOAMI])
    });
    world.0.harnesses.next_agent(fails([WHOAMI]));
    world.0.harnesses.every_agent(builder());
    let status = world.doing_after(MINUTE);
    world.has_finished("a", &status.doing);
    assert_eq!(
        (world.sessions(), world.0.harnesses.prompts().len()),
        (3, 3)
    );
    let failed = PromptError::Failed("x".to_owned());
    assert!(failed.to_string().contains('x'));
}

#[test]
fn a_verifier_without_a_verdict_is_asked_and_then_bounded() {
    let judge = FakeStep::Call(AgentCall::Submit {
        summary: prose("Seen it."),
        verdict: Some(Verdict::Pass),
        commit: None,
        evidence: None,
        points: Vec::new(),
        results: None,
    });
    for answer in [Some(judge), None] {
        let world = World::with_item("a");
        let workspaces = &world.0.workspaces;
        let commit = workspaces
            .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "feature", "done")
            .unwrap();
        let (barn, submission) = (
            plume("barn"),
            Submission {
                summary: prose("Done."),
                final_commit: Some(commit),
            },
        );
        block_on(world.0.board.claim(&name("a"), &barn)).unwrap();
        block_on(world.0.board.submit(&name("a"), &barn, &submission)).unwrap();
        world.0.board.finish(&name("a"));
        world.add_verification("verify-a", Some("a"));
        let judged = answer.is_some();
        world.0.harnesses.next_agent(agent([WHOAMI]));
        if let Some(judge) = answer {
            world.0.harnesses.next_agent(agent([judge]));
        }
        world.0.harnesses.every_agent(agent([WHOAMI]));

        world.doing_after(HOUR * 24);

        assert_eq!(world.sessions(), if judged { 1 } else { 3 });
        assert_eq!(world.is_done("verify-a"), judged);
        assert_eq!(world.record().duty, Duty::Free);
        assert_eq!(world.0.checks.ran(), [], "a verification has no checks");
        assert_eq!(world.count("release"), usize::from(!judged));
    }
}

#[test]
fn a_conversation_that_was_cut_short_after_failing_hears_of_it_from_whoami() {
    let world = World::with_check();
    world.0.harnesses.next_agent(writes("half"));
    world.0.harnesses.next_agent(endless([WHOAMI]));
    world.0.harnesses.every_agent(writes("done"));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        roost.pause().await.unwrap();
        assert!(matches!(
            world.record().conversation,
            Some(Conversation {
                submitted: false,
                ..
            })
        ));
        roost.resume().unwrap();
        world.wait(MINUTE).await;
        world.has_finished("a", &doing(roost));
    });
    let prompts = world.0.harnesses.prompts();
    assert!(prompts[1].contains("try 1 of 3"));
    assert!(prompts[2].starts_with("You were interrupted."));
}

fn ask(question: &str) -> FakeStep {
    FakeStep::Call(AgentCall::Ask(Inquiry {
        statement: Statement {
            question: question.parse().unwrap(),
            why_it_matters: prose("It names the page."),
            facts: prose("Both fit."),
            choices: Choices::default(),
        },
        so_far: None,
    }))
}

#[test]
fn asking_is_neither_giving_up_nor_leaving_work_unfinished() {
    let world = World::with_item("a");
    for number in 1..=6 {
        world.0.harnesses.next_agent(agent([WHOAMI, ask("Which?")]));
        world.doing_after(MINUTE);
        assert!(matches!(world.item("a").card.state, CardState::Waiting(_)));
        assert_eq!(world.sessions(), number, "nobody is started on it");
        let record = world.record();
        assert_eq!(record.duty, Duty::Free);
        assert_eq!(record.tally, Tally::default());
        let id = format!("a-q{number}").parse().unwrap();
        let answer = "That.".parse().unwrap();
        block_on(world.0.board.answer(&id, &plume("barn"), &answer)).unwrap();
    }
    world.0.harnesses.next_agent(builder());
    let status = world.doing_after(MINUTE);
    world.has_finished("a", &status.doing);
    assert_eq!(world.count("release"), 0);
}

#[test]
fn a_roost_that_never_heard_its_question_was_asked_lets_the_item_go() {
    let world = World::with_item("a");
    world.0.board.lose_next_question();
    world.0.harnesses.next_agent(agent([WHOAMI, ask("Which?")]));
    world.doing_after(HOUR);
    assert_eq!(world.sessions(), 1);
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.item("a").questions.len(), 1);
    assert!(matches!(world.item("a").card.state, CardState::Waiting(_)));
}

#[test]
fn explaining_counts_for_nothing_either_and_the_item_is_finished_after_it() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(agent([WHOAMI, ask("Which?")]));
    world.doing_after(MINUTE);
    let id = "a-q1".parse().unwrap();
    for round in 1..=6 {
        block_on(world.0.board.request_context(&id, &plume("barn"), None)).unwrap();
        world
            .0
            .harnesses
            .next_agent(agent([WHOAMI, ask("Which name?")]));
        world.doing_after(MINUTE);
        assert!(matches!(world.item("a").card.state, CardState::Waiting(_)));
        assert_eq!(world.sessions(), 1 + round);
        assert_eq!(world.record().tally, Tally::default());
    }
    let item = world.item("a");
    assert_eq!(
        (item.questions.len(), item.questions[0].later.len()),
        (1, 12)
    );
    let answer = "That.".parse().unwrap();
    block_on(world.0.board.answer(&id, &plume("barn"), &answer)).unwrap();
    world.0.harnesses.next_agent(builder());
    let status = world.doing_after(MINUTE);
    world.has_finished("a", &status.doing);
    assert_eq!(world.count("release"), 0);
}

fn no_debug_info(toolchain: &Toolchain) -> bool {
    ["CARGO_PROFILE_DEV_DEBUG", "CARGO_PROFILE_TEST_DEBUG"]
        .iter()
        .all(|name| {
            toolchain
                .variables()
                .iter()
                .any(|set| set.name == *name && set.value == "0")
        })
}

#[test]
fn sessions_and_checks_leave_out_debug_info_unless_the_toolchain_says_otherwise() {
    let world = World::with_check();
    world.0.harnesses.every_agent(writes("done"));
    let said = Toolchain::default().with_variables([ToolchainVariable {
        name: "CARGO_PROFILE_TEST_DEBUG".to_owned(),
        value: "2".to_owned(),
    }]);
    {
        let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
        roost.set_toolchain(&said).unwrap();
    }
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    let launches = world.0.harnesses.launches();
    assert_ne!(launches, []);
    for toolchain in launches
        .iter()
        .map(|launch| &launch.toolchain)
        .chain(world.0.checks.ran().iter().map(|run| &run.toolchain))
    {
        let test = toolchain
            .variables()
            .iter()
            .filter(|set| set.name == "CARGO_PROFILE_TEST_DEBUG");
        assert_eq!(
            test.map(|set| set.value.as_str()).collect::<Vec<_>>(),
            ["2"]
        );
        assert!(
            toolchain
                .variables()
                .iter()
                .any(|set| set.name == "CARGO_PROFILE_DEV_DEBUG" && set.value == "0")
        );
    }
    assert_eq!(world.0.checks.ran().len(), 1);
}

#[test]
fn the_roosts_toolchain_reaches_every_session_and_check_and_outlives_a_restart() {
    let world = World::with_check();
    world.0.harnesses.every_agent(writes("done"));
    let shims = Toolchain::new([std::path::PathBuf::from(
        "/home/kit/.local/share/mise/shims",
    )])
    .unwrap();
    {
        let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
        assert_eq!(roost.status().toolchain, Toolchain::default());
        roost.set_toolchain(&shims).unwrap();
        assert_eq!(roost.status().toolchain, shims);
        assert_eq!(world.0.workspaces.toolchain(), shims);
        assert_eq!(world.0.forge.toolchain(), shims);
        Workspaces::use_toolchain(&world.0.workspaces, &Toolchain::default());
        plumage_client_app::Forge::use_toolchain(&world.0.forge, &Toolchain::default());
    }
    let status = world.doing_after(HOUR);
    world.has_finished("a", &status.doing);
    let launches = world.0.harnesses.launches();
    assert_ne!(launches, []);
    assert!(
        launches
            .iter()
            .all(|launch| launch.toolchain.folders() == shims.folders()
                && no_debug_info(&launch.toolchain))
    );
    let ran = world.0.checks.ran();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].toolchain.folders(), shims.folders());
    assert!(no_debug_info(&ran[0].toolchain));
    assert_eq!(world.0.workspaces.toolchain(), shims);
    assert_eq!(world.0.forge.toolchain(), shims);

    world.0.records.fail_next_writes(1);
    let (roost, _) = block_on(Roost::open(world.0.clone())).unwrap();
    let refused = roost.set_toolchain(&Toolchain::default());
    assert!(
        matches!(refused, Err(RoostControlError::NotRecorded(_))),
        "{refused:?}"
    );
    assert_eq!(
        roost.status().toolchain,
        shims,
        "nothing changes unless written down"
    );
    roost.set_toolchain(&Toolchain::default()).unwrap();
    assert_eq!(roost.status().toolchain, Toolchain::default());
}
