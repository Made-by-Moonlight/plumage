use plumage_client_app::{DiscardError, PlumeRecords as _, Removal, Tally};
use plumage_kernel::BranchName;

use super::*;

const KEEP: UnsavedWork = UnsavedWork::Keep;

fn tawny() -> PlumeName {
    plume("tawny")
}

fn drafting() -> FakeAgent {
    endless([WHOAMI, FakeStep::Write("draft", "precious")])
}

fn away() -> Doing {
    Doing::Removing {
        waiting: Some("the Plumage server cannot be used: could not reach the server: fault injected by a test".to_owned()),
    }
}

fn notes(removed: Removed) -> Vec<String> {
    match removed {
        Removed::Gone { notes } => notes,
        Removed::GoesOn { .. } => panic!("not gone yet: {removed:?}"),
    }
}

async fn remove(roost: &Roost<FakeRoostPorts>) -> Vec<String> {
    notes(roost.remove(&tawny(), KEEP).await.unwrap())
}

impl World {
    fn is_gone(&self) -> bool {
        let files = &self.0.workspaces;
        self.0.records.get(&tawny()).is_none()
            && (files.desks(), files.checkouts()) == (0, 0)
            && self.0.harnesses.running() == 0
    }

    fn branch_in_log(&self, raw: &str) -> Option<BranchName> {
        let progress = self.item(raw).progress;
        progress.iter().rev().find_map(|note| note.branch.clone())
    }

    fn saved(&self, raw: &str, file: &str) -> Option<String> {
        let branch = self.branch_in_log(raw)?;
        self.0.workspaces.saved_file(&repo(), &branch, file)
    }

    fn went_back(&self, raw: &str) {
        let item = self.item(raw);
        assert_eq!(item.card.state, CardState::Open, "{raw}");
        assert_eq!(item.progress.len(), 1, "{:?}", item.progress);
        let why = "Gave this item back, because tawny was removed.";
        assert!(item.progress[0].done.as_str().starts_with(why));
    }
}

#[test]
fn an_idle_plume_goes_without_asking_the_server_and_takes_the_copy_along() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(builder());
    world.while_running(async |roost| {
        world.wait(HOUR + SECOND).await;
        assert_eq!(doing(roost), Doing::Idle);
        world.0.board.go_offline(true);
        let asked = world.0.clock.now();
        let notes = remove(roost).await;
        assert_eq!(world.0.clock.now(), asked);
        assert!(
            !notes.iter().any(|note| note.contains("work left on")),
            "{notes:?}"
        );
        assert_eq!(
            world.0.workspaces.saved_branches(&repo()),
            Vec::<BranchName>::new()
        );
        assert!(world.is_gone());
        assert_eq!(roost.status().plumes, []);
    });

    let world = World::with_item("a");
    world.knows("snowy");
    world.0.harnesses.next_agent(builder());
    world.while_running(async |roost| {
        world.wait(HOUR + SECOND).await;
        let finished_by = match world.item("a").card.state {
            CardState::Done { plume, .. } => plume,
            other @ (CardState::Open | CardState::Waiting(_) | CardState::Claimed { .. }) => {
                panic!("expected done, got {other:?}")
            }
        };
        let notes = notes(roost.remove(&finished_by, KEEP).await.unwrap());
        assert_eq!(notes, Vec::<String>::new());
        assert_eq!(
            world.0.workspaces.saved_branches(&repo()),
            Vec::<BranchName>::new()
        );
    });

    let world = World::new();
    world.while_running(async |roost| {
        world.wait(MINUTE + SECOND).await;
        assert_eq!(remove(roost).await, Vec::<String>::new());
    });
    assert!(world.is_gone() && !world.0.workspaces.has_copy(&repo()));
}

#[test]
fn a_working_plume_is_stopped_saved_and_its_item_is_open_at_once() {
    let world = World::with_item("a");
    world.0.harnesses.next_agent(drafting());
    world.0.harnesses.next_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        submit(),
    ]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        let asked = world.0.clock.now();
        let notes = remove(roost).await;
        assert_eq!(world.0.clock.now(), asked, "it waits for nothing");
        assert!(world.is_gone());
        world.went_back("a");
        assert_eq!(world.saved("a", "draft").as_deref(), Some("precious"));
        let branch = world.branch_in_log("a").unwrap();
        assert!(notes[0].contains(branch.as_str()), "{notes:?}");
        assert!(notes[1].contains("/mirrors/plumage"), "{notes:?}");

        let again = roost.add(&setup("tawny"), Some(&source())).unwrap();
        assert_eq!(world.record().tally, Tally::default());
        let person = async {
            world.wait(MINUTE).await;
            roost.stop();
        };
        both(keep(vec![again]), person).await;
    });
    assert!(world.is_done("a"), "giving it back was not giving up");
    let launches = world.0.harnesses.launches();
    assert_eq!(launches[1].resume, None, "the new plume starts fresh");
    let folder = &launches[1].workspace;
    let draft = world.0.workspaces.read(folder, "draft");
    assert_eq!(draft.as_deref(), Some("precious"));
}

#[test]
fn work_that_is_submitted_or_being_checked_goes_back_too() {
    for checking in [true, false] {
        let world = World::new();
        world.add_checked("a", &["just test"]);
        let takes = FakeCheck::Takes(MINUTE * 10);
        world.0.checks.on("just test", takes);
        world.0.harnesses.next_agent(builder());
        if !checking {
            for _ in 0..20 {
                let error = plumage_client_app::CheckoutError::Busy;
                world.0.workspaces.fail_next_checkout(error);
            }
        }
        world.while_running(async |roost| {
            world.wait(MINUTE).await;
            assert_eq!(world.0.harnesses.running(), usize::from(checking));
            assert_eq!(matches!(doing(roost), Doing::Checking { .. }), checking);
            remove(roost).await;
            assert!(world.is_gone());
            world.went_back("a");
        });
        assert_eq!(world.saved("a", "feature").as_deref(), Some("done"));
        assert_eq!(world.item("a").result.unwrap().checked, None);
        assert_eq!(world.0.board.reports(), 0);
    }

    let world = World::new();
    world.add_checked("a", &["just test"]);
    world
        .0
        .checks
        .on("just test", FakeCheck::Takes(MINUTE * 10));
    world.0.harnesses.next_agent(builder());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert!(matches!(doing(roost), Doing::Checking { .. }));
        world.0.board.finish(&name("a"));
        let notes = remove(roost).await;
        assert!(
            !notes.iter().any(|note| note.contains("work left on")),
            "{notes:?}"
        );
        assert_eq!(
            world.0.workspaces.saved_branches(&repo()),
            Vec::<BranchName>::new()
        );
    });
}

#[test]
fn a_verifier_leaves_nothing_behind_but_the_work_it_had_before() {
    let world = World::with_item("a");
    let commit = world
        .0
        .workspaces
        .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "feature", "done")
        .unwrap();
    let submission = Submission {
        summary: prose("Done."),
        final_commit: Some(commit),
    };
    let barn = plume("barn");
    block_on(world.0.board.claim(&name("a"), &barn)).unwrap();
    block_on(world.0.board.submit(&name("a"), &barn, &submission)).unwrap();
    world.0.board.finish(&name("a"));
    world.add_verification("verify-a", Some("a"));
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        assert_eq!(remove(roost).await, Vec::<String>::new());
    });
    assert!(world.is_gone() && !world.0.workspaces.has_copy(&repo()));
    world.went_back("verify-a");
    assert_eq!(world.branch_in_log("verify-a"), None);
}

#[test]
fn a_paused_plume_goes_and_the_roost_stays_paused() {
    let world = World::with_item("a");
    world.knows("barn");
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        roost.pause().await.unwrap();
        world.wait(MINUTE).await;
        let holder = if world.is_held("a", "tawny") {
            "tawny"
        } else {
            "barn"
        };
        let removed = roost.remove(&plume(holder), KEEP).await.unwrap();
        assert!(matches!(removed, Removed::Gone { .. }));
        assert_eq!(world.item("a").card.state, CardState::Open);
        assert_eq!(world.saved("a", "draft").as_deref(), Some("precious"));
        world.wait(HOUR).await;
        assert!(roost.status().paused.is_some());
        assert_eq!(world.sessions(), 1);
        assert!(matches!(doing(roost), Doing::Paused { .. }));
    });
}

#[test]
fn a_faulty_plume_goes_like_any_other() {
    let world = World::with_item("a");
    let draft = FakeStep::Write("draft", "precious");
    world.0.harnesses.next_agent(agent([WHOAMI, draft]));
    world.0.harnesses.every_agent(agent([]));
    world.while_running(async |roost| {
        world.wait(HOUR).await;
        assert!(matches!(doing(roost), Doing::Faulty { .. }));
        remove(roost).await;
    });
    assert!(world.is_gone());
    world.went_back("a");
    assert_eq!(world.saved("a", "draft").as_deref(), Some("precious"));
}

#[test]
fn without_the_server_the_plume_is_stopped_and_saved_and_the_rest_follows_by_itself() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.0.board.go_offline(true);
        let asked = world.0.clock.now();
        let removed = roost.remove(&tawny(), KEEP).await.unwrap();
        let waited = world.0.clock.now().since(asked);
        assert!(waited <= SECOND * 20, "{waited:?}");
        let Removed::GoesOn { waiting, notes } = removed else {
            panic!("{removed:?}");
        };
        assert!(waiting.unwrap().contains("server cannot be used"));
        assert!(notes[0].contains("saved on plumage-saved/a/"), "{notes:?}");
        assert_eq!(world.0.harnesses.running(), 0);
        assert_eq!(doing(roost), away());
        assert_eq!(world.0.workspaces.desks(), 1, "nothing is deleted yet");

        assert!(matches!(
            roost.add(&setup("tawny"), Some(&source())).map(|_| ()),
            Err(RoostControlError::BeingRemoved)
        ));
        roost.retry(&tawny()).unwrap();
        assert_eq!(roost.status().plumes[0].notices, notes);
        roost.pause().await.unwrap();
        roost.resume().unwrap();
        let again = roost.remove(&tawny(), KEEP).await.unwrap();
        assert!(matches!(again, Removed::GoesOn { notes: same, .. } if same == notes));
        assert_eq!(doing(roost), away());

        world.0.board.go_offline(false);
        world.wait(MINUTE * 10).await;
        assert!(world.is_gone());
        assert_eq!(roost.status().plumes, []);
        assert!(matches!(
            roost.remove(&tawny(), KEEP).await,
            Err(RoostControlError::UnknownPlume)
        ));
    });
    world.went_back("a");
    assert_eq!(world.saved("a", "draft").as_deref(), Some("precious"));
}

#[test]
fn an_item_that_went_to_another_plume_meanwhile_is_left_to_it() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.0.board.go_offline(true);
        roost.remove(&tawny(), KEEP).await.unwrap();
        world.wait(MINUTE * 2).await;
        world.0.board.go_offline(false);
        world.give_to_barn("a").await;
        let notes = remove(roost).await;
        let unlogged = "work left on a is not in its log: saved on plumage-saved/a/";
        assert!(
            notes.iter().any(|note| note.starts_with(unlogged)),
            "{notes:?}"
        );
    });
    assert!(world.is_gone() && world.is_held("a", "barn"));
    assert_eq!(world.item("a").progress, []);
}

#[test]
fn an_item_given_to_a_plume_that_was_already_leaving_goes_back() {
    let world = World::new();
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.add("a");
        world.0.board.answer_after(SECOND * 2);
        while world.count("assign_item") == 0 || !world.is_claimed("a").await {
            world.wait(SECOND / 2).await;
        }
        remove(roost).await;
    });
    world.0.board.answer_after(Duration::ZERO);
    assert!(world.is_gone());
    world.went_back("a");
}

#[test]
fn an_item_given_just_before_the_roost_was_killed_goes_back() {
    let world = World::with_item("a");
    block_on(world.0.board.claim(&name("a"), &tawny())).unwrap();
    let mut record = world.record();
    record.removal = Some(Removal { unsaved: KEEP });
    world.0.records.store(&record).unwrap();
    world.while_running(async |_| world.wait(MINUTE).await);
    assert!(world.is_gone());
    world.went_back("a");
    assert_eq!(world.sessions(), 0);
}

impl World {
    async fn is_claimed(&self, raw: &str) -> bool {
        let seen = self.0.board.snapshot().await.unwrap();
        let mut cards = seen.cards.iter();
        cards.any(|card| card.name == name(raw) && card.state != CardState::Open)
    }
}

#[test]
fn work_that_cannot_be_saved_is_kept_until_it_can_or_a_person_says_otherwise() {
    let broken: [fn() -> SaveError; 4] = [
        || SaveError::Damaged("its index".to_owned()),
        || SaveError::Unavailable(Fault::new(InjectedFault)),
        || SaveError::Busy,
        || SaveError::InUse(vec![7]),
    ];
    for error in broken {
        for insists in [false, true] {
            let is_passing = matches!(error(), SaveError::Busy | SaveError::InUse(_));
            let world = World::with_item("a");
            world.0.harnesses.every_agent(drafting());
            world.while_running(async |roost| {
                world.wait(MINUTE).await;
                world.0.workspaces.fail_next_pack_up(error());
                let refused = roost.remove(&tawny(), KEEP).await;
                let Err(RoostControlError::NotSaved(why)) = &refused else {
                    panic!("{refused:?}");
                };
                assert!(error().to_string().contains(why) || why.contains("injected"));
                assert_eq!(world.0.harnesses.running(), 0);
                assert_eq!(world.0.workspaces.desks(), 1);
                assert!(world.is_held("a", "tawny"));
                let shown = doing(roost).words(world.0.clock.now());
                assert!(shown.contains("nothing is deleted"), "{shown}");

                if insists {
                    world.0.workspaces.fail_next_pack_up(error());
                    let removed = roost.remove(&tawny(), UnsavedWork::Delete).await;
                    if is_passing {
                        assert!(matches!(removed, Err(RoostControlError::NotSaved(_))));
                    } else {
                        let notes = notes(removed.unwrap());
                        assert!(notes[0].contains("is deleted, as you asked"));
                    }
                }
                world.wait(MINUTE).await;
            });
            assert!(world.is_gone());
            world.went_back("a");
            let is_lost = insists && !is_passing;
            assert_eq!(world.saved("a", "draft").is_none(), is_lost);
            let done = &world.item("a").progress[0].done;
            assert_eq!(done.as_str().contains("were deleted"), is_lost, "{done}");
        }
    }
}

#[test]
fn files_that_cannot_be_deleted_are_tried_again_and_the_copy_holds_up_nothing() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        for _ in 0..4 {
            let error = DiscardError::Unavailable(Fault::new(InjectedFault));
            world.0.workspaces.fail_next_discard(error);
        }
        let removed = roost.remove(&tawny(), KEEP).await.unwrap();
        assert!(
            matches!(&removed, Removed::GoesOn { waiting: Some(why), .. } if why.contains("could not be deleted")),
            "{removed:?}"
        );
        world.went_back("a");
        let broken = DiscardError::Damaged("a link".to_owned());
        world.0.workspaces.fail_next_discard_of_a_copy(broken);
        world.wait(MINUTE * 5).await;
        assert!(world.is_gone());
    });

    let world = World::new();
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        let broken = DiscardError::Damaged("a link".to_owned());
        world.0.workspaces.fail_next_discard_of_a_copy(broken);
        let notes = remove(roost).await;
        assert!(notes[0].contains("copy of plumage stays"), "{notes:?}");
    });
}

#[test]
fn the_copy_stays_until_the_last_plume_of_the_repo_leaves() {
    let world = World::with_item("a");
    world.knows("snowy");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        remove(roost).await;
        assert!(world.0.workspaces.has_copy(&repo()));
        assert_eq!(world.count("discard_copy"), 0);
        let last = roost.remove(&plume("snowy"), KEEP).await.unwrap();
        assert!(matches!(last, Removed::Gone { .. }));
        assert!(!world.0.workspaces.has_copy(&repo()));
    });

    let world = World::with_item("a");
    world.add("b");
    world.knows("snowy");
    world.0.harnesses.every_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.0.board.answer_after(SECOND);
        let snowy = plume("snowy");
        let (first, second) = both(roost.remove(&tawny(), KEEP), roost.remove(&snowy, KEEP)).await;
        assert!(first.is_ok() && second.is_ok());
        world.wait(MINUTE).await;
    });
    assert!(world.is_gone() && !world.0.workspaces.has_copy(&repo()));
}

#[test]
fn a_session_that_cannot_be_ended_keeps_its_files_and_is_tried_again() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        for _ in 0..2 {
            let error = StopSessionError::StillRunning(vec![7]);
            world.0.harnesses.fail_next_stop(error);
        }
        assert!(matches!(
            roost.remove(&tawny(), KEEP).await,
            Err(RoostControlError::NotEnded(why)) if why.contains("[7]")
        ));
        assert!(world.record().session.is_some());
        assert_eq!(world.count("pack_up"), 0);
        remove(roost).await;
    });
    assert!(world.is_gone());
    world.went_back("a");
}

#[test]
fn nothing_begins_before_it_is_written_down() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.0.records.fail_next_writes(1);
        assert!(matches!(
            roost.remove(&tawny(), KEEP).await,
            Err(RoostControlError::NotRecorded(_))
        ));
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
        assert!(matches!(doing(roost), Doing::Working { .. }));
    });
}

#[test]
fn a_roost_that_stops_meanwhile_says_so_and_finishes_next_time() {
    let world = World::with_item("a");
    world.0.harnesses.every_agent(drafting());
    world.while_running(async |roost| {
        world.wait(MINUTE).await;
        world.0.board.go_offline(true);
        let tawny = tawny();
        let stop = async {
            world.wait(SECOND).await;
            roost.stop();
        };
        let (removed, ()) = both(roost.remove(&tawny, KEEP), stop).await;
        assert!(matches!(removed, Err(RoostControlError::Stopping)));
    });
    world.0.board.go_offline(false);
    world.while_running(async |_| world.wait(MINUTE).await);
    assert!(world.is_gone());
    world.went_back("a");
    assert_eq!(world.sessions(), 1);
}

#[test]
fn a_roost_killed_at_any_step_finishes_the_removal_when_it_starts_again() {
    for unsaved in [UnsavedWork::Keep, UnsavedWork::Delete] {
        let mut steps = 0;
        for number in 0.. {
            let mut reached = false;
            for after in [false, true] {
                let world = World::with_item("a");
                world.0.harnesses.outlive_the_roost();
                world.0.harnesses.every_agent(drafting());
                let is_lost = unsaved == UnsavedWork::Delete;
                let killed = catch_unwind(AssertUnwindSafe(|| {
                    world.while_running(async |roost| {
                        world.wait(MINUTE).await;
                        let at = world.0.records.writes() + number;
                        world.0.records.kill_the_roost(Some(if after {
                            Kill::AfterWriting(at)
                        } else {
                            Kill::BeforeWriting(at)
                        }));
                        if is_lost {
                            let broken = SaveError::Damaged("its index".to_owned());
                            world.0.workspaces.fail_next_pack_up(broken);
                        }
                        roost.remove(&tawny(), unsaved).await.unwrap();
                    });
                }));
                world.0.records.kill_the_roost(None);
                if let Err(payload) = killed {
                    assert!(payload.is::<Killed>());
                    reached = true;
                }
                let was_asked = world
                    .0
                    .records
                    .get(&tawny())
                    .is_none_or(|record| record.removal.is_some());
                assert_eq!(was_asked, number > 0 || after);
                let sessions = world.sessions();
                world.while_running(async |_| world.wait(MINUTE).await);
                if !was_asked {
                    assert!(world.record().removal.is_none());
                    continue;
                }
                assert!(world.is_gone(), "{number} {after}");
                assert_eq!(world.sessions(), sessions);
                world.went_back("a");
                if !is_lost {
                    assert_eq!(world.saved("a", "draft").as_deref(), Some("precious"));
                }
            }
            if !reached {
                steps = number;
                break;
            }
        }
        let writes = "asked, cleared, noted, given back, copy noted, forgotten";
        let expected = match unsaved {
            UnsavedWork::Keep => 6,
            UnsavedWork::Delete => 5,
        };
        assert_eq!(steps, expected, "{writes}");
    }
}

#[test]
fn being_removed_has_words_for_a_person() {
    let now = plumage_kernel::UnixMillis::new(0);
    let plain = Doing::Removing { waiting: None };
    assert_eq!(plain.words(now), "being removed");
    assert!(away().words(now).starts_with("being removed, but waiting:"));
}
