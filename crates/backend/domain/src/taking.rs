use std::time::Duration;

use plumage_kernel::UnixMillis;

use crate::{Item, ItemState, Task, Term};

impl Item {
    pub fn picked_up_at(&self) -> Option<UnixMillis> {
        match (&self.state, self.first_claimed_at) {
            (_, Some(first)) => Some(first),
            (ItemState::Claimed(claim), None) => Some(claim.claimed_at),
            (ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_), None) => None,
        }
    }

    pub fn worked_until(&self, now: UnixMillis) -> Option<Duration> {
        match &self.state {
            ItemState::Claimed(claim) => match claim.term {
                Term::Leased { expires_at } => self
                    .worked
                    .map(|spent| spent + now.min(expires_at).since(claim.claimed_at)),
                Term::Paused { .. } => self.worked,
            },
            ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_) => self.worked,
        }
    }

    pub fn finished_at(&self) -> Option<UnixMillis> {
        match (&self.state, &self.withdrawn) {
            (ItemState::Done(done), _) => Some(done.at),
            (ItemState::Open, Some(withdrawal)) => Some(withdrawal.at),
            (ItemState::Open | ItemState::Waiting(_) | ItemState::Claimed(_), Some(_) | None) => {
                None
            }
        }
    }

    pub fn took(&self) -> Option<Duration> {
        Some(self.finished_at()?.since(self.picked_up_at()?))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Taking {
    pub started_at: UnixMillis,
    pub total: Duration,
    pub split: Option<Split>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Split {
    pub building: Duration,
    pub checking: Duration,
    pub waiting: Duration,
}

pub fn taking(family: &[&Item], now: UnixMillis) -> Option<Taking> {
    let mut building = Some(Duration::ZERO);
    let mut checking = Some(Duration::ZERO);
    let mut first: Option<UnixMillis> = None;
    let mut last: Option<UnixMillis> = None;
    for item in family {
        let end = item.finished_at().unwrap_or(now);
        last = Some(last.map_or(end, |seen| seen.max(end)));
        let Some(start) = item.picked_up_at() else {
            continue;
        };
        let spent = item.worked_until(now);
        let side = match item.task {
            Task::Work => &mut building,
            Task::Verify(_) => &mut checking,
        };
        *side = side.zip(spent).map(|(total, more)| total + more);
        first = Some(first.map_or(start, |seen| seen.min(start)));
    }
    let (started_at, ended_at) = (first?, last?);
    let total = ended_at.since(started_at);
    let split = building.zip(checking).map(|(building, checking)| Split {
        building,
        checking,
        waiting: total.saturating_sub(building + checking),
    });
    Some(Taking {
        started_at,
        total,
        split,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use std::collections::BTreeSet;

    use plumage_kernel::{
        CheckCommand, ItemName, Outcome, PlumeName, Prose, ReleaseReason, Remark, Title, UnixMillis,
    };

    use super::{Split, taking};
    use crate::{
        Brief, CheckRun, CheckRuns, Completion, Item, ItemState, Lease, Links, PauseLimit, Task,
    };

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
            worked: Some(Duration::from_secs(100)),
            ..done_at(100)
        };
        let checked = Item {
            task: Task::Verify(built.name.clone()),
            first_claimed_at: Some(at(150)),
            worked: Some(Duration::from_secs(50)),
            ..done_at(200)
        };
        let got = taking(&[&built, &checked], at(1_000)).unwrap();
        assert_eq!(got.started_at, at(0));
        assert_eq!(got.total, Duration::from_secs(200));
        assert_eq!(
            got.split,
            Some(Split {
                building: Duration::from_secs(100),
                checking: Duration::from_secs(50),
                waiting: Duration::from_secs(50),
            })
        );
    }

    #[test]
    fn giving_back_and_a_takeover_keep_every_stretch_of_work() {
        let first = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let given_back = first
            .release(&plume("tawny"), at(20), ReleaseReason::GaveUp)
            .unwrap();
        let taken_over = given_back.claim(&plume("snowy"), at(500), LEASE).unwrap();
        let (submitted, result) = taken_over
            .submit(&plume("snowy"), at(510), prose("Done."), None)
            .unwrap();
        let tested = submitted
            .check(&plume("snowy"), at(520), Some(&result), None, passed())
            .unwrap();
        assert!(tested.passed);
        let got = taking(&[&tested.item], at(1_000)).unwrap();
        assert_eq!(got.started_at, at(10));
        assert_eq!(got.total, Duration::from_secs(510));
        assert_eq!(
            got.split,
            Some(Split {
                building: Duration::from_secs(30),
                checking: Duration::ZERO,
                waiting: Duration::from_secs(480),
            })
        );
    }

    #[test]
    fn work_given_back_and_open_counts_as_waiting() {
        let first = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let given_back = first
            .release(&plume("tawny"), at(20), ReleaseReason::GaveUp)
            .unwrap();
        let got = taking(&[&given_back], at(1_000)).unwrap();
        assert_eq!(got.total, Duration::from_secs(990));
        assert_eq!(
            got.split,
            Some(Split {
                building: Duration::from_secs(10),
                checking: Duration::ZERO,
                waiting: Duration::from_secs(980),
            })
        );
    }

    #[test]
    fn a_lapsed_claim_stops_counting_where_it_lapsed() {
        let first = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let got = taking(&[&first], at(1_000)).unwrap();
        assert_eq!(got.split.unwrap().building, Duration::from_secs(60));
        let taken_over = first.claim(&plume("snowy"), at(500), LEASE).unwrap();
        assert_eq!(taken_over.worked, Some(Duration::from_secs(60)));
    }

    #[test]
    fn paused_time_is_waiting_and_resuming_starts_a_new_stretch() {
        let tawny = plume("tawny");
        let first = work().claim(&tawny, at(10), LEASE).unwrap();
        let paused = first.pause(&tawny, at(20), PauseLimit::default()).unwrap();
        let paused_for_long = taking(&[&paused], at(1_000)).unwrap();
        assert_eq!(
            paused_for_long.split.unwrap().building,
            Duration::from_secs(10)
        );
        let resumed = paused.renew(&tawny, at(1_000), LEASE).unwrap();
        let released = resumed
            .release(&tawny, at(1_030), ReleaseReason::GaveUp)
            .unwrap();
        let got = taking(&[&released], at(2_000)).unwrap();
        assert_eq!(
            got.split,
            Some(Split {
                building: Duration::from_secs(40),
                checking: Duration::ZERO,
                waiting: Duration::from_secs(1_950),
            })
        );
    }

    #[test]
    fn withdrawn_work_stops_counting_when_it_was_withdrawn() {
        let first = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let given_back = first
            .release(&plume("tawny"), at(20), ReleaseReason::GaveUp)
            .unwrap();
        let withdrawn = given_back
            .withdraw_item(&plume("ethan"), at(100), &Remark::edited_instead())
            .unwrap();
        let got = taking(&[&withdrawn], at(100_000)).unwrap();
        assert_eq!(got.total, Duration::from_secs(90));
        assert_eq!(got.split.unwrap().waiting, Duration::from_secs(80));
    }

    #[test]
    fn work_finished_before_time_was_kept_has_a_total_and_no_split() {
        let finished = Item {
            first_claimed_at: Some(at(10)),
            worked: None,
            ..done_at(100)
        };
        let got = taking(&[&finished], at(1_000)).unwrap();
        assert_eq!(got.total, Duration::from_secs(90));
        assert_eq!(got.split, None);
    }

    #[test]
    fn a_verification_nobody_picked_up_yet_is_waiting() {
        let built = Item {
            first_claimed_at: Some(at(0)),
            worked: Some(Duration::from_secs(100)),
            ..done_at(100)
        };
        let check = Item {
            task: Task::Verify(built.name.clone()),
            ..work()
        };
        let got = taking(&[&built, &check], at(1_000)).unwrap();
        assert_eq!(got.split.unwrap().waiting, Duration::from_mins(15));
    }

    #[test]
    fn a_family_nobody_picked_up_has_no_time() {
        assert_eq!(taking(&[&work()], at(1_000)), None);
    }

    fn passed() -> CheckRuns {
        CheckRuns::new(vec![CheckRun {
            command: CheckCommand::parse("just check").unwrap(),
            passed: true,
            output: None,
        }])
        .unwrap()
    }

    fn prose(raw: &str) -> Prose {
        Prose::parse(raw).unwrap()
    }

    fn work() -> Item {
        Item::new(
            ItemName::parse("token-rotation").unwrap(),
            Title::parse("Rotate plume tokens daily").unwrap(),
            Task::Work,
            BTreeSet::new(),
            Brief {
                outcome: Some(Outcome::parse("No token lives longer than a day.").unwrap()),
                checks: vec![CheckCommand::parse("just check").unwrap()],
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
