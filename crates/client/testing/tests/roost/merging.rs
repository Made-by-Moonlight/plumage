use plumage_client_app::{
    Awaited, CheckEnd, CiState, FailedCheck, Judgement, MergeError, MergeMethod, MergeabilityError,
    ProjectApi as _, Tally,
};
use plumage_client_domain::{AfterMerge, BoardView, CardState};
use plumage_kernel::{
    Approval, BranchName, CheckCommand, CommitId, Gate, GateChange, GateKind, ItemCost, Line,
    MergeWait, Micros, Project, ProjectId, Prose, Remark, ReworkReason, Title, UnixMillis, Verdict,
    VerifyAgainReason, VerifyWhen,
};

use super::*;

const CHECK: &str = "just test";
pub(super) const GUARDED_RULES: &str =
    "[guarded]\npaths = [\n  \"tools/\",\n  \"Cargo.toml\",\n]\n";

fn branch() -> BranchName {
    BranchName::for_item(&name("a"))
}

pub(super) fn judges(verdict: Verdict) -> FakeAgent {
    let judge = FakeStep::Call(AgentCall::Submit {
        summary: prose("Seen it."),
        verdict: Some(verdict),
        commit: None,
        evidence: None,
        points: Vec::new(),
        results: None,
    });
    agent([WHOAMI, judge])
}

impl World {
    pub(super) fn built_by_someone_else(&self) -> CommitId {
        self.built_elsewhere("a", "feature")
    }

    pub(super) fn built_elsewhere(&self, raw: &str, file: &str) -> CommitId {
        let commit = self
            .0
            .workspaces
            .push_beside_default(&repo(), &format!("elsewhere-{raw}"), file, "done")
            .unwrap();
        let barn = plume("barn");
        let submission = Submission {
            summary: prose("Done."),
            final_commit: Some(commit.clone()),
        };
        block_on(self.0.board.claim(&name(raw), &barn)).unwrap();
        block_on(self.0.board.submit(&name(raw), &barn, &submission)).unwrap();
        self.0.board.finish(&name(raw));
        self.0
            .forge
            .push(&BranchName::for_item(&name(raw)), &commit);
        self.0.forge.report_ci(&commit, CiState::Passed);
        self.add_verification(&format!("verify-{raw}"), Some(raw));
        commit
    }

    fn delivered_by_default_branch(&self) -> CommitId {
        let commit = self
            .0
            .workspaces
            .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "feature", "done")
            .unwrap();
        let barn = plume("barn");
        let submission = Submission {
            summary: prose("The parts did it."),
            final_commit: Some(commit.clone()),
        };
        block_on(self.0.board.claim(&name("a"), &barn)).unwrap();
        block_on(self.0.board.submit(&name("a"), &barn, &submission)).unwrap();
        self.0.board.finish(&name("a"));
        self.add_verification("verify-a", Some("a"));
        commit
    }

    fn verify_with(&self, verdict: Verdict) -> PlumeStatus {
        self.0.harnesses.every_agent(judges(verdict));
        self.doing_after(HOUR)
    }
}

fn is_waiting_to_merge(world: &World, raw: &str) -> bool {
    let record = world.record();
    let to_merge = Awaited::Merge { work: name(raw) };
    record.duty == Duty::Free && record.waiting.iter().any(|one| one.what == to_merge)
}

#[test]
fn work_a_verifier_passed_is_merged_by_rebase_exactly_as_verified() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();

    let status = world.verify_with(Verdict::Pass);

    assert_eq!(status.doing, Doing::Idle);
    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, commit);
    assert_eq!(merges[0].method, MergeMethod::Rebase);
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn work_the_default_branch_already_delivered_is_finished_when_verified_without_a_merge() {
    let world = World::with_item("a");
    world.delivered_by_default_branch();

    let status = world.verify_with(Verdict::Pass);

    world.has_finished("a", &status.doing);
    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.0.forge.pulls().len(), 0);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn work_the_default_branch_already_delivered_is_reported_as_merged_when_verified() {
    let world = World::with_item("a");
    world.delivered_by_default_branch();

    world.verify_with(Verdict::Pass);

    let reports = world
        .0
        .board
        .calls()
        .into_iter()
        .filter(|call| *call == "report_merge")
        .count();
    assert_eq!(reports, 1);
}

#[test]
fn work_the_default_branch_already_delivered_is_not_finished_when_it_fails_verification() {
    let world = World::with_item("a");
    world.delivered_by_default_branch();

    world.verify_with(Verdict::Fail);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.record().duty, Duty::Free);
}

#[test]
fn work_a_verifier_failed_is_not_merged() {
    let world = World::with_item("a");
    world.built_by_someone_else();

    world.verify_with(Verdict::Fail);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.record().duty, Duty::Free);
}

#[test]
fn a_repo_that_refuses_rebase_gets_a_squash() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world.0.forge.forbid_rebasing(&branch());

    world.verify_with(Verdict::Pass);

    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].method, MergeMethod::Squash);
}

#[test]
fn a_repo_that_allows_neither_is_left_for_a_person() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world.0.forge.forbid_merging(&branch());

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.record().duty, Duty::Free);
    assert!(
        world.record().notices[0].contains("neither rebase nor squash"),
        "{:?}",
        world.record().notices
    );
}

#[test]
fn a_pull_request_that_is_already_merged_is_not_merged_again() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    let pull = block_on(plumage_client_app::Forge::find_or_open(
        &world.0.forge,
        &source(),
        &branch(),
        "a",
    ))
    .unwrap();
    block_on(plumage_client_app::Forge::merge(
        &world.0.forge,
        &source(),
        pull.number,
        &commit,
        MergeMethod::Rebase,
    ))
    .unwrap();

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1, "merged once, not twice");
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_merge_that_hit_the_forge_but_lost_its_answer_is_not_repeated() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world.0.forge.fail_next_merge(MergeError::AlreadyMerged);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.record().duty, Duty::Free);
}

#[test]
fn a_moved_branch_stops_the_merge() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .forge
        .push(&branch(), &CommitId::parse(&"c".repeat(40)).unwrap());

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.record().duty, Duty::Free);
    assert!(
        world.record().notices[0].contains("was not merged"),
        "{:?}",
        world.record().notices
    );
}

#[test]
fn verified_work_of_a_project_suspended_since_is_still_merged() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.verify_with(Verdict::Pass);
    assert_eq!(world.0.forge.merges(), []);

    for raw in ["a", "verify-a"] {
        world.suspend(raw, true);
    }
    world.0.forge.report_ci(&commit, CiState::Passed);
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.0.forge.merges()[0].head, commit);
    assert_eq!(world.record().duty, Duty::Free);
}

#[test]
fn checks_that_have_not_finished_hold_the_merge_until_they_have() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert!(is_waiting_to_merge(&world, "a"));
}

pub(super) fn brought_up_to_date(world: &World, head: &CommitId, text: &str) -> CommitId {
    let main = world
        .0
        .workspaces
        .push_from_elsewhere(&repo(), DEFAULT_BRANCH, "main-moved", text)
        .unwrap();
    world
        .0
        .workspaces
        .push_onto(&repo(), "elsewhere", &[head.clone(), main], "feature", text)
        .unwrap()
}

fn behind_until_updated(world: &World) -> CommitId {
    let built = world.built_by_someone_else();
    let updated = brought_up_to_date(world, &built, "updated");
    world.0.forge.fall_behind_on_next_merge(&updated);
    updated
}

#[test]
fn a_branch_that_was_behind_waits_for_its_checks_at_the_updated_head() {
    let world = World::with_item("a");
    behind_until_updated(&world);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert!(is_waiting_to_merge(&world, "a"));
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_branch_that_was_behind_is_merged_at_its_updated_head_once_its_checks_pass() {
    let world = World::with_item("a");
    let updated = behind_until_updated(&world);
    world.0.forge.report_ci(&updated, CiState::Passed);

    world.verify_with(Verdict::Pass);

    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, updated);
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_branch_that_falls_behind_twice_is_still_merged_at_its_last_head() {
    let world = World::with_item("a");
    let first = behind_until_updated(&world);
    let second = brought_up_to_date(&world, &first, "updated again");
    world.0.forge.fall_behind_on_next_merge(&second);
    world.0.forge.report_ci(&first, CiState::Passed);
    world.0.forge.report_ci(&second, CiState::Passed);

    world.verify_with(Verdict::Pass);

    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, second);
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_head_with_more_than_the_default_branch_since_the_update_is_merged_only_once_verified_again() {
    let world = World::with_item("a");
    let verified = world.built_by_someone_else();
    let sneaked = world
        .0
        .workspaces
        .push_onto(&repo(), "stray", &[verified], "backdoor", "x")
        .unwrap();
    world.0.forge.fall_behind_on_next_merge(&sneaked);
    world.0.forge.report_ci(&sneaked, CiState::Passed);

    world.verify_with(Verdict::Pass);

    assert_eq!(
        world.item("verify-a-2").brief.base_commit,
        Some(sneaked.clone())
    );
    assert!(world.is_done("verify-a-2"));
    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, sneaked);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_head_the_copy_of_the_repo_has_not_fetched_yet_is_fetched_to_be_read() {
    let world = World::with_item("a");
    let updated = behind_until_updated(&world);
    world.0.forge.report_ci(&updated, CiState::Passed);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
}

#[test]
fn files_the_repo_guards_are_left_for_a_person_to_merge() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.record().duty, Duty::Free);
    assert!(
        world.record().notices[0].contains("guarded files")
            && world.record().notices[0].contains("tools/rules.toml"),
        "{:?}",
        world.record().notices
    );
}

#[test]
fn work_left_for_a_person_to_merge_waits_on_the_board_with_why_and_its_link_until_it_is_merged() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));

    world.verify_with(Verdict::Pass);

    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert!(
        wait.why.as_str().contains("guarded files")
            && wait.why.as_str().contains("tools/rules.toml"),
        "{wait:?}"
    );
    assert_eq!(wait.pull_request.as_str(), "https://forge.test/pull/1");
    let view = BoardView::arrange(UnixMillis::new(0), vec![world.item("a").card]);
    assert_eq!(view.waiting.cards.len(), 1);

    let status = world.doing_after(HOUR);
    assert_eq!(status.doing, Doing::Idle);
    assert!(
        world.item("a").card.merge_wait.is_some(),
        "still not merged"
    );

    let pull = world.0.forge.pulls()[0].clone();
    block_on(plumage_client_app::Forge::merge(
        &world.0.forge,
        &source(),
        pull.number,
        &commit,
        MergeMethod::Rebase,
    ))
    .unwrap();

    world.doing_after(HOUR);

    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_left_for_a_person_to_merge_stops_waiting_once_its_pull_request_is_closed() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);
    assert!(world.item("a").card.merge_wait.is_some());

    world.0.forge.close_pull(&branch());
    world.doing_after(HOUR);

    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_whose_pull_request_is_closed_is_withdrawn_and_put_back_when_it_is_reopened() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);

    world.0.forge.close_pull(&branch());
    world.doing_after(HOUR);

    let card = world.item("a").card;
    assert_eq!(card.merge_wait, None);
    assert_eq!(
        card.withdrawn.as_ref().map(|withdrawal| &withdrawal.reason),
        Some(&Remark::pull_request_closed())
    );
    assert!(matches!(card.state, CardState::Done { .. }));
    let view = BoardView::arrange(UnixMillis::new(0), vec![card]);
    assert_eq!(view.withdrawn.cards.len(), 1);
    assert_eq!(view.waiting.cards.len(), 0);

    world.0.forge.reopen_pull(&branch());
    world.doing_after(HOUR);

    let card = world.item("a").card;
    assert_eq!(card.withdrawn, None);
    assert!(card.merge_wait.is_some());
}

#[test]
fn removed_work_whose_pull_request_is_reopened_is_put_back_on_the_board() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);
    world.0.forge.close_pull(&branch());
    world.doing_after(HOUR);
    let actions = plumage_client_app::BoardActions {
        api: &world.0.board,
    };
    block_on(actions.delete(&[name("a")])).unwrap();

    world.doing_after(HOUR);
    assert!(
        block_on(actions.cards())
            .unwrap()
            .iter()
            .all(|card| card.name != name("a"))
    );

    world.0.forge.reopen_pull(&branch());
    world.doing_after(HOUR);

    let card = world.item("a").card;
    assert_eq!(card.withdrawn, None);
    assert!(card.merge_wait.is_some());
}

#[test]
fn a_pull_request_reopened_while_the_plume_holds_other_work_does_not_end_that_work() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);
    world.0.forge.close_pull(&branch());
    world.doing_after(HOUR);
    assert!(world.item("a").card.withdrawn.is_some());

    world.add_checked("b", &[CHECK]);
    world.0.checks.on(CHECK, FakeCheck::Takes(HOUR * 4));
    world.0.harnesses.every_agent(super::checks::writes("done"));
    world.during(HOUR, |_| world.0.forge.reopen_pull(&branch()));

    assert!(world.item("a").card.merge_wait.is_some());
    assert_eq!(
        world.record().duty,
        Duty::Submitted {
            item: name("b"),
            repo: repo()
        }
    );
}

#[test]
fn done_work_waiting_to_be_merged_is_withdrawn_by_a_person_and_merged_work_is_refused() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);
    let actions = plumage_client_app::BoardActions {
        api: &world.0.board,
    };
    let (item, person) = (name("a"), plume("barn"));
    let reason = Remark::pull_request_closed();

    let card = block_on(actions.withdraw(&item, &person, &reason)).unwrap();
    assert_eq!(card.merge_wait, None);
    assert!(card.withdrawn.is_some());
    assert!(matches!(card.state, CardState::Done { .. }));

    let other = World::with_item("a");
    let merged = other.built_by_someone_else();
    assert_eq!(merged, commit);
    other
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    other.verify_with(Verdict::Pass);
    let pull = other.0.forge.pulls()[0].clone();
    block_on(plumage_client_app::Forge::merge(
        &other.0.forge,
        &source(),
        pull.number,
        &merged,
        MergeMethod::Rebase,
    ))
    .unwrap();
    other.doing_after(HOUR);
    let actions = plumage_client_app::BoardActions {
        api: &other.0.board,
    };
    let refused = block_on(actions.withdraw(&item, &person, &reason)).unwrap_err();
    assert_eq!(refused.to_string(), "this item is done and merged");
}

#[test]
fn work_whose_pull_request_is_merged_by_a_person_is_not_withdrawn() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);
    let pull = world.0.forge.pulls()[0].clone();
    block_on(plumage_client_app::Forge::merge(
        &world.0.forge,
        &source(),
        pull.number,
        &commit,
        MergeMethod::Rebase,
    ))
    .unwrap();

    world.doing_after(HOUR);

    assert_eq!(world.item("a").card.withdrawn, None);
}

#[test]
fn work_that_cannot_be_merged_for_another_reason_waits_for_a_person_too() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .forge
        .push(&branch(), &CommitId::parse(&"c".repeat(40)).unwrap());

    world.verify_with(Verdict::Pass);

    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert!(wait.why.as_str().contains("moved on"), "{wait:?}");
    assert_eq!(wait.pull_request.as_str(), "https://forge.test/pull/1");
}

#[test]
fn a_repo_without_rules_guards_nothing() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml", "Cargo.toml"], None);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
}

fn after_merge_item(world: &World) {
    let draft = Draft {
        name: name("a"),
        title: Title::parse("Package the release").unwrap(),
        verifies: None,
        tags: Vec::new(),
        brief: Brief {
            outcome: Some("It installs.".parse().unwrap()),
            repo: Some(repo()),
            checks: vec![CHECK.parse().unwrap()],
            verify: VerifyWhen::AfterMerge {
                reason: Line::parse("the install trial runs on main").unwrap(),
            },
            ..Brief::default()
        },
        links: Links::default(),
        level: plumage_kernel::ItemLevel::Standard,
    };
    block_on(world.0.board.add(&draft)).unwrap();
    world
        .0
        .checks
        .on(CHECK, FakeCheck::Expects("feature", "done"));
}

#[test]
fn work_marked_to_verify_after_merge_is_merged_before_its_checks_are_reported() {
    let world = World::new();
    after_merge_item(&world);
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    let submitted = world.submitted_commit("a");
    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, submitted);
    assert_eq!(merges[0].method, MergeMethod::Rebase);
    assert_ne!(merges[0].merge_commit, submitted);
    assert_eq!(
        world.0.workspaces.on_remote(&repo(), DEFAULT_BRANCH),
        Some(merges[0].merge_commit.clone())
    );
    assert_eq!(
        world.0.board.merged_commit(&name("a")),
        Some(merges[0].merge_commit.clone())
    );
    assert_eq!(world.0.board.reports(), 1);
    let card = world.item("a").card;
    assert_eq!(
        card.after_merge,
        Some(AfterMerge {
            reason: Line::parse("the install trial runs on main").unwrap(),
            verified: false,
        })
    );
    assert_eq!(
        card.merged_and_verifying().map(Line::as_str),
        Some("the install trial runs on main")
    );
}

#[test]
fn work_marked_to_verify_after_merge_is_not_reported_while_it_waits_for_a_person_to_merge() {
    let world = World::new();
    after_merge_item(&world);
    world
        .0
        .workspaces
        .change_in_every_commit(&["Cargo.toml"], Some(GUARDED_RULES));
    world.0.harnesses.every_agent(builder());

    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.0.board.reports(), 0);
    assert!(!world.is_done("a"));
    assert!(world.record().notices[0].contains("guarded files"));

    let submitted = world.submitted_commit("a");
    let pull = world.0.forge.pulls()[0].clone();
    let landed = block_on(plumage_client_app::Forge::merge(
        &world.0.forge,
        &source(),
        pull.number,
        &submitted,
        MergeMethod::Rebase,
    ))
    .unwrap();

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    assert_eq!(world.0.forge.merges().len(), 1, "merged once, not twice");
    assert_eq!(world.0.board.merged_commit(&name("a")), Some(landed));
}

#[test]
fn after_merge_work_already_merged_before_restart_reports_its_merge_commit_without_merging_again() {
    let world = World::new();
    after_merge_item(&world);
    world.0.board.lose_next_report();
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1, "merged once across the lost report");
    assert_eq!(
        world.0.board.merged_commit(&name("a")),
        Some(merges[0].merge_commit.clone())
    );
}

#[test]
fn work_to_verify_before_the_merge_is_not_merged_when_it_is_submitted() {
    let world = World::with_pull_request();
    world.0.harnesses.every_agent(builder());

    let status = world.doing_after(HOUR);

    world.has_finished("a", &status.doing);
    assert_eq!(world.0.forge.merges(), []);
}

#[test]
fn verified_work_of_a_repo_without_ci_is_merged() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Absent);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
}

#[test]
fn merged_work_reports_the_kept_pictures_it_changed_and_no_other_file() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world.0.workspaces.change_in_every_commit(
        &[
            "apps/gui/test/pictures/under_way.png",
            "apps/gui/lib/under_way.dart",
            "docs/pictures-notes.txt",
        ],
        None,
    );

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
    let kept: Vec<String> = world
        .0
        .board
        .landed_pictures(&name("a"))
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(kept, ["apps/gui/test/pictures/under_way.png"]);
}

#[test]
fn merged_work_that_changed_no_kept_picture_reports_none() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["apps/gui/lib/under_way.dart"], None);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(
        world.0.board.landed_pictures(&name("a")),
        Vec::<Line>::new()
    );
}

#[test]
fn a_branch_brought_up_to_date_by_the_forge_is_merged_at_its_new_head_once_its_checks_pass() {
    let world = World::with_item("a");
    let built = world.built_by_someone_else();
    let updated = brought_up_to_date(&world, &built, "main moved");
    world.0.forge.push(&branch(), &updated);

    world.verify_with(Verdict::Pass);
    assert_eq!(world.0.forge.merges(), []);
    assert!(is_waiting_to_merge(&world, "a"));

    world.0.forge.report_ci(&updated, CiState::Passed);
    world.doing_after(HOUR);

    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, updated);
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

fn verifications_of_a(world: &World) -> Vec<(String, Option<CommitId>)> {
    let snapshot = block_on(world.0.board.snapshot()).unwrap();
    snapshot
        .cards
        .iter()
        .filter(|card| card.verifies == Some(name("a")))
        .map(|card| {
            let detail = world.item(card.name.as_str());
            (card.name.to_string(), detail.brief.base_commit)
        })
        .collect()
}

#[test]
fn a_commit_that_changes_the_diff_after_verification_is_verified_again_and_then_merged() {
    let world = World::with_item("a");
    let verified = world.built_by_someone_else();
    let changed = world
        .0
        .workspaces
        .push_onto(&repo(), "stray", &[verified], "backdoor", "x")
        .unwrap();
    world.0.forge.push(&branch(), &changed);
    world.0.forge.report_ci(&changed, CiState::Passed);

    world.verify_with(Verdict::Pass);

    assert_eq!(
        verifications_of_a(&world),
        [
            ("verify-a".to_owned(), None),
            ("verify-a-2".to_owned(), Some(changed.clone()))
        ]
    );
    assert!(world.is_done("verify-a-2"));
    let opened = &world.item("verify-a-2").progress[0];
    assert_eq!(
        opened.done,
        Prose::verification_opened_again(VerifyAgainReason::DiffChanged, &changed)
    );
    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, changed);
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_branch_that_keeps_changing_is_verified_again_only_so_often_and_then_left_for_a_person() {
    let world = World::with_item("a");
    let mut head = world.built_by_someone_else();
    for (round, file) in ["one", "two", "three"].into_iter().enumerate() {
        head = world
            .0
            .workspaces
            .push_onto(&repo(), "stray", &[head], file, "x")
            .unwrap();
        world.0.forge.push(&branch(), &head);
        world.0.forge.report_ci(&head, CiState::Pending);
        if round == 0 {
            world.verify_with(Verdict::Pass);
        } else {
            world.doing_after(HOUR);
        }
    }

    let verifications = verifications_of_a(&world);
    assert_eq!(verifications.len(), 3, "{verifications:?}");
    assert!(verifications.iter().all(|(name, _)| world.is_done(name)));
    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(world.record().duty, Duty::Free);
    let notices = world.record().notices;
    assert!(
        notices
            .last()
            .is_some_and(|notice| notice.contains("verified again as often as it may be")),
        "{notices:?}"
    );

    world.doing_after(HOUR);

    assert_eq!(verifications_of_a(&world).len(), 3);
    assert_eq!(world.record().notices, notices);
}

#[test]
fn a_branch_that_moved_while_it_was_being_merged_is_merged_at_its_new_head_without_a_person() {
    let world = World::with_item("a");
    let built = world.built_by_someone_else();
    let updated = brought_up_to_date(&world, &built, "updated");
    world.0.forge.move_branch_before_next_merge(&updated);
    world.0.forge.report_ci(&updated, CiState::Passed);

    world.verify_with(Verdict::Pass);

    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, updated);
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_branch_that_moved_while_it_was_being_merged_with_a_changed_diff_is_verified_again() {
    let world = World::with_item("a");
    let verified = world.built_by_someone_else();
    let sneaked = world
        .0
        .workspaces
        .push_onto(&repo(), "stray", &[verified], "backdoor", "x")
        .unwrap();
    world.0.forge.move_branch_before_next_merge(&sneaked);
    world.0.forge.report_ci(&sneaked, CiState::Passed);

    world.verify_with(Verdict::Pass);

    assert_eq!(
        world.item("verify-a-2").brief.base_commit,
        Some(sneaked.clone())
    );
}

#[test]
fn a_merge_the_forge_does_not_yet_allow_is_tried_again() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.fail_next_merge(MergeError::MethodNotAllowed);
    world.0.forge.fail_next_merge(MergeError::MethodNotAllowed);

    world.verify_with(Verdict::Pass);

    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, commit);
    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

#[test]
fn a_refusal_that_ended_another_way_does_not_shorten_the_wait_for_the_next_one() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world.0.forge.fail_next_merge(MergeError::MethodNotAllowed);
    world.0.forge.fail_next_merge(MergeError::MethodNotAllowed);
    world.0.forge.fail_next_merge(MergeError::AlreadyMerged);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.record().duty, Duty::Free);
    assert_eq!(world.record().notices, Vec::<String>::new());
}

fn failed_job() -> FailedCheck {
    FailedCheck {
        job: "rust".to_owned(),
        step: Some("just test".to_owned()),
        first_error: Vec::new(),
        log_tail: vec!["assertion failed: left == right".to_owned()],
    }
}

fn reworks_of_a(world: &World) -> Vec<String> {
    let snapshot = block_on(world.0.board.snapshot()).unwrap();
    snapshot
        .cards
        .iter()
        .filter(|card| card.name.as_str().starts_with("a-rework-"))
        .map(|card| card.name.to_string())
        .collect()
}

#[test]
fn checks_that_failed_are_run_again_first_and_do_not_rework_work_that_passes_then() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Failed);
    world.0.forge.rerun_ends_as(CiState::Passed);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.reruns(), std::slice::from_ref(&commit));
    assert_eq!(reworks_of_a(&world), Vec::<String>::new());
    assert_eq!(world.0.forge.merges().len(), 1);
}

#[test]
fn checks_that_fail_again_open_a_rework_that_names_the_failed_check() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Failed);
    world.0.forge.rerun_ends_as(CiState::Failed);
    world.0.forge.report_failures(vec![failed_job()]);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.reruns(), std::slice::from_ref(&commit));
    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(reworks_of_a(&world), ["a-rework-1"]);
    let rework = world.item("a-rework-1");
    assert_eq!(rework.links.reworks, Some(name("a")));
    assert_eq!(rework.brief.base_commit, Some(commit.clone()));
    let opened = &rework.progress[0];
    assert_eq!(opened.done, Prose::rework_opened(ReworkReason::CiFailed));
    assert_eq!(opened.commit, Some(commit));
    let why = opened.learned.as_ref().expect("it says why").as_str();
    assert!(why.contains("Failed job: rust, step: just test"), "{why}");
    assert!(why.contains("assertion failed: left == right"), "{why}");
    assert_eq!(world.item("a").card.merge_wait, None);
    assert_eq!(world.record().duty, Duty::Free);
}

fn rework_branch() -> BranchName {
    BranchName::for_item(&name("a-rework-1"))
}

fn submitted_rework(world: &World) -> CommitId {
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Failed);
    world.0.forge.rerun_ends_as(CiState::Failed);
    world.0.forge.report_failures(vec![failed_job()]);
    world.0.harnesses.next_agent(judges(Verdict::Pass));
    world.0.harnesses.next_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "fixed"),
        submit(),
    ]));

    world.doing_after(HOUR);

    let briefs = world.0.harnesses.answers();
    let built = briefs
        .iter()
        .find(|brief| brief.contains("a builder. This session has one item: a-rework-1"))
        .unwrap_or_else(|| panic!("no builder was given the rework: {briefs:?}"));
    assert!(
        built.contains("Failed job: rust, step: just test"),
        "{built}"
    );
    assert!(built.contains("assertion failed: left == right"), "{built}");
    assert!(world.is_done("a-rework-1"));
    world
        .item("a-rework-1")
        .result
        .and_then(|result| result.final_commit)
        .expect("the rework was submitted")
}

#[test]
fn a_rework_for_failed_checks_is_built_from_the_failed_check_verified_and_the_work_then_merges() {
    let world = World::with_item("a");
    let fixed = submitted_rework(&world);
    world.0.forge.push(&branch(), &fixed);
    world.0.forge.report_ci(&fixed, CiState::Passed);
    world.add_verification("verify-a-rework-1", Some("a-rework-1"));
    world.0.harnesses.next_agent(judges(Verdict::Pass));

    world.doing_after(HOUR);

    assert!(world.is_done("verify-a-rework-1"));
    assert_eq!(world.0.forge.merges().len(), 1);
}

#[test]
fn a_rework_that_has_not_merged_closes_no_pull_request() {
    let world = World::with_item("a");
    submitted_rework(&world);

    world.doing_after(HOUR);

    assert!(world.0.forge.is_open(&branch()));
    assert_eq!(world.0.forge.closed_with_comment(), []);
}

#[test]
fn a_rework_that_merges_closes_the_pull_requests_of_every_attempt_it_replaces() {
    let world = World::with_item("a");
    let fixed = submitted_rework(&world);
    world.0.forge.push(&rework_branch(), &fixed);
    world.0.forge.report_ci(&fixed, CiState::Passed);
    world.add_verification("verify-a-rework-1", Some("a-rework-1"));
    world.0.harnesses.next_agent(judges(Verdict::Pass));

    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert!(!world.0.forge.is_open(&branch()));
    let comments = world.0.forge.closed_with_comment();
    assert!(
        comments
            .iter()
            .all(|(_, said)| !said.contains("pull request"))
    );
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].0, branch());
    assert!(comments[0].1.contains("a-rework-1"), "{}", comments[0].1);
    assert!(world.0.forge.pulls().iter().any(|pull| pull.merged));
}

#[test]
fn a_rework_that_merges_closes_every_attempt_in_the_chain_it_replaces() {
    let world = World::with_item("a");
    let first = submitted_rework(&world);
    let second_branch = BranchName::for_item(&name("a-rework-2"));
    let draft = Draft {
        name: name("a-rework-2"),
        title: Title::parse("Rotate plume tokens daily").unwrap(),
        verifies: None,
        level: plumage_kernel::ItemLevel::Standard,
        tags: Vec::new(),
        brief: Brief {
            outcome: Some("It works.".parse().unwrap()),
            repo: Some(repo()),
            ..Brief::default()
        },
        links: Links {
            reworks: Some(name("a-rework-1")),
            ..Links::default()
        },
    };
    block_on(world.0.board.add(&draft)).unwrap();
    let barn = plume("barn");
    let submission = Submission {
        summary: prose("Done."),
        final_commit: Some(first.clone()),
    };
    block_on(world.0.board.claim(&name("a-rework-2"), &barn)).unwrap();
    block_on(
        world
            .0
            .board
            .submit(&name("a-rework-2"), &barn, &submission),
    )
    .unwrap();
    world.0.board.finish(&name("a-rework-2"));
    for attempt in [rework_branch(), second_branch.clone()] {
        world.0.forge.push(&attempt, &first);
        block_on(plumage_client_app::Forge::find_or_open(
            &world.0.forge,
            &source(),
            &attempt,
            "feat: Attempt",
        ))
        .unwrap();
    }
    world.0.forge.report_ci(&first, CiState::Passed);
    world.add_verification("verify-a-rework-2", Some("a-rework-2"));
    world.0.harnesses.next_agent(judges(Verdict::Pass));

    world.doing_after(HOUR);

    assert!(!world.0.forge.is_open(&branch()));
    assert!(!world.0.forge.is_open(&rework_branch()));
    let closed: Vec<BranchName> = world
        .0
        .forge
        .closed_with_comment()
        .into_iter()
        .inspect(|(_, comment)| assert!(comment.contains("a-rework-2"), "{comment}"))
        .map(|(branch, _)| branch)
        .collect();
    assert!(closed.contains(&branch()), "{closed:?}");
    assert!(closed.contains(&rework_branch()), "{closed:?}");
}

#[test]
fn a_version_waiting_to_be_merged_is_settled_not_withdrawn_when_its_rework_merges() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);
    assert!(world.item("a").card.merge_wait.is_some());
    let draft = Draft {
        name: name("a-rework-1"),
        title: Title::parse("Rotate plume tokens daily").unwrap(),
        verifies: None,
        level: plumage_kernel::ItemLevel::Standard,
        tags: Vec::new(),
        brief: Brief {
            outcome: Some("It works.".parse().unwrap()),
            repo: Some(repo()),
            ..Brief::default()
        },
        links: Links {
            reworks: Some(name("a")),
            ..Links::default()
        },
    };
    block_on(world.0.board.add(&draft)).unwrap();
    let barn = plume("barn");
    let submission = Submission {
        summary: prose("Done."),
        final_commit: Some(commit.clone()),
    };
    block_on(world.0.board.claim(&name("a-rework-1"), &barn)).unwrap();
    block_on(
        world
            .0
            .board
            .submit(&name("a-rework-1"), &barn, &submission),
    )
    .unwrap();
    world.0.board.finish(&name("a-rework-1"));
    world.0.forge.push(&rework_branch(), &commit);
    let number = block_on(plumage_client_app::Forge::find_or_open(
        &world.0.forge,
        &source(),
        &rework_branch(),
        "feat: Rework",
    ))
    .unwrap();
    world.0.forge.report_ci(&commit, CiState::Passed);
    block_on(plumage_client_app::Forge::merge(
        &world.0.forge,
        &source(),
        number.number,
        &commit,
        MergeMethod::Rebase,
    ))
    .unwrap();

    world.doing_after(HOUR);

    assert!(!world.0.forge.is_open(&branch()));
    let card = world.item("a").card;
    assert_eq!(card.merge_wait, None);
    assert_eq!(card.withdrawn, None);
}

#[test]
fn a_pull_request_plumage_did_not_open_is_left_open_when_a_rework_merges() {
    let world = World::with_item("a");
    let fixed = submitted_rework(&world);
    let stranger = BranchName::parse("plumage/not-on-the-board").unwrap();
    let person = BranchName::parse("someone/else").unwrap();
    for branch in [&stranger, &person] {
        world.0.forge.push(branch, &fixed);
        block_on(plumage_client_app::Forge::find_or_open(
            &world.0.forge,
            &source(),
            branch,
            "feat: Theirs",
        ))
        .unwrap();
    }
    world.0.forge.push(&rework_branch(), &fixed);
    world.0.forge.report_ci(&fixed, CiState::Passed);
    world.add_verification("verify-a-rework-1", Some("a-rework-1"));
    world.0.harnesses.next_agent(judges(Verdict::Pass));

    world.doing_after(HOUR);

    assert!(!world.0.forge.is_open(&branch()));
    assert!(world.0.forge.is_open(&stranger));
    assert!(world.0.forge.is_open(&person));
}

#[test]
fn withdrawing_an_item_closes_its_pull_request_and_keeps_its_branch() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);
    assert!(world.0.forge.is_open(&branch()));
    let actions = plumage_client_app::BoardActions {
        api: &world.0.board,
    };
    let reason = Remark::parse("Not wanted any more.").unwrap();
    block_on(actions.withdraw(&name("a"), &plume("barn"), &reason)).unwrap();

    world.doing_after(HOUR);

    assert!(!world.0.forge.is_open(&branch()));
    let comments = world.0.forge.closed_with_comment();
    assert!(
        comments
            .iter()
            .all(|(_, said)| !said.contains("pull request"))
    );
    assert_eq!(comments.len(), 1);
    assert!(comments[0].1.contains("withdrawn"), "{}", comments[0].1);
    assert_eq!(world.0.forge.pulls().len(), 1);
}

#[test]
fn work_that_conflicts_with_the_default_branch_gets_a_rework_that_names_the_files() {
    let world = World::with_item("a");
    let commit = world.built_by_someone_else();
    world.0.workspaces.conflict_next_merge(&["feature"]);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(reworks_of_a(&world), ["a-rework-1"]);
    let opened = &world.item("a-rework-1").progress[0];
    assert_eq!(opened.done, Prose::rework_opened(ReworkReason::Conflict));
    assert_eq!(opened.commit, Some(commit));
    let why = opened.learned.as_ref().expect("it says why").as_str();
    assert!(
        why.contains("conflicts with the default branch in: feature"),
        "{why}"
    );
}

fn in_project(world: &World, raw: &str, gates: &[GateChange]) -> ProjectId {
    let project = ProjectId::parse(raw).unwrap();
    world.0.projects.start(Project {
        id: project.clone(),
        title: Title::parse("A project").unwrap(),
        created_at: UnixMillis::new(1),
        suspended: None,
    });
    for change in gates {
        block_on(
            world
                .0
                .projects
                .change_merge_gates(&project, change.clone(), &plume("tawny")),
        )
        .unwrap();
    }
    world.0.projects.item_sent_by(&name("a"), &project);
    project
}

fn guarded_change(world: &World) {
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
}

#[test]
fn a_project_with_your_approval_holds_guarded_work_at_that_gate() {
    let world = World::with_item("a");
    in_project(&world, "careful", &[]);
    world.built_by_someone_else();
    guarded_change(&world);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::YourApproval));
}

#[test]
fn a_project_without_your_approval_merges_the_same_work_by_itself() {
    let world = World::with_item("a");
    in_project(
        &world,
        "easygoing",
        &[GateChange::Remove(GateKind::YourApproval)],
    );
    world.built_by_someone_else();
    guarded_change(&world);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_your_approval_merges_by_itself_once_its_project_drops_that_gate() {
    let world = World::with_item("a");
    let project = in_project(&world, "careful", &[]);
    world.built_by_someone_else();
    guarded_change(&world);
    world.verify_with(Verdict::Pass);
    assert_eq!(world.0.forge.merges(), []);
    assert!(world.item("a").card.merge_wait.is_some());

    block_on(world.0.projects.change_merge_gates(
        &project,
        GateChange::Remove(GateKind::YourApproval),
        &plume("tawny"),
    ))
    .unwrap();
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_your_approval_stays_held_while_its_project_keeps_that_gate() {
    let world = World::with_item("a");
    in_project(&world, "careful", &[]);
    world.built_by_someone_else();
    guarded_change(&world);
    world.verify_with(Verdict::Pass);

    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::YourApproval));
}

#[test]
fn work_that_no_project_sent_passes_the_five_standard_gates() {
    let world = World::with_item("a");
    world.built_by_someone_else();
    guarded_change(&world);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::YourApproval));
}

#[test]
fn work_held_for_a_person_does_not_hold_other_work_in_the_project() {
    let world = World::with_item("a");
    in_project(&world, "careful", &[]);
    world.built_by_someone_else();
    guarded_change(&world);
    world.verify_with(Verdict::Pass);
    assert!(world.item("a").card.merge_wait.is_some());

    world.0.harnesses.every_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "done"),
        FakeStep::Wait(MINUTE * 5),
        submit(),
    ]));
    world.add("b");
    world.while_running(async |_| {
        world.wait(MINUTE).await;
        assert_eq!(world.0.harnesses.running(), 1);
    });
}

fn held_at_your_approval(world: &World) -> (ProjectId, CommitId) {
    let project = in_project(world, "careful", &[]);
    let commit = world.built_by_someone_else();
    guarded_change(world);
    world.verify_with(Verdict::Pass);
    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(
        world.item("a").card.merge_wait.expect("it waits").gate,
        Some(GateKind::YourApproval)
    );
    (project, commit)
}

impl World {
    fn change_gate(&self, project: &ProjectId, change: GateChange) {
        block_on(
            self.0
                .projects
                .change_merge_gates(project, change, &plume("tawny")),
        )
        .unwrap();
        self.doing_after(HOUR);
    }
}

fn drop_your_approval(world: &World, project: &ProjectId) {
    block_on(world.0.projects.change_merge_gates(
        project,
        GateChange::Remove(GateKind::YourApproval),
        &plume("tawny"),
    ))
    .unwrap();
    world.doing_after(HOUR);
}

#[test]
fn work_held_at_a_removed_gate_that_now_conflicts_gets_a_rework_naming_the_files() {
    let world = World::with_item("a");
    let (project, commit) = held_at_your_approval(&world);
    world.0.workspaces.conflict_next_merge(&["feature"]);

    drop_your_approval(&world, &project);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(reworks_of_a(&world), ["a-rework-1"]);
    let opened = &world.item("a-rework-1").progress[0];
    assert_eq!(opened.done, Prose::rework_opened(ReworkReason::Conflict));
    assert_eq!(opened.commit, Some(commit));
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_your_approval_whose_pull_request_comes_to_conflict_gets_one_rework() {
    let world = World::with_item("a");
    let (_, commit) = held_at_your_approval(&world);
    world.0.workspaces.conflict_next_merge(&["feature"]);

    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(reworks_of_a(&world), ["a-rework-1"]);
    let opened = &world.item("a-rework-1").progress[0];
    assert_eq!(opened.done, Prose::rework_opened(ReworkReason::Conflict));
    assert_eq!(opened.commit, Some(commit));
    let why = opened.learned.as_ref().expect("it says why").as_str();
    assert!(why.contains("feature"), "{why}");
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_your_approval_that_is_only_behind_main_or_not_known_yet_gets_no_rework() {
    let world = World::with_item("a");
    held_at_your_approval(&world);
    world
        .0
        .workspaces
        .fail_next_mergeability(MergeabilityError::Busy);
    let before = world.0.forge.asked().len();

    world.doing_after(HOUR);

    assert_eq!(reworks_of_a(&world), Vec::<String>::new());
    let wait = world.item("a").card.merge_wait.expect("it still waits");
    assert_eq!(wait.gate, Some(GateKind::YourApproval));
    let asked = world.0.forge.asked().split_off(before);
    assert!(
        asked
            .iter()
            .all(|(what, _)| *what == "look" || *what == "ci"),
        "{asked:?}"
    );
}

#[test]
fn work_held_at_your_approval_whose_checks_turn_red_gets_one_rework_naming_the_check() {
    let world = World::with_item("a");
    let (_, commit) = held_at_your_approval(&world);
    world.0.forge.report_ci(&commit, CiState::Failed);
    world.0.forge.rerun_ends_as(CiState::Failed);
    world.0.forge.report_failures(vec![failed_job()]);

    world.doing_after(HOUR);
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(reworks_of_a(&world), ["a-rework-1"]);
    let opened = &world.item("a-rework-1").progress[0];
    assert_eq!(opened.done, Prose::rework_opened(ReworkReason::CiFailed));
    let why = opened.learned.as_ref().expect("it says why").as_str();
    assert!(why.contains("Failed job: rust, step: just test"), "{why}");
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_your_approval_whose_checks_pass_by_the_batched_look_is_never_asked_in_detail() {
    let world = World::with_item("a");
    let (_, commit) = held_at_your_approval(&world);
    world.0.forge.report_ci(&commit, CiState::Passed);
    let before = ci_reads(&world);

    world.doing_after(10 * HOUR);

    assert_eq!(ci_reads(&world) - before, 0);
    assert_eq!(reworks_of_a(&world), Vec::<String>::new());
}

#[test]
fn work_held_at_your_approval_is_read_in_detail_only_when_its_batched_look_changes() {
    let world = World::with_item("a");
    let (_, commit) = held_at_your_approval(&world);
    world.0.forge.report_ci(&commit, CiState::Failed);
    world.0.forge.rerun_ends_as(CiState::Pending);
    let before = ci_reads(&world);

    world.doing_after(10 * HOUR);

    assert_eq!(ci_reads(&world) - before, 1);
    assert_eq!(world.0.forge.reruns(), [commit]);
    assert_eq!(reworks_of_a(&world), Vec::<String>::new());
}

fn ci_reads(world: &World) -> usize {
    world
        .0
        .forge
        .asked()
        .iter()
        .filter(|(what, _)| *what == "ci")
        .count()
}

#[test]
fn work_held_at_a_removed_gate_whose_checks_now_fail_gets_a_rework_naming_the_check() {
    let world = World::with_item("a");
    let (project, commit) = held_at_your_approval(&world);
    world.0.forge.report_ci(&commit, CiState::Failed);
    world.0.forge.rerun_ends_as(CiState::Failed);
    world.0.forge.report_failures(vec![failed_job()]);

    drop_your_approval(&world, &project);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(reworks_of_a(&world), ["a-rework-1"]);
    let opened = &world.item("a-rework-1").progress[0];
    assert_eq!(opened.done, Prose::rework_opened(ReworkReason::CiFailed));
    let why = opened.learned.as_ref().expect("it says why").as_str();
    assert!(why.contains("Failed job: rust, step: just test"), "{why}");
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_a_removed_gate_whose_branch_changed_is_verified_again_and_then_merged() {
    let world = World::with_item("a");
    let (project, verified) = held_at_your_approval(&world);
    let changed = world
        .0
        .workspaces
        .push_onto(&repo(), "stray", &[verified], "backdoor", "x")
        .unwrap();
    world.0.forge.push(&branch(), &changed);
    world.0.forge.report_ci(&changed, CiState::Passed);

    drop_your_approval(&world, &project);

    assert_eq!(
        world.item("verify-a-2").brief.base_commit,
        Some(changed.clone())
    );
    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, changed);
}

#[test]
fn work_held_at_a_removed_gate_is_merged_at_the_commit_the_latest_verification_passed() {
    let world = World::with_item("a");
    let (project, verified) = held_at_your_approval(&world);
    let changed = world
        .0
        .workspaces
        .push_onto(&repo(), "stray", &[verified], "backdoor", "x")
        .unwrap();
    world.0.forge.push(&branch(), &changed);
    world.0.forge.report_ci(&changed, CiState::Passed);
    let barn = plume("barn");
    let second = block_on(world.0.board.verify_again(
        &name("a"),
        &changed,
        VerifyAgainReason::DiffChanged,
        &barn,
    ))
    .unwrap();
    block_on(world.0.board.claim(&second, &barn)).unwrap();
    block_on(world.0.board.judge(
        &second,
        &barn,
        &Judgement {
            verdict: Verdict::Pass,
            reasons: prose("Seen it."),
            commit: Some(changed.clone()),
            results: None,
        },
    ))
    .unwrap();
    assert!(world.item("a").card.merge_wait.is_some());

    drop_your_approval(&world, &project);

    let merges = world.0.forge.merges();
    assert_eq!(merges.len(), 1);
    assert_eq!(merges[0].head, changed);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_a_removed_gate_whose_branch_vanished_waits_for_a_person_without_a_gate() {
    let world = World::with_item("a");
    let (project, _) = held_at_your_approval(&world);
    world
        .0
        .forge
        .push(&branch(), &CommitId::parse(&"c".repeat(40)).unwrap());

    drop_your_approval(&world, &project);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, None);
    assert!(
        wait.why.as_str().contains("moved on"),
        "{}",
        wait.why.as_str()
    );
}

#[test]
fn work_held_at_a_removed_gate_whose_checks_are_still_running_is_merged_when_they_pass() {
    let world = World::with_item("a");
    let (project, commit) = held_at_your_approval(&world);
    world.0.forge.report_ci(&commit, CiState::Pending);

    drop_your_approval(&world, &project);

    assert_eq!(world.0.forge.merges(), []);
    assert!(world.item("a").card.merge_wait.is_some());

    world.0.forge.report_ci(&commit, CiState::Passed);
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_a_removed_gate_is_left_to_a_free_plume_and_survives_the_forge_being_unreachable() {
    let world = World::with_item("a");
    let (project, _) = held_at_your_approval(&world);
    block_on(world.0.projects.change_merge_gates(
        &project,
        GateChange::Remove(GateKind::YourApproval),
        &plume("tawny"),
    ))
    .unwrap();
    world
        .0
        .forge
        .fail_next_merge(MergeError::ForgeUnreachable("down".to_owned()));

    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
    assert_eq!(world.record().duty, Duty::Free);
}

#[test]
fn work_held_at_a_removed_gate_that_another_gate_now_holds_names_that_gate() {
    let world = World::with_item("a");
    let (project, _) = held_at_your_approval(&world);
    let at_sign_off = MergeWait {
        why: Line::parse("the design is not signed off").unwrap(),
        pull_request: Line::parse("pull request #1").unwrap(),
        gate: Some(GateKind::DesignSignOff),
    };
    block_on(
        world
            .0
            .board
            .report_merge(&name("a"), Some(&at_sign_off), &[]),
    )
    .unwrap();
    block_on(world.0.projects.change_merge_gates(
        &project,
        GateChange::Remove(GateKind::DesignSignOff),
        &plume("tawny"),
    ))
    .unwrap();
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::YourApproval));
    assert_eq!(world.record().duty, Duty::Free);
}

fn busy_with_unusual_record(world: &World, project: &ProjectId) -> PlumeRecord {
    block_on(world.0.projects.change_merge_gates(
        project,
        GateChange::Remove(GateKind::YourApproval),
        &plume("tawny"),
    ))
    .unwrap();
    let mut record = world.record();
    record.tally = Tally {
        never_asked: 1,
        unfinished: 2,
        broken_off: 1,
        ..Tally::default()
    };
    plumage_client_app::PlumeRecords::store(&world.0.records, &record).unwrap();
    world.0.clock.set(world.0.clock.now().plus(HOUR));
    record
}

fn assert_left_alone(world: &World, before: &PlumeRecord) {
    let after = world.record();
    assert_eq!(after.duty, before.duty);
    assert!(before.conversation.is_some());
    assert_eq!(after.conversation, before.conversation);
    assert_eq!(after.tally, before.tally);
    assert_eq!(world.0.forge.merges(), []);
    assert!(world.item("a").card.merge_wait.is_some());
}

#[test]
fn work_held_at_a_removed_gate_does_not_touch_a_plume_that_is_working_on_other_work() {
    let world = World::with_item("a");
    let (project, _) = held_at_your_approval(&world);
    world.add("b");
    world.0.harnesses.every_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "half"),
        FakeStep::Wait(HOUR * 4),
    ]));
    world.doing_after(MINUTE * 2);
    assert!(matches!(&world.record().duty, Duty::Working { item, .. } if *item == name("b")));

    let before = busy_with_unusual_record(&world, &project);
    world.doing_after(MINUTE * 2);

    assert!(matches!(&before.duty, Duty::Working { item, .. } if *item == name("b")));
    assert_left_alone(&world, &before);
}

#[test]
fn work_held_at_a_removed_gate_does_not_touch_a_plume_that_has_just_submitted_other_work() {
    let world = World::with_item("a");
    let (project, _) = held_at_your_approval(&world);
    world.add_checked("b", &[CHECK]);
    world.0.checks.on(CHECK, FakeCheck::Takes(HOUR * 4));
    world.0.harnesses.every_agent(super::checks::writes("done"));
    world.doing_after(MINUTE * 2);
    assert!(matches!(&world.record().duty, Duty::Submitted { item, .. } if *item == name("b")));

    let before = busy_with_unusual_record(&world, &project);
    world.doing_after(MINUTE * 2);

    assert!(matches!(&before.duty, Duty::Submitted { item, .. } if *item == name("b")));
    assert_left_alone(&world, &before);
}

fn adds(gate: Gate) -> GateChange {
    GateChange::Add { gate, place: None }
}

fn command_gate(text: &str) -> Gate {
    Gate::RunCommand(CheckCommand::parse(text).unwrap())
}

fn cost_of_a(world: &World, dollars: u64) {
    world.0.board.note_item_cost(
        &name("a"),
        ItemCost {
            priced: Micros(dollars * 1_000_000),
            ..ItemCost::default()
        },
    );
}

#[test]
fn run_a_command_runs_the_command_on_the_exact_commit_and_merges_once_it_succeeds() {
    let world = World::with_item("a");
    in_project(&world, "gated", &[adds(command_gate("just gate"))]);
    let commit = world.built_by_someone_else();
    world.0.checks.on(
        "just gate",
        FakeCheck::Ends(CheckEnd::Exited(0), b"fine".to_vec()),
    );

    world.verify_with(Verdict::Pass);

    let ran: Vec<String> = world
        .0
        .checks
        .ran()
        .iter()
        .map(|order| order.command.to_string())
        .collect();
    assert_eq!(ran, ["just gate"]);
    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.0.forge.merges()[0].head, commit);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn run_a_command_holds_work_whose_command_fails_and_sends_it_back_with_what_it_printed() {
    let world = World::with_item("a");
    in_project(&world, "gated", &[adds(command_gate("just gate"))]);
    let commit = world.built_by_someone_else();
    world.0.checks.on(
        "just gate",
        FakeCheck::Ends(CheckEnd::Exited(1), b"the schema is out of date".to_vec()),
    );

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert_eq!(reworks_of_a(&world), ["a-rework-1"]);
    let opened = &world.item("a-rework-1").progress[0];
    assert_eq!(opened.commit, Some(commit));
    let why = opened.learned.as_ref().expect("it says why").as_str();
    assert!(why.contains("`just gate` failed"), "{why}");
    assert!(why.contains("the schema is out of date"), "{why}");
}

#[test]
fn run_a_command_does_not_run_for_a_project_that_did_not_add_it() {
    let world = World::with_item("a");
    in_project(&world, "plain", &[]);
    world.built_by_someone_else();

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.checks.ran(), []);
    assert_eq!(world.0.forge.merges().len(), 1);
}

#[test]
fn run_a_command_is_not_run_again_for_a_commit_it_passed_on() {
    let world = World::with_item("a");
    in_project(&world, "gated", &[adds(command_gate("just gate"))]);
    world.built_by_someone_else();
    world.0.forge.fail_next_merge(MergeError::Computing);

    world.verify_with(Verdict::Pass);
    world.doing_after(HOUR);

    assert_eq!(world.0.checks.ran().len(), 1);
}

#[test]
fn run_a_command_is_not_run_by_the_tender_while_the_keeper_works_on_other_work() {
    let world = World::with_item("a");
    in_project(&world, "gated", &[adds(command_gate("just gate"))]);
    let commit = world.built_by_someone_else();
    world.0.checks.on(
        "just gate",
        FakeCheck::Ends(CheckEnd::Exited(0), b"fine".to_vec()),
    );
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.verify_with(Verdict::Pass);
    assert!(is_waiting_to_merge(&world, "a"));
    world.add("b");
    world.0.harnesses.every_agent(agent([
        WHOAMI,
        FakeStep::Write("feature", "half"),
        FakeStep::Wait(HOUR * 4),
    ]));
    world.doing_after(MINUTE * 2);
    assert!(matches!(&world.record().duty, Duty::Working { item, .. } if *item == name("b")));

    assert_eq!(world.0.checks.ran(), [], "before ci passed");
    world.0.forge.report_ci(&commit, CiState::Passed);
    world.doing_after(MINUTE);

    assert_eq!(world.0.checks.ran(), []);
    assert_eq!(world.0.forge.merges(), []);
    assert!(matches!(&world.record().duty, Duty::Working { item, .. } if *item == name("b")));
}

#[test]
fn cost_limit_holds_work_that_cost_more_for_a_person_at_that_gate() {
    let world = World::with_item("a");
    in_project(
        &world,
        "frugal",
        &[adds(Gate::CostLimit(Micros(5_000_000)))],
    );
    world.built_by_someone_else();
    cost_of_a(&world, 7);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::CostLimit));
    assert!(wait.why.as_str().contains("$5.00"), "{}", wait.why);
    assert!(wait.why.as_str().contains("$7.00"), "{}", wait.why);
}

#[test]
fn cost_limit_lets_work_that_cost_no_more_merge_by_itself() {
    let world = World::with_item("a");
    in_project(
        &world,
        "frugal",
        &[adds(Gate::CostLimit(Micros(5_000_000)))],
    );
    world.built_by_someone_else();
    cost_of_a(&world, 5);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn cost_limit_is_set_per_project() {
    let world = World::with_item("a");
    in_project(
        &world,
        "generous",
        &[
            adds(Gate::CostLimit(Micros(5_000_000))),
            GateChange::Set(Gate::CostLimit(Micros(50_000_000))),
        ],
    );
    world.built_by_someone_else();
    cost_of_a(&world, 7);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
}

fn cost_of(world: &World, item: &str, dollars: u64) {
    world.0.board.note_item_cost(
        &name(item),
        ItemCost {
            priced: Micros(dollars * 1_000_000),
            ..ItemCost::default()
        },
    );
}

#[test]
fn cost_limit_counts_what_the_verification_cost_once_because_the_server_already_adds_it() {
    let world = World::with_item("a");
    in_project(
        &world,
        "frugal",
        &[adds(Gate::CostLimit(Micros(5_000_000)))],
    );
    world.built_by_someone_else();
    cost_of(&world, "a", 4);
    cost_of(&world, "verify-a", 2);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn cost_limit_counts_a_reworked_piece_from_the_work_it_started_with() {
    let world = World::with_item("a");
    let project = in_project(
        &world,
        "frugal",
        &[adds(Gate::CostLimit(Micros(5_000_000)))],
    );
    world.0.projects.item_sent_by(&name("a-rework-1"), &project);
    let fixed = submitted_rework(&world);
    cost_of(&world, "a", 7);
    cost_of(&world, "a-rework-1", 1);
    world.0.forge.push(&branch(), &fixed);
    world.0.forge.report_ci(&fixed, CiState::Passed);
    world.add_verification("verify-a-rework-1", Some("a-rework-1"));
    world.0.harnesses.next_agent(judges(Verdict::Pass));

    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a-rework-1").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::CostLimit));
    assert!(wait.why.as_str().contains("$7.00"), "{}", wait.why);
}

#[test]
fn work_held_at_cost_limit_merges_once_the_limit_is_raised_over_what_it_cost() {
    let world = World::with_item("a");
    let project = in_project(
        &world,
        "frugal",
        &[adds(Gate::CostLimit(Micros(5_000_000)))],
    );
    world.built_by_someone_else();
    cost_of_a(&world, 7);
    world.verify_with(Verdict::Pass);
    assert_eq!(world.0.forge.merges(), []);

    world.change_gate(
        &project,
        GateChange::Set(Gate::CostLimit(Micros(10_000_000))),
    );

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_cost_limit_stays_held_when_the_limit_is_raised_but_not_enough() {
    let world = World::with_item("a");
    let project = in_project(
        &world,
        "frugal",
        &[adds(Gate::CostLimit(Micros(5_000_000)))],
    );
    world.built_by_someone_else();
    cost_of_a(&world, 7);
    world.verify_with(Verdict::Pass);

    world.change_gate(
        &project,
        GateChange::Set(Gate::CostLimit(Micros(6_000_000))),
    );

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::CostLimit));
}

#[test]
fn run_a_command_leaves_no_checkout_behind_whether_it_passes_or_fails() {
    for exit in [0, 1] {
        let world = World::with_item("a");
        in_project(&world, "gated", &[adds(command_gate("just gate"))]);
        world.built_by_someone_else();
        world.0.checks.on(
            "just gate",
            FakeCheck::Ends(CheckEnd::Exited(exit), b"out".to_vec()),
        );

        world.verify_with(Verdict::Pass);

        assert_eq!(world.0.checks.ran().len(), 1);
        assert_eq!(world.0.workspaces.checkouts(), 0, "exit {exit}");
    }
}

const DROPS_DATA: &str = "ALTER TABLE items DROP COLUMN note;";
const ADDS_DATA: &str =
    "CREATE TABLE notes (id TEXT PRIMARY KEY);\nALTER TABLE items ADD COLUMN note TEXT;";
const MIGRATION: &str = "crates/backend/adapters/sqlite/migrations/0045_notes.sql";

#[test]
fn work_that_deletes_or_converts_stored_data_waits_at_your_approval() {
    let world = World::with_item("a");
    in_project(&world, "careful", &[]);
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .script_in_every_commit(MIGRATION, DROPS_DATA);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::YourApproval));
    assert!(wait.why.as_str().contains(MIGRATION), "{}", wait.why);
}

#[test]
fn work_that_only_adds_to_stored_data_does_not_wait() {
    let world = World::with_item("a");
    in_project(&world, "careful", &[]);
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .script_in_every_commit(MIGRATION, ADDS_DATA);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_that_deletes_stored_data_merges_in_a_project_without_your_approval() {
    let world = World::with_item("a");
    in_project(
        &world,
        "easygoing",
        &[GateChange::Remove(GateKind::YourApproval)],
    );
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .script_in_every_commit(MIGRATION, DROPS_DATA);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
}

#[test]
fn a_verifiers_session_is_shown_only_the_folder_of_what_it_is_told_to_read() {
    let world = World::with_item("a");
    world.delivered_by_default_branch();

    world.verify_with(Verdict::Pass);

    let verifier = &world.0.harnesses.launches()[0];
    assert_eq!(verifier.mirrors, [PathBuf::from("/reads/tawny/plumage")]);
}

const ABOUT_A: &str =
    "a is verified but changes guarded files, so it is not merged: tools/rules.toml";
const UNSAVED_A: &str = "work left on a is not in its log: kept whole at /somewhere/a";

fn guarded_and_noted(world: &World) -> CommitId {
    let commit = world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));
    world.verify_with(Verdict::Pass);
    let mut record = world.record();
    record.notices.push(UNSAVED_A.to_owned());
    plumage_client_app::PlumeRecords::store(&world.0.records, &record).unwrap();
    assert!(world.record().notices.iter().any(|note| note == ABOUT_A));
    commit
}

#[test]
fn a_note_about_a_piece_a_person_merged_goes_also_if_that_happened_while_the_roost_was_stopped() {
    let world = World::with_item("a");
    let commit = guarded_and_noted(&world);

    world.0.forge.merge_pull(&branch(), &commit);
    world.doing_after(HOUR);

    assert_eq!(world.record().notices, [UNSAVED_A]);
}

#[test]
fn a_note_about_a_piece_whose_pull_request_was_closed_goes_with_its_withdrawal() {
    let world = World::with_item("a");
    guarded_and_noted(&world);

    world.0.forge.close_pull(&branch());
    world.doing_after(HOUR);

    assert!(world.item("a").card.withdrawn.is_some());
    assert_eq!(world.record().notices, [UNSAVED_A]);
}

#[test]
fn a_note_about_a_piece_withdrawn_by_a_person_goes() {
    let world = World::with_item("a");
    guarded_and_noted(&world);

    block_on(plumage_client_app::BoardApi::withdraw(
        &world.0.board,
        &name("a"),
        &plume("barn"),
        &Remark::pull_request_closed(),
    ))
    .unwrap();
    world.doing_after(HOUR);

    assert_eq!(world.record().notices, [UNSAVED_A]);
}

#[test]
fn notes_about_a_piece_that_still_waits_stay() {
    let world = World::with_item("a");
    guarded_and_noted(&world);

    world.doing_after(HOUR);

    assert_eq!(world.record().notices, [ABOUT_A, UNSAVED_A]);
}

#[test]
fn nothing_is_dropped_while_the_server_cannot_be_reached() {
    let world = World::with_item("a");
    let commit = guarded_and_noted(&world);
    world.0.forge.merge_pull(&branch(), &commit);

    for _ in 0..6 {
        world.0.board.fail_next(unreachable());
    }
    world.doing_after(MINUTE / 2);

    assert_eq!(world.record().notices, [ABOUT_A, UNSAVED_A]);
}

fn approval(setting: Approval) -> GateChange {
    GateChange::Set(Gate::YourApproval(setting))
}

fn holds_everything(world: &World, raw: &str) -> ProjectId {
    in_project(world, raw, &[approval(Approval::Everything)])
}

fn is_held_at_your_approval(world: &World) -> bool {
    world
        .item("a")
        .card
        .merge_wait
        .is_some_and(|wait| wait.gate == Some(GateKind::YourApproval))
}

#[test]
fn a_project_holding_everything_holds_work_that_touches_no_protected_file() {
    let world = World::with_item("a");
    holds_everything(&world, "careful");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml"], Some(GUARDED_RULES));

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert!(is_held_at_your_approval(&world));
}

#[test]
fn a_project_holding_everything_holds_work_of_a_repo_without_rules() {
    let world = World::with_item("a");
    holds_everything(&world, "careful");
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml", "Cargo.toml"], None);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::YourApproval));
    assert_eq!(wait.pull_request.as_str(), "https://forge.test/pull/1");
    let view = BoardView::arrange(UnixMillis::new(0), vec![world.item("a").card]);
    assert_eq!(view.waiting.cards.len(), 1);
}

#[test]
fn work_held_at_everything_merges_once_a_person_merges_its_pull_request() {
    let world = World::with_item("a");
    holds_everything(&world, "careful");
    let commit = world.built_by_someone_else();
    world.verify_with(Verdict::Pass);
    world.doing_after(HOUR);
    assert_eq!(world.0.forge.merges(), []);
    assert!(is_held_at_your_approval(&world));

    let pull = world.0.forge.pulls()[0].clone();
    block_on(plumage_client_app::Forge::merge(
        &world.0.forge,
        &source(),
        pull.number,
        &commit,
        MergeMethod::Rebase,
    ))
    .unwrap();
    world.doing_after(HOUR);

    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn a_project_holding_only_protected_files_merges_work_of_a_repo_without_rules() {
    let world = World::with_item("a");
    in_project(&world, "careful", &[approval(Approval::Everything)]);
    block_on(world.0.projects.change_merge_gates(
        &ProjectId::parse("careful").unwrap(),
        approval(Approval::ProtectedFiles),
        &plume("tawny"),
    ))
    .unwrap();
    world.built_by_someone_else();
    world
        .0
        .workspaces
        .change_in_every_commit(&["tools/rules.toml", "Cargo.toml"], None);

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn a_project_that_removed_your_approval_merges_work_even_if_it_holds_everything_elsewhere() {
    let world = World::with_item("a");
    in_project(
        &world,
        "easygoing",
        &[GateChange::Remove(GateKind::YourApproval)],
    );
    world.built_by_someone_else();

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
}

#[test]
fn one_piece_held_for_approval_waits_whatever_its_project_says() {
    let world = World::with_item("a");
    in_project(
        &world,
        "easygoing",
        &[GateChange::Remove(GateKind::YourApproval)],
    );
    world.0.projects.hold_for_approval(&name("a"));
    world.built_by_someone_else();

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    let wait = world.item("a").card.merge_wait.expect("it waits");
    assert_eq!(wait.gate, Some(GateKind::YourApproval));
    assert_eq!(wait.pull_request.as_str(), "https://forge.test/pull/1");
}

#[test]
fn one_piece_held_for_approval_does_not_hold_the_rest_of_its_project() {
    let world = World::with_item("a");
    world.0.projects.hold_for_approval(&name("b"));
    world.built_by_someone_else();

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges().len(), 1);
}

#[test]
fn work_that_no_project_sent_is_held_once_it_is_held_for_approval() {
    let world = World::with_item("a");
    world.0.projects.hold_for_approval(&name("a"));
    world.built_by_someone_else();

    world.verify_with(Verdict::Pass);

    assert_eq!(world.0.forge.merges(), []);
    assert!(is_held_at_your_approval(&world));
}

#[test]
fn work_waiting_for_its_checks_is_held_once_its_project_holds_everything() {
    let world = World::with_item("a");
    let project = in_project(&world, "careful", &[]);
    let commit = world.built_by_someone_else();
    world.0.forge.report_ci(&commit, CiState::Pending);
    world.verify_with(Verdict::Pass);
    assert_eq!(world.0.forge.merges(), []);
    assert!(is_waiting_to_merge(&world, "a"));

    block_on(world.0.projects.change_merge_gates(
        &project,
        approval(Approval::Everything),
        &plume("tawny"),
    ))
    .unwrap();
    world.0.forge.report_ci(&commit, CiState::Passed);
    world.doing_after(HOUR);
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    assert!(is_held_at_your_approval(&world));
}

#[test]
fn work_held_at_everything_merges_by_itself_once_its_project_holds_only_protected_files() {
    let world = World::with_item("a");
    let project = holds_everything(&world, "careful");
    world.built_by_someone_else();
    world.verify_with(Verdict::Pass);
    assert_eq!(world.0.forge.merges(), []);
    assert!(is_held_at_your_approval(&world));

    block_on(world.0.projects.change_merge_gates(
        &project,
        approval(Approval::ProtectedFiles),
        &plume("tawny"),
    ))
    .unwrap();
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges().len(), 1);
    assert_eq!(world.item("a").card.merge_wait, None);
}

#[test]
fn work_held_at_everything_stays_held_when_its_project_goes_back_to_protected_files_it_changes() {
    let world = World::with_item("a");
    let project = holds_everything(&world, "careful");
    world.built_by_someone_else();
    guarded_change(&world);
    world.verify_with(Verdict::Pass);
    assert!(is_held_at_your_approval(&world));

    block_on(world.0.projects.change_merge_gates(
        &project,
        approval(Approval::ProtectedFiles),
        &plume("tawny"),
    ))
    .unwrap();
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    assert!(is_held_at_your_approval(&world));
}

#[test]
fn work_held_at_protected_files_stays_held_while_its_project_holds_everything() {
    let world = World::with_item("a");
    let project = in_project(&world, "careful", &[]);
    world.built_by_someone_else();
    guarded_change(&world);
    world.verify_with(Verdict::Pass);
    assert!(is_held_at_your_approval(&world));

    block_on(world.0.projects.change_merge_gates(
        &project,
        approval(Approval::Everything),
        &plume("tawny"),
    ))
    .unwrap();
    world.doing_after(HOUR);

    assert_eq!(world.0.forge.merges(), []);
    assert!(is_held_at_your_approval(&world));
}
