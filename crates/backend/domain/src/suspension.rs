use std::collections::BTreeMap;
use std::time::Duration;

use plumage_kernel::{PlumeName, UnixMillis};

use crate::{Claim, Item, ItemState, Term};

impl Claim {
    fn runs_from(&self) -> UnixMillis {
        match self.term {
            Term::Leased { .. } => self.renewed_at,
            Term::Paused { since, .. } => since,
        }
    }

    fn lasting_longer(&self, by: Duration) -> Self {
        let term = match self.term {
            Term::Leased { expires_at } => Term::Leased {
                expires_at: expires_at.plus(by),
            },
            Term::Paused {
                since,
                until,
                for_checks,
            } => Term::Paused {
                for_checks,
                since,
                until: until.plus(by),
            },
        };
        Self {
            term,
            ..self.clone()
        }
    }
}

impl Item {
    pub(crate) fn stood_still(&self, from: UnixMillis, now: UnixMillis) -> Duration {
        self.suspended
            .as_ref()
            .map_or(Duration::ZERO, |suspension| {
                now.since(suspension.at.max(from))
            })
    }

    pub(crate) fn as_of(&self, claim: &Claim, now: UnixMillis) -> Claim {
        let had_lapsed = self
            .suspended
            .as_ref()
            .is_some_and(|suspension| claim.lapses_at() <= suspension.at);
        if had_lapsed {
            claim.clone()
        } else {
            claim.lasting_longer(self.stood_still(claim.runs_from(), now))
        }
    }

    pub(crate) fn is_live(&self, claim: &Claim, now: UnixMillis) -> bool {
        now < self.as_of(claim, now).lapses_at()
    }

    #[must_use]
    pub fn taken_up_again(&self, now: UnixMillis) -> Self {
        let state = match &self.state {
            ItemState::Claimed(claim) => ItemState::Claimed(self.as_of(claim, now)),
            ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_) => self.state.clone(),
        };
        let later = |waits: &BTreeMap<PlumeName, UnixMillis>| {
            waits
                .iter()
                .map(|(plume, at)| (plume.clone(), at.plus(self.stood_still(*at, now))))
                .collect()
        };
        Self {
            state,
            given_up_by: later(&self.given_up_by),
            held_back_by: later(&self.held_back_by),
            suspended: None,
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{ItemName, Outcome, PlumeName, ReleaseReason, Suspension, Title};

    use crate::{Assignee, Backlog, Brief, ClaimError, Lease, Links, PauseLimit, Task};

    use super::{Item, ItemState, Term, UnixMillis};

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };
    const LIMIT: PauseLimit = PauseLimit {
        most: Duration::from_secs(1_000),
    };

    fn at(seconds: i64) -> UnixMillis {
        UnixMillis::new(seconds * 1_000)
    }

    fn plume(raw: &str) -> PlumeName {
        PlumeName::parse(raw).unwrap()
    }

    fn work() -> Item {
        let brief = Brief {
            outcome: Some(Outcome::parse("It sings.").unwrap()),
            repo: Some("nest".parse().unwrap()),
            ..Brief::default()
        };
        Item::new(
            ItemName::parse("song").unwrap(),
            Title::parse("Sing").unwrap(),
            Task::Work,
            BTreeSet::new(),
            brief,
            Links::default(),
            at(0),
        )
        .unwrap()
    }

    fn suspended(item: &Item, seconds: i64) -> Item {
        Item {
            suspended: Some(Suspension {
                by: plume("tawny"),
                at: at(seconds),
                ends_sessions: false,
            }),
            ..item.clone()
        }
    }

    fn offered(item: &Item, now: UnixMillis) -> bool {
        let assignee = Assignee {
            plume: plume("wren"),
            repos: ["nest".parse().unwrap()].into(),
            tags: BTreeSet::new(),
            explains_questions: true,
            craft: None,
        };
        Backlog::new([item], now)
            .offer(item, &assignee, LEASE)
            .is_some()
    }

    #[test]
    fn suspended_work_is_not_taken_until_it_is_taken_up_again() {
        let item = work();
        assert!(offered(&item, at(5)));
        let aside = suspended(&item, 5);
        assert!(!offered(&aside, at(6)));
        assert_eq!(
            aside.claim(&plume("wren"), at(6), LEASE),
            Err(ClaimError::Suspended { by: plume("tawny") })
        );
        assert!(offered(&aside.taken_up_again(at(9)), at(9)));
    }

    #[test]
    fn a_plume_keeps_the_piece_it_is_building_and_can_give_it_back() {
        let wren = plume("wren");
        let held = work().claim(&wren, at(0), LEASE).unwrap();
        let aside = suspended(&held, 5);
        let renewed = aside.renew(&wren, at(50), LEASE).unwrap();
        assert!(matches!(renewed.state_at(at(100)), ItemState::Claimed(_)));
        assert!(aside.claim(&wren, at(50), LEASE).is_ok());
        let back = aside
            .release(&wren, at(51), ReleaseReason::ProjectSuspended)
            .unwrap();
        assert_eq!(back.state_at(at(51)), ItemState::Open);
        assert!(back.given_up_by.is_empty() && back.held_back_by.is_empty());
        assert!(!offered(&back, at(52)));
    }

    #[test]
    fn a_lease_stands_still_and_has_as_long_left_afterwards() {
        let held = work().claim(&plume("wren"), at(0), LEASE).unwrap();
        let aside = suspended(&held, 20);
        let much_later = at(100_000);
        assert!(matches!(aside.state_at(much_later), ItemState::Claimed(_)));
        let again = aside.taken_up_again(much_later);
        assert!(matches!(again.state_at(at(100_039)), ItemState::Claimed(_)));
        assert_eq!(again.state_at(at(100_040)), ItemState::Open);
    }

    #[test]
    fn a_lease_renewed_meanwhile_is_whole_afterwards() {
        let wren = plume("wren");
        let held = work().claim(&wren, at(0), LEASE).unwrap();
        let renewed = suspended(&held, 20).renew(&wren, at(500), LEASE).unwrap();
        let again = renewed.taken_up_again(at(9_000));
        assert!(matches!(again.state_at(at(9_059)), ItemState::Claimed(_)));
        assert_eq!(again.state_at(at(9_060)), ItemState::Open);
    }

    #[test]
    fn a_lease_that_had_lapsed_before_stays_lapsed() {
        let held = work().claim(&plume("wren"), at(0), LEASE).unwrap();
        let aside = suspended(&held, 60);
        assert_eq!(aside.state_at(at(61)), ItemState::Open);
        assert_eq!(
            aside.taken_up_again(at(70)).state_at(at(70)),
            ItemState::Open
        );
    }

    #[test]
    fn a_pause_does_not_reach_its_limit_meanwhile() {
        let wren = plume("wren");
        let held = work().claim(&wren, at(0), LEASE).unwrap();
        let paused = held.pause(&wren, at(10), LIMIT).unwrap();
        let aside = suspended(&paused, 110);
        let ItemState::Claimed(claim) = aside.state_at(at(50_000)) else {
            panic!("the pause ran out");
        };
        assert_eq!(
            claim.term,
            Term::Paused {
                for_checks: false,
                since: at(10),
                until: at(50_900),
            }
        );
        let again = aside.taken_up_again(at(50_000));
        assert!(matches!(again.state_at(at(50_899)), ItemState::Claimed(_)));
        assert_eq!(again.state_at(at(50_900)), ItemState::Open);
    }

    #[test]
    fn a_plume_that_gave_it_up_is_kept_from_it_for_as_long_as_before() {
        let wren = plume("wren");
        let held = work().claim(&wren, at(0), LEASE).unwrap();
        let back = held.release(&wren, at(10), ReleaseReason::GaveUp).unwrap();
        let again = suspended(&back, 610).taken_up_again(at(90_000));
        assert!(!offered(&again, at(92_999)));
        assert!(offered(&again, at(93_000)));
    }
}
