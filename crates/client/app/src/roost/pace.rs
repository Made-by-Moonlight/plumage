use std::path::PathBuf;
use std::time::Duration;

use plumage_kernel::UnixMillis;

/// How often a roost does things, and when it gives up on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pace {
    /// Between looks at a running session.
    pub look: Duration,
    /// Between renewals of a claim. Keep it well below the server's lease.
    pub renew: Duration,
    /// Between summaries of what a working agent is observed doing, sent to the board.
    pub observe: Duration,
    /// Calls to one tool with one title in a row before the agent counts as looping. A looping
    /// agent's claim is no longer renewed.
    pub looping_after: u32,
    /// Failures of one command in a row, with nothing in between that made it pass, before the
    /// agent counts as stuck on it.
    pub failing_after: u32,
    /// Between asking for work, doubling from the first to the second while there is none.
    pub ask: (Duration, Duration),
    /// Between tries after something went wrong, doubling from the first to the second.
    pub retry: (Duration, Duration),
    /// Between looks at the claim of a paused plume.
    pub look_while_paused: Duration,
    /// How long before a pause reaches its limit the work is saved and the item given back, or a
    /// tenth of the limit if that is shorter.
    pub before_pause_ends: Duration,
    /// How long an agent may do nothing at all.
    pub quiet: Duration,
    /// How long an agent may show nothing while a tool call is open, such as a build.
    pub quiet_in_a_tool: Duration,
    /// How long one session may run.
    pub session: Duration,
    /// How long an agent may take to end its turn once its item is behind it.
    pub wind_down: Duration,
    /// How long one check may take.
    pub check: Duration,
    /// Between looks at the checks and mergeability of a pull request that is not ready yet.
    pub pull_poll: Duration,
    /// How long a commit may go without any check reported on it, in a repo that has some, before
    /// none is taken to cover it. The checks that the roost ran itself have passed by then.
    pub checks_appear: Duration,
    /// How long a forge may go on refusing both merge methods before that is taken to be the
    /// repo's setting and not a merge that is not allowed yet.
    pub merge_allowed: Duration,
    /// How long a person who removes a plume waits for that to finish. It goes on afterwards.
    pub removal: Duration,
    /// Sessions in a row that may end without calling `whoami`.
    pub never_asked: u32,
    /// Turns in a row that may end without a new commit or note, each answered by asking the agent
    /// to carry on, before its session is let go with its item still open.
    pub carry_on: u32,
    /// Sessions in a row that may end without submitting or releasing their item.
    pub unfinished: u32,
    /// Submissions of one item whose checks may fail.
    pub failed_checks: u32,
    /// Sessions on one item that may break off because the harness failed. A harness that cannot
    /// work at all fails before its agent asks for the item, which is not counted, so only a
    /// failure that keeps coming back in the middle of the work gets this far.
    pub broken_off: u32,
    /// Items in a row that may be given back after too many such sessions.
    pub given_back: u32,
    /// How long a plume that gave back that many items takes no more before it tries one, first and
    /// at most. The wait doubles with each further item it gives back.
    pub after_giving_back: (Duration, Duration),
    /// How long a harness that did not work is left alone, first and at most. It doubles each time
    /// it fails again.
    pub set_aside: (Duration, Duration),
    /// Sessions in a row that may find their files cannot be made ready.
    pub no_files: u32,
    pub disk: DiskPlan,
}

/// How a roost keeps the disk it works on from filling up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskPlan {
    /// What all workspaces may take together, in bytes. Past it, the build output of the
    /// workspace used longest ago goes first.
    pub workspace_limit: u64,
    /// Where builds share one compiler cache. `None` leaves each build to its own.
    pub compiler_cache: Option<PathBuf>,
    /// Between cleanings that run whether or not a plume is free.
    pub sweep_every: Duration,
    /// No new work starts while less than one of this many parts of the disk is free, after
    /// cleaning.
    pub least_free_part: u64,
}

impl Default for DiskPlan {
    fn default() -> Self {
        Self {
            workspace_limit: 20 * 1024 * 1024 * 1024,
            compiler_cache: None,
            sweep_every: Duration::from_mins(10),
            least_free_part: 10,
        }
    }
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            look: Duration::from_secs(1),
            renew: Duration::from_secs(15),
            observe: Duration::from_secs(5),
            looping_after: 20,
            failing_after: 3,
            ask: (Duration::from_secs(2), Duration::from_secs(30)),
            retry: (Duration::from_secs(5), Duration::from_mins(10)),
            look_while_paused: Duration::from_mins(5),
            before_pause_ends: Duration::from_mins(2),
            quiet: Duration::from_mins(5),
            quiet_in_a_tool: Duration::from_hours(1),
            session: Duration::from_hours(6),
            wind_down: Duration::from_secs(10),
            check: Duration::from_hours(1),
            pull_poll: Duration::from_secs(30),
            checks_appear: Duration::from_mins(10),
            merge_allowed: Duration::from_mins(10),
            removal: Duration::from_secs(15),
            never_asked: 2,
            carry_on: 3,
            unfinished: 3,
            failed_checks: 3,
            broken_off: 10,
            given_back: 2,
            set_aside: (Duration::from_mins(5), Duration::from_hours(1)),
            after_giving_back: (Duration::from_hours(1), Duration::from_hours(24)),
            no_files: 3,
            disk: DiskPlan::default(),
        }
    }
}

impl Pace {
    /// The same pace for a machine held back to a limit: what an agent may take without showing
    /// anything, how long a session or a check may run and how long it may wind down all grow by
    /// `slowdown`, so that slow work is not mistaken for stuck work.
    #[must_use]
    pub fn stretched(&self, slowdown: u32) -> Self {
        Self {
            quiet: self.quiet * slowdown,
            quiet_in_a_tool: self.quiet_in_a_tool * slowdown,
            session: self.session * slowdown,
            wind_down: self.wind_down * slowdown,
            check: self.check * slowdown,
            ..self.clone()
        }
    }
}

#[derive(Debug)]
pub struct Backoff {
    first: Duration,
    most: Duration,
    next: Duration,
}

impl Backoff {
    pub fn new((first, most): (Duration, Duration)) -> Self {
        Self {
            first,
            most,
            next: first,
        }
    }

    pub fn step(&mut self) -> Duration {
        let now = self.next;
        self.next = (now * 2).min(self.most);
        now
    }

    pub fn reset(&mut self) {
        self.next = self.first;
    }
}

/// Measures how long a session has run and how long it has been quiet, leaving out time in which
/// nobody looked because the machine was asleep.
#[derive(Debug)]
pub struct Watch {
    looked: UnixMillis,
    active: UnixMillis,
    most_at_once: Duration,
    pub quiet: Duration,
    pub ran: Duration,
}

impl Watch {
    pub fn start(now: UnixMillis, active: UnixMillis, look: Duration) -> Self {
        Self {
            looked: now,
            active,
            most_at_once: look * 10,
            quiet: Duration::ZERO,
            ran: Duration::ZERO,
        }
    }

    pub fn look(&mut self, now: UnixMillis, active: UnixMillis) {
        let passed = now.since(self.looked).min(self.most_at_once);
        self.looked = now;
        self.ran += passed;
        if active == self.active {
            self.quiet += passed;
        } else {
            self.active = active;
            self.quiet = Duration::ZERO;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use plumage_kernel::UnixMillis;

    use super::{Backoff, Pace, Watch};

    const fn secs(count: u64) -> Duration {
        Duration::from_secs(count)
    }

    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1_000)
    }

    #[test]
    fn a_held_back_machine_is_given_more_time_before_work_counts_as_stuck() {
        let pace = Pace::default();
        let slow = pace.stretched(2);
        assert_eq!(slow.quiet, pace.quiet * 2);
        assert_eq!(slow.quiet_in_a_tool, pace.quiet_in_a_tool * 2);
        assert_eq!(slow.session, pace.session * 2);
        assert_eq!(slow.check, pace.check * 2);
        assert_eq!(slow.look, pace.look);
        assert_eq!(slow.renew, pace.renew);
        assert_eq!(pace.stretched(1), pace);
    }

    #[test]
    fn waits_double_up_to_a_limit_and_start_over() {
        let mut backoff = Backoff::new((secs(5), secs(30)));
        let waits: Vec<_> = (0..5).map(|_| backoff.step()).collect();
        assert_eq!(waits, [5, 10, 20, 30, 30].map(secs));
        backoff.reset();
        assert_eq!(backoff.step(), secs(5));
    }

    #[test]
    fn activity_ends_the_quiet_but_not_the_session() {
        let mut watch = Watch::start(at(0), at(0), secs(1));
        watch.look(at(2), at(0));
        watch.look(at(4), at(0));
        assert_eq!((watch.quiet, watch.ran), (secs(4), secs(4)));
        watch.look(at(5), at(5));
        assert_eq!((watch.quiet, watch.ran), (secs(0), secs(5)));
    }

    #[test]
    fn a_machine_that_slept_is_not_a_quiet_agent() {
        let mut watch = Watch::start(at(0), at(0), secs(1));
        watch.look(at(8 * 3_600), at(0));
        assert_eq!(watch.quiet, secs(10));
        watch.look(at(0), at(0));
        assert_eq!(watch.quiet, secs(10));
    }
}
