use std::time::Duration;

use plumage_kernel::UnixMillis;

use crate::{Item, ItemState, Task};

impl Item {
    pub fn picked_up_at(&self) -> Option<UnixMillis> {
        match (&self.state, self.first_claimed_at) {
            (_, Some(first)) => Some(first),
            (ItemState::Claimed(claim), None) => Some(claim.claimed_at),
            (ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_), None) => None,
        }
    }

    pub fn finished_at(&self) -> Option<UnixMillis> {
        match &self.state {
            ItemState::Done(done) => Some(done.at),
            ItemState::Open | ItemState::Waiting(_) | ItemState::Claimed(_) => None,
        }
    }

    pub fn took(&self) -> Option<Duration> {
        Some(self.finished_at()?.since(self.picked_up_at()?))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taking {
    pub started_at: UnixMillis,
    pub building: Duration,
    pub checking: Duration,
    pub waiting: Duration,
}

impl Taking {
    pub fn total(&self) -> Duration {
        self.building + self.checking + self.waiting
    }
}

pub fn taking(family: &[&Item], now: UnixMillis) -> Option<Taking> {
    let mut building = Duration::ZERO;
    let mut checking = Duration::ZERO;
    let mut first: Option<UnixMillis> = None;
    let mut last: Option<UnixMillis> = None;
    for item in family {
        let Some(start) = item.picked_up_at() else {
            continue;
        };
        let end = item.finished_at().unwrap_or(now);
        let spent = end.since(start);
        match item.task {
            Task::Work => building += spent,
            Task::Verify(_) => checking += spent,
        }
        first = Some(first.map_or(start, |seen| seen.min(start)));
        last = Some(last.map_or(end, |seen| seen.max(end)));
    }
    let (started_at, ended_at) = (first?, last?);
    let waiting = ended_at
        .since(started_at)
        .saturating_sub(building + checking);
    Some(Taking {
        started_at,
        building,
        checking,
        waiting,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use std::collections::BTreeSet;

    use plumage_kernel::{ItemName, Outcome, PlumeName, ReleaseReason, Title, UnixMillis};

    use super::taking;
    use crate::{Brief, Completion, Item, ItemState, Lease, Links, Task};

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1_000)
    }

    fn plume(name: &str) -> PlumeName {
        PlumeName::parse(name).expect("valid")
    }

    #[test]
    fn giving_back_and_a_takeover_keep_the_first_pickup() {
        let first = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let given_back = first
            .release(&plume("tawny"), at(20), ReleaseReason::GaveUp)
            .unwrap();
        let taken_over = given_back.claim(&plume("snowy"), at(500), LEASE).unwrap();
        assert_eq!(given_back.picked_up_at(), Some(at(10)));
        assert_eq!(taken_over.picked_up_at(), Some(at(10)));
        assert_eq!(taken_over.first_claimed_at, Some(at(10)));
    }

    #[test]
    fn work_finished_before_pickups_were_kept_has_no_time() {
        let finished = done();
        assert_eq!(finished.first_claimed_at, None);
        assert_eq!(finished.took(), None);
    }

    #[test]
    fn finished_work_took_from_its_first_pickup() {
        let finished = Item {
            first_claimed_at: Some(at(10)),
            ..done()
        };
        let end = finished.finished_at().unwrap();
        assert_eq!(finished.took(), Some(end.since(at(10))));
    }

    #[test]
    fn the_family_splits_into_building_checking_and_waiting() {
        let built = Item {
            first_claimed_at: Some(at(0)),
            ..done_at(100)
        };
        let checked = Item {
            task: Task::Verify(built.name.clone()),
            first_claimed_at: Some(at(150)),
            ..done_at(200)
        };
        let got = taking(&[&built, &checked], at(1_000)).unwrap();
        assert_eq!(got.started_at, at(0));
        assert_eq!(got.building, Duration::from_secs(100));
        assert_eq!(got.checking, Duration::from_secs(50));
        assert_eq!(got.waiting, Duration::from_secs(50));
        assert_eq!(got.total(), Duration::from_secs(200));
    }

    #[test]
    fn a_family_nobody_picked_up_has_no_time() {
        assert_eq!(taking(&[&work()], at(1_000)), None);
    }

    fn work() -> Item {
        Item::new(
            ItemName::parse("token-rotation").unwrap(),
            Title::parse("Rotate plume tokens daily").unwrap(),
            Task::Work,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                ..Brief::default()
            },
            Links::default(),
            at(0),
        )
        .unwrap()
    }

    fn done_at(secs: i64) -> Item {
        Item {
            state: ItemState::Done(Completion {
                by: plume("tawny"),
                at: at(secs),
                verdict: None,
                craft: None,
            }),
            ..work()
        }
    }

    fn done() -> Item {
        done_at(20)
    }
}
