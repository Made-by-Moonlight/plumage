use std::collections::BTreeSet;
use std::time::Duration;

use plumage_kernel::{
    CommitId, ItemKind, ItemName, PlumeName, Prose, ReleaseReason, Tag, Title, UnixMillis,
};

use crate::{Brief, Links, ProgressEntry, ProgressNote, WorkResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    Work,
    Verify(ItemName),
}

impl Task {
    pub fn kind(&self) -> ItemKind {
        match self {
            Task::Work => ItemKind::Work,
            Task::Verify(_) => ItemKind::Verification,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub plume: PlumeName,
    pub claimed_at: UnixMillis,
    pub renewed_at: UnixMillis,
    pub term: Term,
}

impl Claim {
    pub fn lapses_at(&self) -> UnixMillis {
        match self.term {
            Term::Leased { expires_at } => expires_at,
            Term::Paused { until, .. } => until,
        }
    }

    fn is_live(&self, now: UnixMillis) -> bool {
        now < self.lapses_at()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Term {
    Leased {
        expires_at: UnixMillis,
    },
    Paused {
        since: UnixMillis,
        until: UnixMillis,
    },
}

impl Term {
    fn leased(now: UnixMillis, lease: Lease) -> Self {
        Self::Leased {
            expires_at: now.plus(lease.ttl),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub by: PlumeName,
    pub at: UnixMillis,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemState {
    Open,
    Claimed(Claim),
    Done(Completion),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lease {
    pub ttl: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PauseLimit {
    pub most: Duration,
}

impl Default for PauseLimit {
    fn default() -> Self {
        Self {
            most: Duration::from_hours(8),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimLimits {
    pub lease: Lease,
    pub pause: PauseLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: ItemName,
    pub title: Title,
    pub task: Task,
    pub tags: BTreeSet<Tag>,
    pub brief: Brief,
    pub links: Links,
    pub added_at: UnixMillis,
    pub state: ItemState,
    pub given_up_by: BTreeSet<PlumeName>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NewItemError {
    #[error("a work item needs an outcome: one sentence saying what is true once it is done")]
    MissingOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClaimError {
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("this item is done")]
    AlreadyDone,
    #[error("a plume cannot verify work it built")]
    OwnWork,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HoldError {
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed before it was renewed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
}

impl Item {
    pub fn new(
        name: ItemName,
        title: Title,
        task: Task,
        tags: BTreeSet<Tag>,
        brief: Brief,
        links: Links,
        added_at: UnixMillis,
    ) -> Result<Self, NewItemError> {
        match &task {
            Task::Work if brief.outcome.is_none() => return Err(NewItemError::MissingOutcome),
            Task::Work | Task::Verify(_) => {}
        }
        Ok(Self {
            name,
            title,
            task,
            tags,
            brief,
            links,
            added_at,
            state: ItemState::Open,
            given_up_by: BTreeSet::new(),
        })
    }

    pub fn state_at(&self, now: UnixMillis) -> ItemState {
        match &self.state {
            ItemState::Claimed(claim) if !claim.is_live(now) => ItemState::Open,
            ItemState::Open | ItemState::Claimed(_) | ItemState::Done(_) => self.state.clone(),
        }
    }

    pub fn builder(&self) -> Option<&PlumeName> {
        match &self.state {
            ItemState::Open => None,
            ItemState::Claimed(claim) => Some(&claim.plume),
            ItemState::Done(completion) => Some(&completion.by),
        }
    }

    pub fn claim(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        lease: Lease,
        builder_of_verified: Option<&PlumeName>,
    ) -> Result<Item, ClaimError> {
        if builder_of_verified == Some(plume) {
            return Err(ClaimError::OwnWork);
        }
        let claimed_at = match self.state_at(now) {
            ItemState::Open => now,
            ItemState::Claimed(claim) if &claim.plume == plume => claim.claimed_at,
            ItemState::Claimed(claim) => {
                return Err(ClaimError::ClaimedByOther { by: claim.plume });
            }
            ItemState::Done(_) => return Err(ClaimError::AlreadyDone),
        };
        Ok(self.with_state(ItemState::Claimed(Claim {
            plume: plume.clone(),
            claimed_at,
            renewed_at: now,
            term: Term::leased(now, lease),
        })))
    }

    pub fn renew(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        lease: Lease,
    ) -> Result<Item, HoldError> {
        let claim = self.held_by(plume, now)?;
        Ok(self.with_state(ItemState::Claimed(Claim {
            renewed_at: now,
            term: Term::leased(now, lease),
            ..claim.clone()
        })))
    }

    pub fn pause(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        limit: PauseLimit,
    ) -> Result<Item, HoldError> {
        let claim = self.held_by(plume, now)?;
        let term = match claim.term {
            Term::Leased { .. } => Term::Paused {
                since: now,
                until: now.plus(limit.most),
            },
            paused @ Term::Paused { .. } => paused,
        };
        Ok(self.with_state(ItemState::Claimed(Claim {
            term,
            ..claim.clone()
        })))
    }

    pub fn release(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        reason: ReleaseReason,
    ) -> Result<Item, HoldError> {
        self.held_by(plume, now)?;
        let mut released = self.with_state(ItemState::Open);
        if reason.is_giving_up() {
            released.given_up_by.insert(plume.clone());
        }
        Ok(released)
    }

    pub fn complete(&self, plume: &PlumeName, now: UnixMillis) -> Result<Item, HoldError> {
        self.held_by(plume, now)?;
        Ok(self.with_state(ItemState::Done(Completion {
            by: plume.clone(),
            at: now,
        })))
    }

    pub fn log(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        note: ProgressNote,
    ) -> Result<ProgressEntry, HoldError> {
        self.held_by(plume, now)?;
        Ok(ProgressEntry {
            by: plume.clone(),
            at: now,
            note,
        })
    }

    pub fn submit(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        summary: Prose,
        final_commit: Option<CommitId>,
    ) -> Result<WorkResult, HoldError> {
        self.held_by(plume, now)?;
        Ok(WorkResult {
            summary,
            final_commit,
            check_output: None,
        })
    }

    fn held_by(&self, plume: &PlumeName, now: UnixMillis) -> Result<&Claim, HoldError> {
        match &self.state {
            ItemState::Open => Err(HoldError::NotClaimed),
            ItemState::Done(_) => Err(HoldError::AlreadyDone),
            ItemState::Claimed(claim) if &claim.plume != plume => {
                if claim.is_live(now) {
                    Err(HoldError::ClaimedByOther {
                        by: claim.plume.clone(),
                    })
                } else {
                    Err(HoldError::NotClaimed)
                }
            }
            ItemState::Claimed(claim) if !claim.is_live(now) => Err(HoldError::LeaseExpired),
            ItemState::Claimed(claim) => Ok(claim),
        }
    }

    fn with_state(&self, state: ItemState) -> Item {
        Item {
            state,
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::time::Duration;

    use plumage_kernel::{
        ItemKind, ItemName, Outcome, PlumeName, Prose, ReleaseReason, Title, UnixMillis,
    };

    use super::{
        Claim, ClaimError, HoldError, Item, ItemState, Lease, NewItemError, PauseLimit, Task, Term,
    };
    use crate::{Brief, Links, ProgressNote};

    const LEASE: Lease = Lease {
        ttl: Duration::from_secs(60),
    };

    const LIMIT: PauseLimit = PauseLimit {
        most: Duration::from_secs(1_000),
    };

    fn at(secs: i64) -> UnixMillis {
        UnixMillis::new(secs * 1000)
    }

    fn plume(name: &str) -> PlumeName {
        PlumeName::parse(name).unwrap()
    }

    fn new(task: Task, outcome: Option<&str>) -> Result<Item, NewItemError> {
        Item::new(
            ItemName::parse("token-rotation").unwrap(),
            Title::parse("Rotate plume tokens daily").unwrap(),
            task,
            BTreeSet::new(),
            Brief {
                outcome: outcome.map(|raw| Outcome::parse(raw).unwrap()),
                ..Brief::default()
            },
            Links::default(),
            at(0),
        )
    }

    fn work() -> Item {
        new(Task::Work, Some("No token lives longer than a day.")).unwrap()
    }

    #[test]
    fn work_needs_an_outcome_but_a_verification_has_its_works() {
        assert_eq!(new(Task::Work, None), Err(NewItemError::MissingOutcome));
        assert!(new(Task::Verify(ItemName::parse("x").unwrap()), None).is_ok());
    }

    #[test]
    fn only_the_holder_logs_progress() {
        let note = ProgressNote {
            done: Prose::parse("Wrote the rotation job.").unwrap(),
            learned: None,
            left: None,
            branch: None,
            commit: None,
        };
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        let entry = claimed.log(&plume("tawny"), at(20), note.clone()).unwrap();
        assert_eq!((entry.by, entry.at), (plume("tawny"), at(20)));
        assert_eq!(entry.note, note);
        assert_eq!(
            claimed.log(&plume("snowy"), at(20), note.clone()),
            Err(HoldError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(
            claimed.log(&plume("tawny"), at(70), note),
            Err(HoldError::LeaseExpired)
        );
    }

    #[test]
    fn only_the_holder_submits_and_the_claim_stays() {
        let summary = Prose::parse("Tokens now rotate.").unwrap();
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        let result = claimed
            .submit(&plume("tawny"), at(20), summary.clone(), None)
            .unwrap();
        assert_eq!(
            (result.summary, result.check_output),
            (summary.clone(), None)
        );
        assert_eq!(
            claimed.submit(&plume("snowy"), at(20), summary.clone(), None),
            Err(HoldError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(
            work().submit(&plume("tawny"), at(20), summary, None),
            Err(HoldError::NotClaimed)
        );
    }

    #[test]
    fn task_kind_follows_the_task() {
        assert_eq!(Task::Work.kind(), ItemKind::Work);
        assert_eq!(
            Task::Verify(ItemName::parse("x").unwrap()).kind(),
            ItemKind::Verification
        );
    }

    #[test]
    fn claiming_an_open_item_starts_a_lease() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        let ItemState::Claimed(claim) = claimed.state else {
            panic!("expected a claim, got {:?}", claimed.state);
        };
        assert_eq!(claim.plume, plume("tawny"));
        assert_eq!(claim.claimed_at, at(10));
        assert_eq!(claim.term, Term::Leased { expires_at: at(70) });
    }

    #[test]
    fn a_live_claim_blocks_other_plumes() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        assert_eq!(
            claimed.claim(&plume("snowy"), at(69), LEASE, None),
            Err(ClaimError::ClaimedByOther { by: plume("tawny") })
        );
    }

    #[test]
    fn reclaiming_your_own_item_keeps_when_it_was_claimed() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();
        let again = claimed.claim(&plume("tawny"), at(30), LEASE, None).unwrap();

        let ItemState::Claimed(claim) = again.state else {
            panic!("expected a claim");
        };
        assert_eq!(claim.claimed_at, at(10));
        assert_eq!(claim.lapses_at(), at(90));
    }

    #[test]
    fn an_expired_claim_reads_as_open_and_can_be_taken() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        assert_eq!(claimed.state_at(at(70)), ItemState::Open);
        assert!(claimed.claim(&plume("snowy"), at(70), LEASE, None).is_ok());
    }

    #[test]
    fn done_items_cannot_be_claimed() {
        let done = work()
            .claim(&plume("tawny"), at(10), LEASE, None)
            .unwrap()
            .complete(&plume("tawny"), at(20))
            .unwrap();

        assert_eq!(
            done.claim(&plume("snowy"), at(30), LEASE, None),
            Err(ClaimError::AlreadyDone)
        );
        assert_eq!(done.builder(), Some(&plume("tawny")));
    }

    #[test]
    fn nobody_verifies_their_own_work() {
        assert_eq!(
            work().claim(&plume("tawny"), at(10), LEASE, Some(&plume("tawny"))),
            Err(ClaimError::OwnWork)
        );
        assert!(
            work()
                .claim(&plume("snowy"), at(10), LEASE, Some(&plume("tawny")))
                .is_ok()
        );
    }

    #[test]
    fn renewing_extends_the_lease() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();
        let renewed = claimed.renew(&plume("tawny"), at(50), LEASE).unwrap();

        assert_eq!(renewed.builder(), Some(&plume("tawny")));
        assert_eq!(renewed.state_at(at(100)), renewed.state);
    }

    #[test]
    fn renewing_after_the_lease_lapsed_fails() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        assert_eq!(
            claimed.renew(&plume("tawny"), at(70), LEASE),
            Err(HoldError::LeaseExpired)
        );
    }

    fn paused_at_20() -> Item {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();
        claimed.pause(&plume("tawny"), at(20), LIMIT).unwrap()
    }

    fn claim_on(item: &Item) -> &Claim {
        let ItemState::Claimed(claim) = &item.state else {
            panic!("expected a claim, got {:?}", item.state);
        };
        claim
    }

    #[test]
    fn a_pause_lasts_eight_hours_unless_set() {
        assert_eq!(PauseLimit::default().most, Duration::from_hours(8));
    }

    #[test]
    fn a_paused_claim_outlives_its_lease_but_not_the_limit() {
        let paused = paused_at_20();

        let claim = claim_on(&paused);
        assert_eq!(
            claim.term,
            Term::Paused {
                since: at(20),
                until: at(1_020)
            }
        );
        assert_eq!((claim.claimed_at, claim.renewed_at), (at(10), at(10)));
        assert_eq!(paused.state_at(at(1_019)), paused.state);
        assert_eq!(
            paused.claim(&plume("snowy"), at(1_019), LEASE, None),
            Err(ClaimError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(paused.state_at(at(1_020)), ItemState::Open);
        assert!(
            paused
                .claim(&plume("snowy"), at(1_020), LEASE, None)
                .is_ok()
        );
        assert_eq!(
            paused.renew(&plume("tawny"), at(1_020), LEASE),
            Err(HoldError::LeaseExpired)
        );
    }

    #[test]
    fn pausing_again_does_not_extend_the_limit() {
        let paused = paused_at_20();
        assert_eq!(
            paused.pause(&plume("tawny"), at(900), LIMIT),
            Ok(paused.clone())
        );
        assert_eq!(
            paused.pause(&plume("tawny"), at(1_020), LIMIT),
            Err(HoldError::LeaseExpired)
        );
    }

    #[test]
    fn renewing_or_claiming_again_ends_the_pause() {
        let leased = Term::Leased {
            expires_at: at(560),
        };
        let renewed = paused_at_20().renew(&plume("tawny"), at(500), LEASE);
        assert_eq!(claim_on(&renewed.unwrap()).term, leased);
        let again = paused_at_20().claim(&plume("tawny"), at(500), LEASE, None);
        assert_eq!(claim_on(&again.unwrap()).term, leased);
    }

    #[test]
    fn only_the_holder_pauses_a_live_claim() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();
        assert_eq!(
            claimed.pause(&plume("snowy"), at(20), LIMIT),
            Err(HoldError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(
            claimed.pause(&plume("tawny"), at(70), LIMIT),
            Err(HoldError::LeaseExpired)
        );
        assert_eq!(
            work().pause(&plume("tawny"), at(1), LIMIT),
            Err(HoldError::NotClaimed)
        );
    }

    #[test]
    fn a_paused_item_can_be_released_with_the_reason_in_its_log() {
        let paused = paused_at_20();
        let note = ProgressNote {
            done: Prose::parse("Paused for too long.").unwrap(),
            learned: None,
            left: None,
            branch: None,
            commit: None,
        };
        assert!(paused.log(&plume("tawny"), at(1_000), note).is_ok());
        let released = paused.release(&plume("tawny"), at(1_000), ReleaseReason::PausedTooLong);
        assert_eq!(released, Ok(work()));
    }

    #[test]
    fn holding_needs_a_claim() {
        assert_eq!(
            work().renew(&plume("tawny"), at(1), LEASE),
            Err(HoldError::NotClaimed)
        );
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();
        assert_eq!(
            claimed.complete(&plume("snowy"), at(20)),
            Err(HoldError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(
            claimed.release(&plume("snowy"), at(80), ReleaseReason::GaveUp),
            Err(HoldError::NotClaimed)
        );
    }

    #[test]
    fn done_items_cannot_be_held() {
        let done = work()
            .claim(&plume("tawny"), at(10), LEASE, None)
            .unwrap()
            .complete(&plume("tawny"), at(20))
            .unwrap();

        assert_eq!(
            done.release(&plume("tawny"), at(21), ReleaseReason::GaveUp),
            Err(HoldError::AlreadyDone)
        );
    }

    #[test]
    fn releasing_reopens_the_item() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE, None).unwrap();

        for reason in [
            ReleaseReason::WorkspaceFailed,
            ReleaseReason::Split,
            ReleaseReason::AskedQuestion,
            ReleaseReason::PausedTooLong,
        ] {
            assert_eq!(claimed.release(&plume("tawny"), at(20), reason), Ok(work()));
        }
    }

    #[test]
    fn giving_up_is_remembered_for_each_plume() {
        let mut item = work();
        for who in ["tawny", "snowy", "tawny"] {
            let claimed = item.claim(&plume(who), at(10), LEASE, None).unwrap();
            item = claimed
                .release(&plume(who), at(20), ReleaseReason::GaveUp)
                .unwrap();
        }

        assert_eq!(item.state, ItemState::Open);
        assert_eq!(item.given_up_by, [plume("snowy"), plume("tawny")].into());
    }
}
