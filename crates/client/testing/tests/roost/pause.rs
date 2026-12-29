use plumage_client_app::{Conversation, PlumeRecords as _, Tally};
use plumage_client_testing::PAUSE_LIMIT;
use plumage_kernel::UnixMillis;

use super::*;

const AGAIN: &str = "You were interrupted.";

impl World {
    async fn pause(&self, roost: &Roost<FakeRoostPorts>) {
        let asked = self.0.clock.now();
        roost.pause().await.unwrap();
        assert_eq!(self.0.clock.now(), asked, "a pause waits for nothing");
        assert_eq!(self.0.harnesses.running(), 0);
    }

    fn file(&self, name: &str) -> Option<String> {
        let launches = self.0.harnesses.launches();
        let folder = &launches.first()?.workspace;
        self.0.workspaces.read(folder, name)
    }

    fn paused_until(&self, raw: &str) -> Option<UnixMillis> {
        match self.item(raw).card.state {
            CardState::Claimed { paused, .. } => paused.map(|pausing| pausing.until),
            CardState::Open | CardState::Waiting(_) | CardState::Done { .. } => None,
        }
    }

    fn conversation(&self) -> Option<Conversation> {
        self.record().conversation
    }
}

fn paused_on(raw: &str) -> Doing {
    Doing::Paused {
        item: Some(name(raw)),
        untold: None,
    }
}

fn drafting() -> FakeAgent {
    endless([WHOAMI, FakeStep::Write("draft", "precious")])
}

fn finishing() -> FakeAgent {
    agent([WHOAMI, FakeStep::Write("feature", "done"), submit()])
}

#[test]
fn a_pause_at_any_moment_ends_everything_at_once_and_loses_nothing() {
    for moment in 0..45 {
        let world = World::with_item("a");
        world.0.harnesses.start_after(SECOND * 5);
        world.0.board.answer_after(SECOND);
        world.0.harnesses.next_agent(agent([
            WHOAMI,
            FakeStep::Write("draft", "precious"),
            FakeStep::Wait(SECOND * 15),
            submit(),
        ]));
        world.0.harnesses.every_agent(finishing());

        world.while_running(async |roost| {
            world.wait(SECOND * moment).await;
            world.pause(roost).await;
            let (sessions, prompts) = (world.sessions(), world.0.harnesses.prompts().len());
            let draft = world.file("draft");
            world.wait(HOUR * 2).await;
            assert_eq!(world.sessions(), sessions, "after {moment} s");
            assert_eq!(world.0.harnesses.prompts().len(), prompts);
            assert_eq!(world.file("draft"), draft, "after {moment} s");
            assert_eq!(world.record().tally, Tally::default());
            assert!(matches!(doing(roost), Doing::Paused { untold: None, .. }));

            roost.resume().unwrap();
            world.wait(MINUTE * 3).await;
            world.has_finished("a", &doing(roost));
            assert!(draft.is_none() || world.file("draft") == draft);
        });
        assert_eq!(world.0.board.submissions(), 1, "after {moment} s");
        assert!(world.sessions() <= 2);
        assert_eq!(world.record().notices, Vec::<String>::new());
    }
}

#[test]
fn a_pause_while_an_item_is_given_back_does_not_count_against_anyone() {
    for moment in 0..40 {
        let world = World::with_item("a");
        world.0.board.answer_after(SECOND);
        let nothing_done = agent([WHOAMI, FakeStep::Write("draft", "half")]);
        world.0.harnesses.every_agent(nothing_done);
        world.while_running(async |roost| {
            world.wait(SECOND * moment).await;
            let before = world.record().tally;
            world.pause(roost).await;
            world.wait(MINUTE).await;
            let after = world.record();
            assert!(after.tally.unfinished <= before.unfinished + 1);
            assert_eq!(after.faulty, None);
            roost.resume().unwrap();
            world.wait(MINUTE * 10).await;
        });
        world.0.board.answer_after(Duration::ZERO);
        assert_eq!(world.item("a").card.state, CardState::Open, "{moment}");
        assert!((3..=5).contains(&world.sessions()), "{}", world.sessions());
    }
}

#[test]
fn all_plumes_are_paused_together_and_the_server_keeps_their_items() {
    let world = World::with_item("a");
    world.add("b");
    world.knows("snowy");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 2);
        world.pause(roost).await;
        let renewals = world.count("renew");
        world.wait(SECOND).await;
        let since = roost.status().paused.unwrap();
        for raw in ["a", "b"] {
            assert_eq!(world.paused_until(raw), Some(since.plus(PAUSE_LIMIT)));
        }
        world.wait(HOUR * 7).await;
        world.pause(roost).await;
        world.wait(MINUTE).await;
        assert_eq!(roost.status().paused, Some(since), "paused only once");
        assert_eq!(world.paused_until("a"), Some(since.plus(PAUSE_LIMIT)));
        assert_eq!(
            world.count("renew"),
            renewals,
            "nothing renews a paused claim"
        );

        roost.resume().unwrap();
        roost.resume().unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 2);
        assert_eq!(roost.status().paused, None);
        assert_eq!(world.paused_until("a"), None);
        assert!(world.is_held("a", "snowy") || world.is_held("a", "tawny"));
    });
}

#[test]
fn a_paused_roost_costs_next_to_nothing() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.pause(roost).await;
        world.wait(SECOND).await;
        let asked = world.0.board.calls().len();
        world.wait(HOUR).await;
        assert!(world.0.board.calls().len() - asked <= 12);
    });

    let idle = World::new();
    idle.while_running(async |roost| {
        idle.wait(MINUTE).await;
        idle.pause(roost).await;
        let asked = idle.0.board.calls().len();
        idle.wait(HOUR * 24).await;
        assert_eq!(idle.0.board.calls().len(), asked);
    });
}

#[test]
fn an_unreachable_server_holds_up_neither_pausing_nor_resuming() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.0.harnesses.every_agent(finishing());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.0.board.answer_after(SECOND * 10);
        world.0.board.go_offline(true);
        world.pause(roost).await;
        world.wait(SECOND * 15).await;
        let Doing::Paused { item, untold } = doing(roost) else {
            panic!("not paused");
        };
        assert_eq!(item, Some(name("a")));
        assert!(untold.unwrap().contains("server"));

        world.0.board.go_offline(false);
        world.wait(SECOND * 25).await;
        assert_eq!(doing(roost), paused_on("a"), "the server was told later");

        world.0.board.go_offline(true);
        roost.resume().unwrap();
        world.wait(SECOND * 15).await;
        assert!(matches!(doing(roost), Doing::Held { .. }));
        world.0.board.go_offline(false);
        world.wait(MINUTE * 5).await;
        world.has_finished("a", &doing(roost));
    });
    assert_eq!(world.file("draft").as_deref(), Some("precious"));
    assert_eq!(world.record().tally, Tally::default());
}

#[test]
fn a_claim_that_lapsed_before_the_server_heard_of_the_pause_is_taken_again_or_let_go() {
    for taken in [false, true] {
        let world = World::with_item("a");
        world.0.harnesses.next_agent(drafting());
        world.0.harnesses.every_agent(finishing());
        world.while_running(async |roost| {
            world.wait(MINUTE).await;
            world.0.board.go_offline(true);
            world.pause(roost).await;
            world.wait(MINUTE * 3).await;
            world.0.board.go_offline(false);
            if taken {
                world.give_to_barn("a").await;
            }
            world.wait(MINUTE / 2).await;
            world.wait(HOUR).await;
            assert_eq!(world.sessions(), 1);
            roost.resume().unwrap();
            world.wait(MINUTE / 2).await;
        });
        assert_eq!(world.0.board.submissions(), usize::from(!taken));
        assert_eq!(world.record().tally, Tally::default());
    }
}

#[test]
fn a_killed_roost_stays_paused_until_someone_resumes() {
    let mut steps = 0;
    for number in 0.. {
        let mut reached = false;
        for after in [false, true] {
            let world = World::with_item("a");
            let begun = world.0.records.writes() + number;
            let kill = if after {
                Kill::AfterWriting(begun)
            } else {
                Kill::BeforeWriting(begun)
            };
            world.0.harnesses.outlive_the_roost();
            world.0.harnesses.next_agent(drafting());
            world.0.harnesses.every_agent(finishing());
            world.0.records.kill_the_roost(Some(kill));
            let killed = catch_unwind(AssertUnwindSafe(|| {
                world.while_running(async |roost| {
                    world.wait(SECOND * 5).await;
                    world.pause(roost).await;
                    world.wait(MINUTE).await;
                    roost.resume().unwrap();
                    world.wait(MINUTE).await;
                });
            }));
            world.0.records.kill_the_roost(None);
            let Err(payload) = killed else { continue };
            assert!(payload.is::<Killed>(), "{kill:?}");
            reached = true;

            let (sessions, draft) = (world.sessions(), world.file("draft"));
            let paused = block_on(Roost::open(world.0.clone())).unwrap().0.status();
            if paused.paused.is_some() {
                world.while_running(async |roost| {
                    world.wait(SECOND).await;
                    assert_eq!(world.0.harnesses.running(), 0, "{kill:?}");
                    world.wait(HOUR * 7).await;
                    assert_eq!(world.sessions(), sessions, "{kill:?}");
                    assert_eq!(doing(roost), paused_on("a"), "{kill:?}");
                    assert!(world.is_held("a", "tawny"), "{kill:?}");
                    assert_eq!(world.file("draft"), draft);
                    roost.resume().unwrap();
                    world.wait(MINUTE).await;
                });
            } else {
                world.0.harnesses.every_agent(finishing());
                world.doing_after(HOUR);
            }
            assert_eq!(world.0.board.submissions(), 1, "{kill:?}");
            assert_eq!(world.0.harnesses.running(), 0);
            assert_eq!(world.record().tally, Tally::default(), "{kill:?}");
            if draft.is_some() {
                assert_eq!(world.file("draft"), draft);
            }
        }
        if !reached {
            steps = number;
            break;
        }
    }
    assert!(steps >= 10, "only {steps} writes were tried");
}

#[test]
fn at_the_limit_the_work_is_saved_and_the_item_given_back_without_a_harness() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.pause(roost).await;
        world.wait(HOUR * 7 + MINUTE * 57).await;
        assert!(world.is_held("a", "tawny"));
        world.wait(MINUTE * 2).await;

        let item = world.item("a");
        assert_eq!(item.card.state, CardState::Open);
        assert_eq!(item.progress.len(), 1);
        let note = &item.progress[0];
        assert!(note.done.as_str().contains("paused for too long"));
        assert!(note.done.as_str().contains("unfinished work was saved"));
        let branch = note.branch.clone().unwrap();
        assert!(branch.as_str().starts_with("plumage-saved/a/"), "{branch}");
        assert_eq!(world.file("draft").as_deref(), Some("precious"));
        assert_eq!(world.sessions(), 1);
        let record = world.record();
        assert_eq!((record.duty, record.tally), (Duty::Free, Tally::default()));
        assert_eq!((record.faulty, record.conversation), (None, None));
        let nothing = Doing::Paused {
            item: None,
            untold: None,
        };
        assert_eq!(doing(roost), nothing);

        world.wait(HOUR * 24).await;
        assert_eq!(world.item("a").progress.len(), 1);
        world.0.harnesses.every_agent(finishing());
        roost.resume().unwrap();
        world.wait(MINUTE).await;
    });
    assert_eq!(
        world.0.board.submissions(),
        1,
        "the plume may have it again"
    );
    assert_eq!(world.file("draft").as_deref(), Some("precious"));
    assert_eq!(world.item("a").progress.len(), 1);
    assert_eq!(world.0.harnesses.launches()[1].resume, None);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn work_that_cannot_be_saved_at_the_limit_is_named_and_stays_in_the_workspace() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.pause(roost).await;
        let broken = SaveError::Unavailable(Fault::new(InjectedFault));
        world.0.workspaces.fail_next_save(broken);
        world.wait(PAUSE_LIMIT).await;
        assert_eq!(world.item("a").card.state, CardState::Open);
        let note = &world.item("a").progress[0];
        assert!(note.done.as_str().contains("could not be saved"));
        assert!(note.branch.is_none());
        let notices = roost.status().plumes.remove(0).notices;
        assert!(notices[0].contains("only in the workspace"), "{notices:?}");
        assert_eq!(world.file("draft").as_deref(), Some("precious"));
    });
}

#[test]
fn a_limit_that_passes_while_the_work_is_given_back_still_names_the_saved_work() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.pause(roost).await;
        world.wait(HOUR * 7 + MINUTE * 50).await;
        world.0.board.answer_after(MINUTE);
        world.wait(MINUTE * 10 + SECOND * 30).await;
        world.0.board.answer_after(Duration::ZERO);
        world.wait(MINUTE).await;

        let item = world.item("a");
        assert_eq!(item.card.state, CardState::Open);
        assert_eq!(item.progress.len(), 1);
        let branch = item.progress[0].branch.clone().unwrap();
        assert!(branch.as_str().starts_with("plumage-saved/a/"), "{branch}");
        assert_eq!(world.record().duty, Duty::Free);
        assert_eq!(world.record().notices, Vec::<String>::new());
    });
}

#[test]
fn a_limit_that_passes_while_the_server_is_away_is_dealt_with_once_it_is_back() {
    for taken in [false, true] {
        let world = World::with_item("a");
        world.0.harnesses.next_agent(drafting());
        world.while_running(async |roost| {
            world.wait(MINUTE).await;
            world.pause(roost).await;
            world.wait(HOUR * 7).await;
            world.0.board.go_offline(true);
            world.wait(HOUR * 2).await;
            world.0.board.go_offline(false);
            if taken {
                world.give_to_barn("a").await;
            }
            world.wait(MINUTE * 11).await;
        });
        let item = world.item("a");
        assert_eq!(world.is_held("a", "barn"), taken);
        assert_eq!(item.progress.len(), usize::from(!taken));
        assert_eq!(world.sessions(), 1);
    }
}

#[test]
fn with_the_roost_off_the_claim_lapses_and_the_work_is_still_there() {
    for taken in [false, true] {
        let world = World::with_item("a");
        if taken {
            world.add("b");
        }
        world.0.harnesses.next_agent(drafting());
        world.0.harnesses.every_agent(finishing());
        world.while_running(async |roost| {
            world.wait(MINUTE).await;
            world.pause(roost).await;
            world.wait(SECOND).await;
        });
        let clock = &world.0.clock;
        clock.set(clock.now().plus(HOUR * 7 + MINUTE * 59));
        assert!(!world.0.board.is_lapsed(&name("a")), "kept though off");
        clock.set(clock.now().plus(MINUTE));
        assert!(world.0.board.is_lapsed(&name("a")));
        if taken {
            block_on(world.give_to_barn("a"));
        }
        world.while_running(async |roost| {
            world.wait(HOUR).await;
            assert_eq!(doing(roost), paused_on("a"));
            assert_eq!(world.item("a").progress, []);
            roost.resume().unwrap();
            world.wait(MINUTE / 2).await;
            world.has_finished(if taken { "b" } else { "a" }, &doing(roost));
        });
        if taken {
            let saved = world.item("a").progress;
            let notices = world.record().notices;
            assert!(
                saved.iter().any(|note| note.branch.is_some())
                    || notices
                        .iter()
                        .any(|notice| notice.contains("plumage-saved/a/")),
                "{notices:?}"
            );
        } else {
            assert_eq!(world.file("draft").as_deref(), Some("precious"));
        }
    }
}

#[test]
fn submitted_work_is_kept_past_the_limit_because_it_is_done() {
    let world = World::new();
    world.add_checked("a", &["just test"]);
    let check = FakeCheck::Takes(HOUR / 2);
    world.0.checks.on("just test", check);
    world.0.harnesses.every_agent(builder());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.pause(roost).await;
        for _ in 0..40 {
            world.wait(HOUR / 2).await;
            assert!(world.is_held("a", "tawny"));
            assert!(world.paused_until("a").is_some());
        }
        assert_eq!(doing(roost), paused_on("a"));
        roost.resume().unwrap();
        world.wait(HOUR).await;
        world.has_finished("a", &doing(roost));
    });
    assert_eq!((world.sessions(), world.0.board.submissions()), (1, 1));
    assert_eq!(world.count("release"), 0);
}

#[test]
fn a_plume_spawned_or_retried_while_paused_stays_paused() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(finishing());
    world
        .0
        .clock
        .run(async {
            let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
            world.pause_with_keepers_idle(&roost);
            let snowy = roost.add(&setup("snowy"), Some(&source())).unwrap();
            let person = async {
                world.wait(HOUR).await;
                for who in ["snowy", "tawny"] {
                    roost.retry(&plume(who)).unwrap();
                }
                world.wait(HOUR).await;
                assert_eq!(world.sessions(), 0);
                for status in roost.status().plumes {
                    assert!(matches!(status.doing, Doing::Paused { item: None, .. }));
                }
                roost.resume().unwrap();
                world.wait(MINUTE).await;
                assert_eq!(world.0.board.submissions(), 1);
                roost.stop();
            };
            both(both(keep(keepers), keep(vec![snowy])), person).await;
        })
        .unwrap();
}

impl World {
    fn pause_with_keepers_idle(&self, roost: &Roost<FakeRoostPorts>) {
        let mut pausing = pin!(roost.pause());
        let waker = std::task::Waker::noop();
        let mut context = std::task::Context::from_waker(waker);
        assert!(pausing.as_mut().poll(&mut context).is_ready());
        assert!(roost.status().paused.is_some());
        assert_eq!(self.sessions(), 0);
    }
}

#[test]
fn what_cannot_be_ended_is_said_and_tried_again() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        for _ in 0..2 {
            let error = StopSessionError::StillRunning(vec![7]);
            world.0.harnesses.fail_next_stop(error);
        }
        let Err(RoostControlError::StillRunning(why)) = roost.pause().await else {
            panic!("expected to hear what is left");
        };
        assert!(why.contains("tawny") && why.contains("[7]"), "{why}");
        assert!(roost.status().paused.is_some());
        assert!(matches!(doing(roost), Doing::Held { .. }));
        roost.pause().await.unwrap();
        assert_eq!(world.0.harnesses.running(), 0);
        world.wait(SECOND).await;
        assert_eq!(doing(roost), paused_on("a"));
    });
}

#[test]
fn a_pause_that_is_overtaken_by_a_resume_says_so() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        let resumed = async { roost.resume().unwrap() };
        let (paused, ()) = both(roost.pause(), resumed).await;
        assert!(matches!(paused, Err(RoostControlError::ResumedMeanwhile)));
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
    });
}

#[test]
fn a_pause_that_cannot_be_written_down_changes_nothing() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.0.records.fail_next_writes(1);
        assert!(matches!(
            roost.pause().await,
            Err(RoostControlError::NotRecorded(_))
        ));
        assert_eq!(roost.status().paused, None);
        assert_eq!(world.0.harnesses.running(), 1);
        world.pause(roost).await;
        world.0.records.fail_next_writes(1);
        assert!(matches!(
            roost.resume(),
            Err(RoostControlError::NotRecorded(_))
        ));
        assert!(roost.status().paused.is_some());
        world.wait(MINUTE).await;
        assert_eq!(world.sessions(), 1);
    });
}

#[test]
fn resuming_goes_on_with_the_same_session_and_has_it_ask_again() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.0.harnesses.next_agent(finishing());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        let cut_short = world.conversation().unwrap();
        assert_eq!(cut_short.item, name("a"));
        world.pause(roost).await;
        world.wait(HOUR).await;
        roost.resume().unwrap();
        world.wait(MINUTE / 2).await;
        let again = &world.0.harnesses.launches()[1];
        assert_eq!(again.resume, Some(cut_short.session));
        let prompts = world.0.harnesses.prompts();
        assert!(prompts[1].starts_with(AGAIN) && prompts[1].contains("`whoami`"));
        world.has_finished("a", &doing(roost));
        assert_eq!(world.conversation(), None);
    });
    assert_eq!(world.sessions(), 2);
}

#[test]
fn a_session_that_cannot_be_continued_is_replaced_at_once() {
    let failures = [
        StartSessionError::CannotResume,
        StartSessionError::Refused("no such session".to_owned()),
        StartSessionError::TimedOut,
    ];
    for failure in failures {
        let world = World::with_item("a");
        world.0.harnesses.next_agent(drafting());
        world.0.harnesses.every_agent(finishing());
        world.while_running(async |roost| {
            world.wait(MINUTE).await;
            world.pause(roost).await;
            world.0.harnesses.fail_next_start(failure);
            roost.resume().unwrap();
            world.wait(SECOND * 3).await;
            world.has_finished("a", &doing(roost));
        });
        let launches = world.0.harnesses.launches();
        assert_eq!(launches.len(), 3);
        assert!(launches[1].resume.is_some() && launches[2].resume.is_none());
        assert!(!world.0.harnesses.prompts()[1].starts_with(AGAIN));
        assert_eq!(world.record().tally, Tally::default());
    }
}

#[test]
fn a_continued_session_that_never_asks_is_not_counted_and_a_fresh_one_follows() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.0.harnesses.next_agent(agent([]));
    world.0.harnesses.every_agent(finishing());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.pause(roost).await;
        roost.resume().unwrap();
        world.wait(SECOND * 3).await;
        world.has_finished("a", &doing(roost));
    });
    assert_eq!(world.0.harnesses.launches()[2].resume, None);
    assert_eq!(world.record().tally, Tally::default());
}

#[test]
fn a_session_that_had_not_asked_or_lost_its_item_is_never_continued() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(endless([]));
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.pause(roost).await;
        assert_eq!(world.conversation(), None);
        roost.resume().unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.launches()[1].resume, None);

        world.pause(roost).await;
        world.wait(MINUTE).await;
        let (a, tawny, barn) = (name("a"), plume("tawny"), plume("barn"));
        let release = ClaimAction::Release(ReleaseReason::GaveUp);
        world.0.board.act(&a, &tawny, release).await.unwrap();
        world.0.board.claim(&a, &barn).await.unwrap();
        world.add("b");
        roost.resume().unwrap();
        world.wait(MINUTE / 2).await;
        assert_eq!(doing(roost), Doing::Working { item: name("b") });
        assert_eq!(world.0.harnesses.launches()[2].resume, None);
    });
}

fn designer_setup() -> PlumeSetup {
    PlumeSetup {
        role: Role::Designer,
        ..setup("owl")
    }
}

fn doing_of(roost: &Roost<FakeRoostPorts>, who: &str) -> Doing {
    let status = roost.status();
    let found = status
        .plumes
        .into_iter()
        .chain(status.designer)
        .find(|one| one.plume == plume(who));
    found.unwrap().doing
}

#[test]
fn a_pause_stops_builders_and_the_designer_answers_on_apart_from_them() {
    let world = World::new();
    let outcome = world.0.clock.run(async {
        let (roost, mut keepers) = Roost::open(world.0.clone()).await.unwrap();
        keepers.push(roost.add(&designer_setup(), None).unwrap());
        let person = async {
            world.wait(MINUTE).await;
            assert_eq!(doing_of(&roost, "owl"), Doing::Idle);

            roost.pause().await.unwrap();
            world.wait(HOUR).await;
            assert!(matches!(doing_of(&roost, "tawny"), Doing::Paused { .. }));
            assert_eq!(doing_of(&roost, "owl"), Doing::Idle);

            let status = roost.status();
            assert_eq!(status.designer.unwrap().plume, plume("owl"));
            assert!(status.plumes.iter().all(|one| one.plume != plume("owl")));
            assert!(matches!(
                roost.pause_plume(&plume("owl")).await,
                Err(RoostControlError::UnknownPlume)
            ));
            assert!(matches!(
                roost.resume_plume(&plume("owl")),
                Err(RoostControlError::UnknownPlume)
            ));
            assert!(matches!(
                roost.remove(&plume("owl"), UnsavedWork::Keep).await,
                Err(RoostControlError::UnknownPlume)
            ));

            roost.resume().unwrap();
            world.wait(HOUR).await;
            assert_eq!(doing_of(&roost, "owl"), Doing::Idle);
            assert_eq!(doing_of(&roost, "tawny"), Doing::Idle);
            roost.stop();
        };
        both(keep(keepers), person).await
    });
    outcome.unwrap();
}

#[test]
fn a_roost_without_a_designer_gets_one_once() {
    let world = World::new();
    let outcome = world.0.clock.run(async {
        let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
        let person = async {
            let added = roost.ensure_designer().unwrap();
            assert!(added.is_some());
            assert!(roost.ensure_designer().unwrap().is_none());
            let status = roost.status();
            let listed: Vec<PlumeName> =
                status.plumes.iter().map(|one| one.plume.clone()).collect();
            assert_eq!(listed, [plume("tawny")]);
            let designer = status.designer.unwrap();
            let record = world.0.records.get(&designer.plume).unwrap();
            assert_eq!(record.setup.role, Role::Designer);
            drop(added);
            roost.stop();
        };
        both(keep(keepers), person).await
    });
    outcome.unwrap();
}

#[test]
fn one_plume_is_paused_and_resumed_while_the_others_carry_on() {
    let world = World::with_item("a");
    world.add("b");
    world.knows("snowy");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 2);
        roost.pause_plume(&plume("tawny")).await.unwrap();
        roost.pause_plume(&plume("tawny")).await.unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
        assert!(matches!(doing_of(roost, "tawny"), Doing::Paused { .. }));
        assert!(matches!(doing_of(roost, "snowy"), Doing::Working { .. }));
        assert_eq!(roost.status().paused, None);
        assert!(world.record().paused);

        roost.resume_plume(&plume("tawny")).unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 2);
        assert!(!world.record().paused);
    });
}

#[test]
fn a_plume_paused_alone_stays_paused_after_a_restart() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        roost.pause_plume(&plume("tawny")).await.unwrap();
    });
    world.while_running(async |roost| {
        world.wait(HOUR).await;
        assert_eq!(world.0.harnesses.running(), 0);
        assert!(matches!(doing_of(roost, "tawny"), Doing::Paused { .. }));
        roost.resume_plume(&plume("tawny")).unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
    });
}

#[test]
fn resuming_one_plume_does_not_end_a_pause_of_the_whole_roost() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.pause(roost).await;
        let refused = roost.resume_plume(&plume("tawny"));
        assert!(matches!(refused, Err(RoostControlError::RoostPaused)));
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 0);
        roost.resume().unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
    });
}

#[test]
fn resuming_the_roost_resumes_a_plume_paused_alone() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        roost.pause_plume(&plume("tawny")).await.unwrap();
        roost.resume().unwrap();
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
        assert!(!world.record().paused);
    });
}

#[test]
fn a_refused_resume_of_one_plume_leaves_it_marked_as_paused() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        roost.pause_plume(&plume("tawny")).await.unwrap();
        world.pause(roost).await;
        let refused = roost.resume_plume(&plume("tawny"));
        assert!(matches!(refused, Err(RoostControlError::RoostPaused)));
        assert!(world.record().paused);
    });
}

#[test]
fn a_refusal_to_pause_one_plume_does_not_name_the_roost() {
    for error in [
        RoostControlError::NotRunning,
        RoostControlError::UnknownPlume,
        RoostControlError::RoostPaused,
        RoostControlError::Stopping,
    ] {
        assert!(!error.pause_refusal_words().to_lowercase().contains("roost"));
    }
}

#[test]
fn a_designer_stored_as_paused_by_an_earlier_version_answers_after_the_upgrade() {
    let world = World::new();
    let mut stored = PlumeRecord::new(designer_setup());
    stored.paused = true;
    world.0.records.store(&stored).unwrap();
    let mut extra = PlumeRecord::new(PlumeSetup {
        role: Role::Designer,
        ..setup("wise")
    });
    extra.paused = true;
    world.0.records.store(&extra).unwrap();
    let outcome = world.0.clock.run(async {
        let (roost, keepers) = Roost::open(world.0.clone()).await.unwrap();
        let person = async {
            world.wait(MINUTE).await;
            assert_eq!(doing_of(&roost, "owl"), Doing::Idle);
            assert!(
                roost
                    .status()
                    .plumes
                    .iter()
                    .all(|one| one.plume != plume("owl"))
            );
            assert!(matches!(
                roost.set_identity(Some(&plume("owl")), None),
                Err(RoostControlError::UnknownPlume)
            ));
            roost.stop();
        };
        both(keep(keepers), person).await
    });
    outcome.unwrap();
}
