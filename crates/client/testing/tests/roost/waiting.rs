use plumage_client_app::{
    Awaited, CiState, ItemChanges, PlumeRecords as _, Stage, Waiting, WaitingWork,
};

use plumage_kernel::{BranchName, CommitId, MergeWait, Remark, UnixMillis, Verdict, VerifyWhen};

use super::merging::{brought_up_to_date, judges};
use super::*;

const CHECK: &str = "just test";

fn branch(raw: &str) -> BranchName {
    BranchName::for_item(&name(raw))
}

fn busy_for(minutes: usize) -> FakeAgent {
    let begun = [WHOAMI, FakeStep::Write("other", "done")];
    let working = std::iter::repeat_n([FakeStep::Wait(MINUTE), say("Still at it.")], minutes);
    agent(begun.into_iter().chain(working.flatten()).chain([submit()]))
}

fn words(roost: &Roost<FakeRoostPorts>) -> Vec<String> {
    let waiting = roost.status().plumes.remove(0).waiting;
    waiting.into_iter().map(|one| one.words).collect()
}

impl World {
    fn has(&self, raw: &str) -> bool {
        block_on(self.0.board.detail(&name(raw))).is_ok()
    }

    fn works_on(&self) -> Option<String> {
        match self.record().duty {
            Duty::Free => None,
            Duty::Working { item, .. }
            | Duty::Submitted { item, .. }
            | Duty::Merging { item, .. } => Some(item.to_string()),
        }
    }

    fn merged(&self) -> Vec<CommitId> {
        let merges = self.0.forge.merges();
        merges.into_iter().map(|merge| merge.head).collect()
    }

    fn handed_in(&self, raw: &str) -> bool {
        let waiting = self.record().waiting;
        waiting
            .iter()
            .any(|one| one.item == name(raw) && matches!(one.what, Awaited::Checks { .. }))
    }

    fn asked_about(&self, what: &str, about: &str) -> usize {
        let asked = self.0.forge.asked();
        asked
            .iter()
            .filter(|(kind, of)| *kind == what && of == about)
            .count()
    }

    fn two_verified(&self) -> (CommitId, CommitId) {
        let a = self.built_elsewhere("a", "one");
        let b = self.built_elsewhere("b", "two");
        self.0.harnesses.next_agent(judges(Verdict::Pass));
        self.0.harnesses.next_agent(judges(Verdict::Pass));
        (a, b)
    }

    fn with_two() -> Self {
        let world = Self::with_item("a");
        world.add("b");
        world
    }

    fn whose_checks_run() -> Self {
        let world = Self::new();
        world.add_checked("a", &[CHECK]);
        world
            .0
            .checks
            .on(CHECK, FakeCheck::Expects("feature", "done"));
        world.0.forge.start_ci_as(CiState::Pending);
        world.0.harnesses.next_agent(builder());
        world
    }
}

#[test]
fn an_open_item_is_started_while_verified_work_waits_and_only_the_first_in_line_is_updated() {
    let world = World::with_two();
    let (a, b) = world.two_verified();
    let updated = brought_up_to_date(&world, &a, "a updated");
    world.0.forge.fall_behind_on_next_merge(&updated);
    world.0.harnesses.next_agent(busy_for(60));

    world.while_running(async |roost| {
        world.wait(SECOND).await;
        world.add("c");
        world.wait(MINUTE * 10).await;
        assert!(world.is_held("c", "tawny"), "{:?}", doing(roost));
        assert_eq!(world.merged(), []);
        assert_eq!(
            words(roost),
            [
                "merging a: waiting for its checks",
                "merging b: waiting for a to be merged first",
            ]
        );
        assert_eq!(world.asked_about("merge", a.as_str()), 1);
        assert_eq!(world.asked_about("merge", b.as_str()), 0);
        assert_eq!(world.asked_about("find", branch("b").as_str()), 0);

        world.0.forge.report_ci(&updated, CiState::Passed);
        world.wait(MINUTE * 2).await;
        assert!(world.is_held("c", "tawny"), "{:?}", doing(roost));
        assert_eq!(world.merged(), [updated.clone(), b.clone()]);
        assert_eq!(words(roost), Vec::<String>::new());
    });
    assert_eq!(world.record().waiting, []);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn priority_work_goes_before_what_waited_longer() {
    let world = World::with_two();
    let changes = ItemChanges {
        priority: Some(true),
        ..ItemChanges::default()
    };
    block_on(world.0.board.edit(&name("b"), &plume("barn"), &changes)).unwrap();
    let (a, b) = world.two_verified();
    world.0.forge.report_ci(&a, CiState::Pending);
    world.0.forge.report_ci(&b, CiState::Pending);

    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        assert_eq!(world.record().waiting[0].item, name("verify-a"));
        assert_eq!(
            words(roost),
            [
                "merging a: waiting for b to be merged first",
                "merging b: waiting for its checks",
            ]
        );
        world.0.forge.report_ci(&a, CiState::Passed);
        world.wait(MINUTE * 5).await;
        assert_eq!(world.merged(), []);
        world.0.forge.report_ci(&b, CiState::Passed);
        world.wait(MINUTE * 5).await;
        assert_eq!(world.merged(), [b.clone(), a.clone()]);
    });
}

#[test]
fn verified_work_of_two_plumes_in_one_repo_is_merged_one_at_a_time() {
    let world = World::with_two();
    world.knows("snowy");
    let (a, b) = world.two_verified();
    world.0.forge.report_ci(&a, CiState::Pending);

    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        let behind = world.0.forge.merges().len();
        world.0.forge.report_ci(&a, CiState::Passed);
        world.wait(MINUTE * 5).await;
        assert!(behind <= 1, "{behind}");
    });
    let mut merged = world.merged();
    merged.sort_by_key(ToString::to_string);
    let mut both = vec![a, b];
    both.sort_by_key(ToString::to_string);
    assert_eq!(merged, both);
}

#[test]
fn a_plume_goes_back_to_handed_in_work_whose_checks_fail_before_anything_new() {
    let world = World::whose_checks_run();
    world.0.harnesses.next_agent(busy_for(10));
    world.0.harnesses.next_agent(endless([]));

    world.while_running(async |roost| {
        world.wait(SECOND).await;
        world.add("b");
        world.wait(MINUTE * 5).await;
        assert!(world.handed_in("a"));
        assert!(world.is_held("a", "tawny"), "the claim is kept");
        assert!(world.is_held("b", "tawny"), "{:?}", doing(roost));
        assert_eq!(words(roost), ["waiting for a to be checked"]);

        let commit = world.item("a").result.unwrap().final_commit.unwrap();
        world.0.forge.report_ci(&commit, CiState::Failed);
        world.wait(MINUTE * 3).await;
        world.add("c");
        assert_eq!(world.sessions(), 2, "nothing is interrupted");
        assert_eq!(words(roost), ["putting a right next"]);

        world.0.forge.start_ci_as(CiState::Passed);
        world.wait(MINUTE * 10).await;
        assert_eq!(world.works_on().as_deref(), Some("a"), "{:?}", doing(roost));
        assert_eq!(world.item("c").card.state, CardState::Open);
    });
    let prompts = world.0.harnesses.prompts();
    assert!(
        prompts[2].contains("The checks of pull request #1 failed at commit"),
        "{prompts:?}"
    );
}

#[test]
fn work_put_right_goes_on_from_what_was_handed_in_although_the_files_were_used_meanwhile() {
    let world = World::whose_checks_run();
    world.0.harnesses.next_agent(builder_of("other"));
    world
        .0
        .harnesses
        .next_agent(agent([WHOAMI, FakeStep::Write("fix", "done"), submit()]));

    world.while_running(async |roost| {
        world.wait(SECOND).await;
        world.add("b");
        world.wait(MINUTE).await;
        let commit = world.item("a").result.unwrap().final_commit.unwrap();
        world.0.forge.start_ci_as(CiState::Passed);
        world.0.forge.report_ci(&commit, CiState::Failed);
        world.wait(MINUTE * 10).await;
        world.has_finished("a", &doing(roost));
    });
    let files = &world.0.workspaces;
    for (file, expected) in [
        ("feature", Some("done")),
        ("fix", Some("done")),
        ("other", None),
    ] {
        let published = files.published_file(&repo(), &branch("a"), file);
        assert_eq!(published.as_deref(), expected, "{file}");
    }
}

fn builder_of(file: &'static str) -> FakeAgent {
    agent([WHOAMI, FakeStep::Write(file, "done"), submit()])
}

#[test]
fn a_plume_has_at_most_two_handed_in_items_waiting() {
    let world = World::whose_checks_run();
    world.0.harnesses.every_agent(builder());
    world.add("b");
    world.add("c");

    world.while_running(async |roost| {
        world.wait(MINUTE * 20).await;
        assert_eq!(world.record().waiting.len(), 2);
        assert_eq!(world.item("c").card.state, CardState::Open);
        assert!(matches!(doing(roost), Doing::AwaitingCheck { .. }));
        for raw in ["a", "b"] {
            let result = world.item(raw).result.unwrap();
            let commit = result.final_commit.unwrap();
            world.0.forge.report_ci(&commit, CiState::Passed);
        }
        world.0.forge.start_ci_as(CiState::Passed);
        world.wait(MINUTE * 20).await;
        for raw in ["a", "b", "c"] {
            assert!(world.is_done(raw), "{raw}: {:?}", world.record());
        }
    });
}

#[test]
fn a_merge_that_waits_over_a_restart_is_finished_once() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));

    let status = world.doing_after(MINUTE * 5);
    assert_eq!(status.doing, Doing::Idle);
    assert_eq!(world.record().waiting.len(), 1);
    assert_eq!(world.merged(), []);
    world.doing_after(MINUTE * 5);
    assert_eq!(world.merged(), []);

    world.0.forge.report_ci(&commit, CiState::Passed);
    world.doing_after(MINUTE * 5);
    assert_eq!(world.merged(), [commit]);
    assert_eq!(world.record().waiting, []);
    world.doing_after(MINUTE * 5);
    assert_eq!(world.merged().len(), 1);
}

#[test]
fn a_roost_killed_at_any_write_while_work_waits_finishes_everything_once() {
    let mut reached = 0;
    for number in 0..60 {
        for kill in [Kill::BeforeWriting(number), Kill::AfterWriting(number)] {
            let world = World::with_item("a");
            let commit = world.built_by_someone_else();
            world.0.forge.start_ci_as(CiState::Pending);
            world.0.forge.report_ci(&commit, CiState::Pending);
            world.0.harnesses.next_agent(judges(Verdict::Pass));
            world.doing_after(MINUTE * 5);
            assert_eq!(world.record().waiting.len(), 1);
            world.0.harnesses.every_agent(builder());
            let begun = world.0.records.writes();
            let kill = match kill {
                Kill::BeforeWriting(n) => Kill::BeforeWriting(begun + n),
                Kill::AfterWriting(n) => Kill::AfterWriting(begun + n),
            };
            let checks_pass = || {
                world.0.forge.start_ci_as(CiState::Passed);
                world.0.forge.report_ci(&commit, CiState::Passed);
                let built = world.has("b").then(|| world.item("b"));
                let result = built.and_then(|item| item.result);
                if let Some(built) = result.and_then(|result| result.final_commit) {
                    world.0.forge.report_ci(&built, CiState::Passed);
                }
            };
            world.0.records.kill_the_roost(Some(kill));
            let killed = catch_unwind(AssertUnwindSafe(|| {
                world.while_running(async |_| {
                    world.wait(SECOND).await;
                    world.add("b");
                    world.wait(MINUTE * 5).await;
                    checks_pass();
                    world.wait(MINUTE * 5).await;
                });
            }));
            world.0.records.kill_the_roost(None);
            let Err(payload) = killed else { continue };
            assert!(payload.is::<Killed>(), "{kill:?}");
            reached += 1;
            if !world.has("b") {
                world.add("b");
            }
            checks_pass();
            world.doing_after(MINUTE * 30);
            checks_pass();
            world.doing_after(MINUTE * 30);

            assert_eq!(world.merged(), std::slice::from_ref(&commit), "{kill:?}");
            assert!(world.is_done("b"), "{kill:?}: {:?}", world.record());
            assert_eq!(world.0.board.submissions(), 2, "{kill:?}");
            assert_eq!(world.record().waiting, [], "{kill:?}");
        }
    }
    assert!(reached >= 18, "{reached}");
}

#[test]
fn records_of_the_version_before_carry_on_with_what_waited() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    let judged = Submission {
        summary: prose("Seen it."),
        final_commit: Some(commit.clone()),
    };
    let verification = name("verify-a");
    let tawny = plume("tawny");
    block_on(world.0.board.claim(&verification, &tawny)).unwrap();
    block_on(world.0.board.submit(&verification, &tawny, &judged)).unwrap();
    world.0.board.finish(&verification);
    let mut record = world.record();
    record.duty = Duty::Merging {
        item: verification,
        repo: repo(),
    };
    world.0.records.store(&record).unwrap();
    world.add("b");
    world.0.harnesses.next_agent(busy_for(60));

    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        assert!(world.is_held("b", "tawny"), "{:?}", doing(roost));
        assert_eq!(words(roost), ["merging a: waiting for its checks"]);
        world.0.forge.report_ci(&commit, CiState::Passed);
        world.wait(MINUTE * 5).await;
        assert_eq!(world.merged(), std::slice::from_ref(&commit));
    });
}

#[test]
fn a_paused_plume_keeps_what_it_handed_in_and_asks_the_forge_nothing() {
    let world = World::whose_checks_run();
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        assert!(world.handed_in("a"));
        roost.pause().await.unwrap();
        let asked = world.0.forge.asked().len();
        world.wait(HOUR * 30).await;
        assert_eq!(world.0.forge.asked().len(), asked);
        assert!(world.is_held("a", "tawny"));
        assert!(!world.0.board.is_lapsed(&name("a")));

        let commit = world.item("a").result.unwrap().final_commit.unwrap();
        world.0.forge.report_ci(&commit, CiState::Passed);
        roost.resume().unwrap();
        world.wait(MINUTE * 5).await;
        world.has_finished("a", &doing(roost));
    });
}

#[test]
fn waiting_work_does_not_hold_up_an_update_and_is_not_lost_by_it() {
    let world = World::whose_checks_run();
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        assert!(world.handed_in("a"));
        roost.set_intake_closed(true);
        world.wait(MINUTE).await;
        assert!(!doing(roost).is_at_work(), "{:?}", doing(roost));
    });
    let commit = world.item("a").result.unwrap().final_commit.unwrap();
    world.0.forge.report_ci(&commit, CiState::Passed);
    let status = world.doing_after(MINUTE * 5);
    world.has_finished("a", &status.doing);
}

#[test]
fn work_withdrawn_while_its_merge_waits_is_not_merged() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        assert_eq!(world.record().waiting.len(), 1);
        let wait = MergeWait {
            why: "A person looks at it.".parse().unwrap(),
            pull_request: "https://forge.test/pull/1".parse().unwrap(),
            gate: None,
        };
        let reported = world
            .0
            .board
            .report_merge(&name("a"), Some(&wait), &[])
            .await;
        reported.unwrap();
        let reason = Remark::pull_request_closed();
        world
            .0
            .board
            .withdraw(&name("a"), &plume("barn"), &reason)
            .await
            .unwrap();
        world.0.forge.report_ci(&commit, CiState::Passed);
        world.wait(MINUTE * 5).await;
    });
    assert_eq!(world.merged(), []);
    assert_eq!(world.record().waiting, []);
}

#[test]
fn a_pull_request_merged_by_hand_while_it_waits_is_left_as_it_is() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        world.0.forge.merge_by_hand(&branch("a"), &commit);
        world.wait(MINUTE * 5).await;
    });
    assert_eq!(world.merged(), []);
    assert_eq!(world.record().waiting, []);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_pull_request_closed_by_hand_while_it_waits_is_not_opened_again() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        world.0.forge.close_pull(&branch("a"));
        world.0.forge.report_ci(&commit, CiState::Passed);
        world.wait(MINUTE * 10).await;
    });
    assert_eq!(world.merged(), []);
    assert!(!world.0.forge.is_open(&branch("a")));
    assert_eq!(world.record().waiting, []);
    assert!(world.item("a").card.withdrawn.is_some());
}

#[test]
fn a_removed_plume_leaves_its_merges_to_another_and_gives_back_what_it_handed_in() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.forge.start_ci_as(CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.0.harnesses.next_agent(builder_of("other"));
    world.while_running(async |roost| {
        world.wait(SECOND).await;
        world.add("b");
        world.wait(MINUTE * 5).await;
        assert_eq!(world.record().waiting.len(), 2);
        roost.add(&setup("snowy"), Some(&source())).unwrap();
        roost
            .remove(&plume("tawny"), UnsavedWork::Keep)
            .await
            .unwrap();
        let heir = world.0.records.get(&plume("snowy")).unwrap();
        assert!(
            heir.waiting
                .iter()
                .any(|one| one.what == Awaited::Merge { work: name("a") }),
            "{heir:?}"
        );
        assert!(!world.is_held("b", "tawny"));
    });
}

#[test]
fn the_merges_of_the_last_plume_are_left_for_a_person() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        roost
            .remove(&plume("tawny"), UnsavedWork::Keep)
            .await
            .unwrap();
    });
    let wait = world.item("a").card.merge_wait.unwrap();
    assert_eq!(
        wait.why.as_str(),
        "tawny was removed before it could merge it"
    );
}

#[test]
fn a_repo_with_waiting_work_is_not_removed() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        assert_eq!(world.record().waiting.len(), 1);
        assert!(matches!(
            roost.remove_repo(&repo()),
            Err(RoostControlError::RepoInUse { .. })
        ));
    });
}

#[test]
fn the_plume_that_could_not_merge_takes_the_rework_before_older_work() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.0.harnesses.next_agent(busy_for(10));
    world.0.harnesses.next_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(SECOND).await;
        world.add("b");
        world.wait(MINUTE).await;
        world.add("c");
        world.0.forge.report_ci(&commit, CiState::Failed);
        world.wait(MINUTE * 5).await;
        let next = words(roost);
        assert!(
            next[0].starts_with("taking ") && next[0].contains("could not be merged"),
            "{next:?}"
        );
        world.wait(MINUTE * 10).await;
        let taken = world.works_on().unwrap();
        let taken = world.item(&taken);
        assert_eq!(taken.card.reworks, Some(name("a")), "{:?}", doing(roost));
        assert_eq!(world.item("c").card.state, CardState::Open);
    });
}

#[test]
fn waiting_asks_the_forge_no_more_than_a_look_every_half_minute() {
    let world = World::with_two();
    let (a, b) = world.two_verified();
    world.0.forge.report_ci(&a, CiState::Pending);
    world.0.forge.report_ci(&b, CiState::Pending);
    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        let before = world.0.forge.asked();
        world.wait(HOUR).await;
        let asked = world.0.forge.asked().split_off(before.len());
        let looks = asked.iter().filter(|(what, _)| *what == "find").count();
        assert!((90..=121).contains(&looks), "{looks}");
        let checks = asked.iter().filter(|(what, _)| *what == "ci").count();
        assert!(checks <= looks, "{checks}");
        assert_eq!(world.asked_about("ci", b.as_str()), 0);
    });
}

#[test]
fn a_merge_says_how_often_the_branch_was_brought_up_to_date() {
    let world = World::with_item("a");
    let built = world.built_by_someone_else();
    let first = brought_up_to_date(&world, &built, "updated");
    let second = brought_up_to_date(&world, &first, "updated again");
    world.0.forge.fall_behind_on_next_merge(&first);
    world.0.harnesses.next_agent(judges(Verdict::Pass));

    world.while_running(async |roost| {
        world.wait(SECOND * 10).await;
        assert_eq!(
            words(roost),
            ["merging a: bringing it up to date with main"]
        );
        world.wait(MINUTE).await;
        assert_eq!(words(roost), ["merging a: waiting for its checks"]);
        world.0.forge.fall_behind_on_next_merge(&second);
        world.0.forge.report_ci(&first, CiState::Passed);
        let mut seen = Vec::new();
        for _ in 0..60 {
            world.wait(SECOND).await;
            seen.extend(words(roost));
        }
        let again = "merging a: bringing it up to date with main, 2nd time";
        assert!(seen.iter().any(|one| one == again), "{seen:?}");
    });
    assert_eq!(world.record().waiting[0].updates, 2);
    assert_eq!(world.merged(), []);
}

#[test]
fn a_plume_ends_its_last_session_only_while_the_session_is_ending() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.doing_after(MINUTE);
    world.add("b");
    world.0.harnesses.outlive_the_roost();
    world.0.harnesses.next_agent(busy_for(30));
    let killed = Kill::AfterWriting(world.0.records.writes() + 3);
    world.0.records.kill_the_roost(Some(killed));
    let run = catch_unwind(AssertUnwindSafe(|| world.doing_after(MINUTE)));
    assert!(run.is_err());
    world.0.records.kill_the_roost(None);
    assert!(world.record().session.is_some());
    world.0.harnesses.stop_after(SECOND * 20);
    world
        .0
        .harnesses
        .fail_next_stop(StopSessionError::CannotLook(Fault::new(InjectedFault)));
    world.0.harnesses.every_agent(busy_for(30));

    world.while_running(async |roost| {
        let mut seen: Vec<(String, Vec<String>)> = Vec::new();
        for _ in 0..240 {
            world.wait(SECOND / 2).await;
            let status = roost.status().plumes.remove(0);
            let doing = status.doing.words(world.0.clock.now());
            let is_ending = doing == "ending its last session";
            let seconds = seen.iter().filter(|(one, _)| *one == doing).count() / 2;
            assert!(!is_ending || seconds <= 20, "{seen:?}");
            seen.push((doing, words(roost)));
        }
        let ended = seen
            .iter()
            .rposition(|(one, _)| one == "ending its last session");
        let worked = seen
            .iter()
            .position(|(one, _)| one.starts_with("working on"));
        assert!(ended < worked, "{ended:?} {worked:?}");
        let said = |words: &str| seen.iter().any(|(one, _)| one.starts_with(words));
        assert!(said("ending its last session"), "{seen:?}");
        assert!(said("working on b"), "{seen:?}");
        let (doing, waiting) = seen.last().unwrap();
        assert!(doing.starts_with("working on b"), "{doing}");
        assert_eq!(waiting, &["merging a: waiting for its checks"]);
    });
}

#[test]
fn a_plume_says_that_it_merges_as_soon_as_the_work_passed() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.board.answer_after(SECOND * 2);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.while_running(async |roost| {
        let mut seen: Vec<String> = Vec::new();
        for _ in 0..200 {
            world.wait(SECOND / 2).await;
            seen.push(doing(roost).words(world.0.clock.now()));
        }
        assert!(seen.iter().any(|one| one == "merging a"), "{seen:?}");
        assert!(seen.last().unwrap().starts_with("idle"), "{seen:?}");
        assert!(
            seen.iter().all(|one| one != "ending its last session"),
            "{seen:?}"
        );
    });
}

#[test]
fn trouble_with_one_merge_lets_the_next_in_line_by() {
    let world = World::with_two();
    let (a, b) = world.two_verified();
    world.0.forge.report_ci(&a, CiState::Pending);
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        world
            .0
            .forge
            .fail_next_ci(plumage_client_app::ReadCiError::ForgeUnreachable(
                "offline".to_owned(),
            ));
        world.wait(MINUTE * 5).await;
        assert_eq!(
            world.merged(),
            std::slice::from_ref(&b),
            "{:?}",
            words(roost)
        );
        world.0.forge.report_ci(&a, CiState::Passed);
        world.wait(MINUTE * 5).await;
    });
    assert_eq!(world.merged(), [b, a]);
}

#[test]
fn work_whose_merge_met_trouble_waits_with_the_reason_and_merges_on_a_later_round() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world
        .0
        .forge
        .fail_next_ci(plumage_client_app::ReadCiError::Unavailable(
            plumage_kernel::Fault::new(InjectedFault),
        ));
    world.while_running(async |roost| {
        let mut said = None;
        for _ in 0..120 {
            world.wait(Duration::from_secs(1)).await;
            said = roost.status().waiting_work(&name("a"));
            if said.is_some() {
                break;
            }
        }
        let said = said.expect("work whose merge met trouble is listed as waiting");
        assert!(said.starts_with("merging a: "), "{said}");
        assert!(said.contains("could not be checked"), "{said}");
        assert_eq!(world.merged(), []);
        assert_eq!(world.record().waiting.len(), 1);
        world.wait(MINUTE * 10).await;
    });
    assert_eq!(world.merged(), [commit]);
    assert_eq!(world.record().waiting, []);
}

#[test]
fn waiting_work_is_found_by_its_name() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        let status = roost.status();
        assert_eq!(
            status.waiting_work(&name("a")).as_deref(),
            Some("merging a: waiting for its checks")
        );
        assert_eq!(status.waiting_work(&name("verify-a")), None);
    });
    let waiting: Vec<Waiting> = world.record().waiting;
    assert_eq!(waiting.len(), 1);
}

fn words_for(what: Awaited, stage: Option<&Stage>) -> String {
    let waiting = Waiting {
        item: name("a"),
        repo: repo(),
        since: UnixMillis::new(0),
        priority: false,
        updates: 0,
        what,
    };
    WaitingWork::of(&waiting, stage).words
}

fn every_stage() -> [Option<Stage>; 9] {
    [
        None,
        Some(Stage::Looking),
        Some(Stage::Checks),
        Some(Stage::Updating { times: 1 }),
        Some(Stage::Updating { times: 2 }),
        Some(Stage::Updating { times: 11 }),
        Some(Stage::InLine { behind: name("b") }),
        Some(Stage::Person),
        Some(Stage::Trouble {
            why: "the forge is away".to_owned(),
        }),
    ]
}

#[test]
fn every_state_of_a_merge_that_waits_has_its_words() {
    let said = every_stage().map(|stage| {
        let merge = Awaited::Merge { work: name("w") };
        words_for(merge, stage.as_ref())
    });
    assert_eq!(
        said,
        [
            "merging w: paused",
            "merging w",
            "merging w: waiting for its checks",
            "merging w: bringing it up to date with main",
            "merging w: bringing it up to date with main, 2nd time",
            "merging w: bringing it up to date with main, 11th time",
            "merging w: waiting for b to be merged first",
            "merging w: waiting for a person to merge it",
            "merging w: the forge is away",
        ]
    );
}

#[test]
fn every_state_of_handed_in_work_that_waits_has_its_words() {
    let said = every_stage().map(|stage| {
        let checks = Awaited::Checks {
            commit: CommitId::parse(&"a".repeat(40)).unwrap(),
            runs: Vec::new(),
            failed_checks: 0,
            conversation: None,
        };
        words_for(checks, stage.as_ref())
    });
    assert_eq!(
        said,
        [
            "waiting for a to be checked",
            "waiting for a to be checked",
            "waiting for a to be checked",
            "merging a: bringing it up to date with main",
            "merging a: bringing it up to date with main, 2nd time",
            "merging a: bringing it up to date with main, 11th time",
            "merging a: waiting for b to be merged first",
            "merging a: waiting for a person to merge it",
            "waiting for a to be checked: the forge is away",
        ]
    );
    let put_right = Awaited::PutRight {
        facts: Vec::new(),
        failed_checks: 0,
        conversation: None,
    };
    assert_eq!(words_for(put_right, None), "putting a right next");
    assert_eq!(
        words_for(Awaited::Rework, None),
        "taking a next, because what it reworks could not be merged"
    );
}

#[test]
fn work_verified_after_its_merge_lets_its_plume_go_on_until_a_person_merged_it() {
    let world = World::new();
    let draft = Draft {
        name: name("a"),
        title: Title::parse("Package the release").unwrap(),
        verifies: None,
        tags: Vec::new(),
        brief: Brief {
            outcome: Some("It installs.".parse().unwrap()),
            repo: Some(repo()),
            verify: VerifyWhen::AfterMerge {
                reason: "the install trial runs on main".parse().unwrap(),
            },
            ..Brief::default()
        },
        links: Links::default(),
        level: plumage_kernel::ItemLevel::Standard,
    };
    block_on(world.0.board.add(&draft)).unwrap();
    let guarded = "[guarded]\npaths = [\n  \"tools/\",\n  \"Cargo.toml\",\n]\n";
    world
        .0
        .workspaces
        .change_in_every_commit(&["Cargo.toml"], Some(guarded));
    world.0.harnesses.next_agent(builder());
    world.0.harnesses.next_agent(busy_for(60));

    world.while_running(async |roost| {
        world.wait(SECOND).await;
        world.add("b");
        world.wait(MINUTE * 5).await;
        assert!(world.is_held("b", "tawny"), "{:?}", doing(roost));
        assert_eq!(
            words(roost),
            ["merging a: waiting for a person to merge it"]
        );
        let commit = world.item("a").result.unwrap().final_commit.unwrap();
        world.0.forge.merge_by_hand(&branch("a"), &commit);
        world.wait(MINUTE * 5).await;
        assert!(world.is_done("a"));
        assert!(world.is_held("b", "tawny"));
    });
}

async fn move_to_another_project(world: &World, raw: &str) {
    let changes = ItemChanges {
        project: Some("finch".parse().unwrap()),
        ..ItemChanges::default()
    };
    let (item, barn) = (name(raw), plume("barn"));
    world.0.board.edit(&item, &barn, &changes).await.unwrap();
    let moved = world.item("a");
    assert_eq!(moved.card.project, changes.project);
    assert_eq!(moved.edits.len(), 1);
}

fn is_reported_and_merged_once_though_moved(moved: &str) {
    let world = World::whose_checks_run();
    world.add_verification("relative", Some("a"));
    block_on(world.give_to_barn("relative"));
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        assert!(world.handed_in("a"));
        move_to_another_project(&world, moved).await;
        world.wait(MINUTE * 5).await;
        assert!(world.handed_in("a"), "{:?}", doing(roost));
        assert!(world.is_held("a", "tawny"));
        let commit = world.item("a").result.unwrap().final_commit.unwrap();
        world.0.forge.report_ci(&commit, CiState::Passed);
        world.wait(MINUTE).await;
        assert!(world.is_done("a"));
        world.0.harnesses.next_agent(judges(Verdict::Pass));
        world.add_verification("verify-a", Some("a"));
        world.wait(MINUTE * 10).await;
        assert_eq!(world.merged(), [commit]);
    });
    assert_eq!(world.0.board.reports(), 1);
    assert_eq!(world.0.board.submissions(), 1);
    assert_eq!(world.record().waiting, []);
}

#[test]
fn handed_in_work_moved_to_another_project_is_still_reported_and_merged_once() {
    is_reported_and_merged_once_though_moved("a");
}

#[test]
fn handed_in_work_moved_along_with_its_family_is_still_reported_and_merged_once() {
    is_reported_and_merged_once_though_moved("relative");
}

#[test]
fn failed_work_moved_to_another_project_before_its_plume_is_free_is_still_put_right() {
    let world = World::whose_checks_run();
    world.0.harnesses.next_agent(busy_for(10));
    world.0.harnesses.next_agent(endless([]));
    world.while_running(async |roost| {
        world.wait(SECOND).await;
        world.add("b");
        world.wait(MINUTE * 2).await;
        let commit = world.item("a").result.unwrap().final_commit.unwrap();
        world.0.forge.start_ci_as(CiState::Passed);
        world.0.forge.report_ci(&commit, CiState::Failed);
        world.wait(MINUTE * 3).await;
        assert_eq!(words(roost), ["putting a right next"]);
        move_to_another_project(&world, "a").await;
        world.wait(MINUTE * 10).await;
        assert_eq!(world.works_on().as_deref(), Some("a"));
    });
    let prompts = world.0.harnesses.prompts();
    assert!(prompts[2].contains("failed at commit"), "{prompts:?}");
}

#[test]
fn a_merge_and_a_rework_that_wait_go_on_when_their_family_is_moved() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.0.harnesses.next_agent(busy_for(15));
    world.0.harnesses.next_agent(endless([WHOAMI]));
    world.while_running(async |roost| {
        world.wait(SECOND).await;
        world.add("b");
        world.wait(MINUTE).await;
        move_to_another_project(&world, "a").await;
        world.wait(MINUTE * 2).await;
        assert_eq!(words(roost), ["merging a: waiting for its checks"]);
        world.0.forge.report_ci(&commit, CiState::Failed);
        world.wait(MINUTE * 3).await;
        let rework = world.record().waiting[0].item.clone();
        assert_eq!(world.record().waiting[0].what, Awaited::Rework);
        let back = ItemChanges {
            project: Some("wren".parse().unwrap()),
            ..ItemChanges::default()
        };
        let moved = world.0.board.edit(&rework, &plume("barn"), &back).await;
        moved.unwrap();
        world.wait(MINUTE * 15).await;
        assert_eq!(world.works_on().as_deref(), Some(rework.as_str()));
    });
}

#[test]
fn handed_in_work_that_is_changed_while_it_waits_starts_again() {
    let world = World::whose_checks_run();
    world.0.harnesses.every_agent(builder());
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        assert!(world.handed_in("a"));
        let changes = ItemChanges {
            outcome: Some("It works in the dark too.".parse().unwrap()),
            give_back: true,
            ..ItemChanges::default()
        };
        let barn = plume("barn");
        let given_back = world.0.board.edit(&name("a"), &barn, &changes).await;
        given_back.unwrap();
        world.0.forge.start_ci_as(CiState::Passed);
        world.wait(MINUTE * 30).await;
        world.has_finished("a", &doing(roost));
    });
    assert_eq!(world.sessions(), 2);
    assert_eq!(world.0.board.submissions(), 2);
}

#[test]
fn handed_in_work_somebody_else_took_is_let_go_of() {
    let world = World::whose_checks_run();
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        let changes = ItemChanges {
            outcome: Some("It works in the dark too.".parse().unwrap()),
            give_back: true,
            ..ItemChanges::default()
        };
        let barn = plume("barn");
        let given_back = world.0.board.edit(&name("a"), &barn, &changes).await;
        given_back.unwrap();
        world.give_to_barn("a").await;
        world.wait(MINUTE * 5).await;
        assert_eq!(world.record().waiting, [], "{:?}", doing(roost));
        assert!(world.is_held("a", "barn"));
    });
    assert_eq!(world.0.board.reports(), 0);
}

#[test]
fn verified_work_of_a_suspended_project_is_still_merged() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.while_running(async |_| {
        world.wait(MINUTE * 5).await;
        for raw in ["a", "verify-a"] {
            world.suspend(raw, true);
        }
        world.0.forge.report_ci(&commit, CiState::Passed);
        world.wait(MINUTE * 5).await;
    });
    assert_eq!(world.merged(), [commit]);
    assert_eq!(world.record().waiting, []);
}

#[test]
fn handed_in_work_of_a_suspended_project_goes_back_to_the_board_if_its_checks_fail() {
    let world = World::whose_checks_run();
    world.while_running(async |roost| {
        world.wait(MINUTE * 5).await;
        assert!(world.handed_in("a"));
        world.suspend("a", true);
        world.wait(MINUTE * 5).await;
        assert!(world.handed_in("a"), "its checks are still waited for");
        let commit = world.item("a").result.unwrap().final_commit.unwrap();
        world.0.forge.report_ci(&commit, CiState::Failed);
        world.wait(MINUTE * 10).await;
        assert_eq!(world.record().waiting, []);
        assert_eq!(world.item("a").card.state, CardState::Open);
        assert_eq!(doing(roost), Doing::Idle);
    });
    assert_eq!(world.sessions(), 1);
}
