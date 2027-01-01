use std::cell::RefCell;

use plumage_client_app::{Allowance, OpenPullRequestError, Pace, PlumeRecords as _, PullState};
use plumage_kernel::{BranchName, CommitId, Line, MergeWait, Remark, UnixMillis, Withdrawal};

use super::*;

const WAITING: usize = 20;
const OLD: usize = 300;

fn branch(raw: &str) -> BranchName {
    BranchName::for_item(&name(raw))
}

fn waiting(at: usize) -> String {
    format!("waiting-{at}")
}

fn old(at: usize) -> String {
    format!("old-{at}")
}

impl World {
    fn with_plumes(count: usize) -> Self {
        let world = Self::new();
        for at in 1..count {
            world.knows(&format!("plume-{at}"));
        }
        world
    }

    fn done_elsewhere(&self, raw: &str) {
        self.add(raw);
        block_on(self.0.board.claim(&name(raw), &plume("barn"))).unwrap();
        self.0.board.finish(&name(raw));
        let commit = CommitId::parse(&format!("{:0>40x}", self.0.forge.pulls().len() + 1)).unwrap();
        self.0.forge.push(&branch(raw), &commit);
        self.0.forge.open_pull(&branch(raw));
    }

    fn waits_for_a_person(&self, raw: &str) {
        self.done_elsewhere(raw);
        self.0.board.change_card(&name(raw), |card| {
            card.merge_wait = Some(MergeWait {
                why: Line::parse("it changes guarded files").unwrap(),
                pull_request: Line::parse("https://forge.test/pull/1").unwrap(),
                gate: None,
            });
        });
    }

    fn withdrawn_for_a_closed_pull(&self, raw: &str) {
        self.done_elsewhere(raw);
        self.0.forge.close_pull(&branch(raw));
        let at = self.0.clock.now();
        self.0.board.change_card(&name(raw), |card| {
            card.withdrawn = Some(Withdrawal {
                by: plume("barn"),
                at,
                reason: Remark::pull_request_closed(),
            });
        });
    }

    fn busy_as_plumage_is_after_months(plumes: usize) -> Self {
        let world = Self::with_plumes(plumes);
        for at in 0..WAITING {
            world.waits_for_a_person(&waiting(at));
        }
        for at in 0..OLD {
            world.withdrawn_for_a_closed_pull(&old(at));
        }
        world
    }

    fn looks(&self) -> Vec<String> {
        let asked = self.0.forge.asked();
        asked
            .into_iter()
            .filter(|(what, _)| *what == "look")
            .map(|(_, about)| about)
            .collect()
    }

    fn requests_in(&self, span: Duration) -> (usize, Vec<String>) {
        let before = self.0.forge.asked().len();
        let looks_before = self.looks().len();
        self.doing_after(span);
        let asked = self.0.forge.asked().len() - before;
        (asked, self.looks().split_off(looks_before))
    }

    fn advice_midway(&self, span: Duration) -> Vec<String> {
        let seen = RefCell::new(Vec::new());
        self.during(span, |roost| *seen.borrow_mut() = roost.status().advice);
        seen.into_inner()
    }

    fn allowance_left(&self, remaining: u32, resets_in: Duration) {
        self.0.forge.leave_allowance(Allowance {
            remaining,
            limit: 5000,
            resets_at: self.0.clock.now().plus(resets_in),
        });
    }
}

fn asks_about_old_ones(looks: &[String]) -> bool {
    looks
        .iter()
        .any(|about| about.split(' ').any(|one| one.starts_with("plumage/old-")))
}

#[test]
fn a_round_costs_the_same_few_requests_with_three_and_with_ten_plumes() {
    let three = World::busy_as_plumage_is_after_months(3);
    let ten = World::busy_as_plumage_is_after_months(10);

    let (first_three, _) = three.requests_in(HOUR);
    let (first_ten, _) = ten.requests_in(HOUR);
    let (idle_three, looks_three) = three.requests_in(HOUR);
    let (idle_ten, looks_ten) = ten.requests_in(HOUR);

    assert_eq!(first_three, first_ten);
    assert_eq!(idle_three, idle_ten);
    let rounds = HOUR.as_secs() / Pace::default().pull_poll.as_secs();
    assert!(
        idle_three <= usize::try_from(rounds).unwrap() + 1,
        "{idle_three} requests in an idle hour"
    );
    assert!(
        looks_three
            .iter()
            .all(|about| about.split(' ').count() <= WAITING)
    );
    assert_eq!(looks_three.len(), idle_three);
    assert_eq!(looks_ten.len(), idle_ten);
}

#[test]
fn a_restart_does_not_ask_about_pull_requests_that_settled_before() {
    let world = World::busy_as_plumage_is_after_months(3);
    let (_, first) = world.requests_in(MINUTE);
    assert!(asks_about_old_ones(&first), "{first:?}");
    let settled = world.0.records.settled_pulls().unwrap();
    assert_eq!(settled.len(), OLD);
    assert!(settled.iter().all(|pull| pull.state == PullState::Closed));

    let (_, after_restart) = world.requests_in(HOUR);

    assert!(!asks_about_old_ones(&after_restart), "{after_restart:?}");
    assert!(
        after_restart
            .iter()
            .all(|about| about.split(' ').count() == WAITING),
        "{after_restart:?}"
    );
}

#[test]
fn one_batch_asks_about_at_most_fifty_branches() {
    let world = World::busy_as_plumage_is_after_months(1);

    let (_, looks) = world.requests_in(MINUTE);

    assert!(
        looks.len() >= (WAITING + OLD).div_ceil(50),
        "{}",
        looks.len()
    );
    assert!(looks.iter().all(|about| about.split(' ').count() <= 50));
}

#[test]
fn an_old_pull_request_reopened_after_a_restart_is_still_noticed() {
    let world = World::busy_as_plumage_is_after_months(3);
    world.requests_in(MINUTE);
    assert!(world.item(&old(7)).card.withdrawn.is_some());

    world.0.forge.reopen_pull(&branch(&old(7)));
    let (_, looks) = world.requests_in(HOUR);

    let card = world.item(&old(7)).card;
    assert_eq!(card.withdrawn, None);
    assert!(card.merge_wait.is_some());
    assert!(!asks_about_old_ones(&looks[..1]), "{looks:?}");
}

#[test]
fn a_pull_request_merged_or_closed_while_it_waits_is_acted_on_by_one_watch() {
    let world = World::with_plumes(3);
    world.waits_for_a_person("merged");
    world.waits_for_a_person("closed");
    world.0.forge.merge_pull(
        &branch("merged"),
        &CommitId::parse(&"c".repeat(40)).unwrap(),
    );
    world.0.forge.close_pull(&branch("closed"));

    world.doing_after(HOUR);

    assert_eq!(world.item("merged").card.merge_wait, None);
    assert_eq!(world.item("merged").card.withdrawn, None);
    let closed = world.item("closed").card;
    assert_eq!(closed.merge_wait, None);
    assert_eq!(
        closed.withdrawn.map(|withdrawal| withdrawal.reason),
        Some(Remark::pull_request_closed())
    );
}

#[test]
fn below_thirty_percent_of_the_allowance_pull_requests_are_looked_at_less_often() {
    let world = World::busy_as_plumage_is_after_months(3);
    world.requests_in(MINUTE);
    let (usual, _) = world.requests_in(HOUR);
    world.allowance_left(1000, HOUR * 2);

    let (slowed, _) = world.requests_in(HOUR);

    assert!(
        slowed * 3 < usual,
        "{slowed} with little left, {usual} before"
    );
    let advice = world.advice_midway(HOUR);
    assert!(
        advice
            .iter()
            .any(|line| line.contains("GitHub's hourly allowance of requests is low (20% left)")),
        "{advice:?}"
    );
}

#[test]
fn below_ten_percent_of_the_allowance_nothing_is_asked_until_the_reset_and_it_says_so() {
    let world = World::busy_as_plumage_is_after_months(3);
    world.requests_in(MINUTE);
    world.allowance_left(300, HOUR * 2);

    let (first_hour, _) = world.requests_in(HOUR);
    let advice = world.advice_midway(HOUR / 2);

    assert!(first_hour <= 1, "{first_hour} requests while waiting");
    let waits = advice
        .iter()
        .find(|line| line.contains("Plumage waits for GitHub"))
        .unwrap_or_else(|| panic!("{advice:?}"));
    assert!(waits.contains("6% left"), "{waits}");
    assert!(waits.contains("resets in"), "{waits}");
    assert!(
        waits.contains("nothing is wrong with the login or the remote"),
        "{waits}"
    );
    assert!(
        !advice.iter().any(|line| line == REMOTE_CUT_OFF),
        "{advice:?}"
    );

    world.allowance_left(5000, HOUR);
    let (after_reset, _) = world.requests_in(HOUR);
    assert!(after_reset > 10, "{after_reset} requests after the reset");
}

#[test]
fn a_look_refused_for_the_allowance_waits_without_blaming_the_login_or_the_remote() {
    let world = World::busy_as_plumage_is_after_months(1);
    world
        .0
        .forge
        .fail_next_look(OpenPullRequestError::OutOfAllowance(
            "API rate limit exceeded".to_owned(),
        ));

    let advice = world.advice_midway(MINUTE * 2);

    assert!(
        advice
            .iter()
            .any(|line| line.contains("Plumage waits for GitHub")),
        "{advice:?}"
    );
    assert!(
        !advice.iter().any(|line| line == REMOTE_CUT_OFF),
        "{advice:?}"
    );
    let status = world.doing_after(MINUTE);
    assert!(
        !format!("{:?}", status.doing).contains("remote"),
        "{status:?}"
    );
}

#[test]
fn what_is_left_of_the_allowance_is_said_as_a_part() {
    let now = UnixMillis::new(0);
    let low = Allowance {
        remaining: 1499,
        limit: 5000,
        resets_at: now,
    };
    assert!(low.below(30));
    assert!(!low.below(29));
    assert_eq!(low.percent_left(), 29);
}
