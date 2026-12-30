use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use plumage_kernel::{
    Craft, ItemKind, ItemLevel, ItemName, Line, MergeWait, Phase, PlumeName, QuestionId,
    ReleaseReason, Suspension, Tag, Title, UnixMillis, Verdict,
};

use crate::{Brief, Links, ProgressEntry, ProgressNote, Question, StatusReport};
use plumage_kernel::Withdrawal;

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
    pub failed_tries: u32,
    pub craft: Option<Craft>,
}

impl Claim {
    pub fn lapses_at(&self) -> UnixMillis {
        match self.term {
            Term::Leased { expires_at } => expires_at,
            Term::Paused { until, .. } => until,
        }
    }

    pub fn keeps_from_other_work(&self) -> bool {
        match self.term {
            Term::Leased { .. } => true,
            Term::Paused { for_checks, .. } => !for_checks,
        }
    }

    fn resumed_at(&self, now: UnixMillis) -> UnixMillis {
        match self.term {
            Term::Leased { .. } => self.claimed_at,
            Term::Paused { .. } => now,
        }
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
        for_checks: bool,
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
    pub verdict: Option<Verdict>,
    pub craft: Option<Craft>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemState {
    Open,
    Waiting(Box<Question>),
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

pub const GIVE_UPS_THAT_NEED_A_PERSON: usize = 2;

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
    pub level: ItemLevel,
    pub priority: bool,
    pub tags: BTreeSet<Tag>,
    pub brief: Brief,
    pub links: Links,
    pub added_at: UnixMillis,
    pub state: ItemState,
    pub given_up_by: BTreeMap<PlumeName, UnixMillis>,
    pub held_back_by: BTreeMap<PlumeName, UnixMillis>,
    pub built_by: BTreeSet<PlumeName>,
    pub needs_person: bool,
    pub to_explain: Option<Box<Question>>,
    pub withdrawn: Option<Withdrawal>,
    pub claimed_before: bool,
    pub listing: Listing,
    pub first_claimed_at: Option<UnixMillis>,
    pub worked: Option<Duration>,
    pub merge_wait: Option<Box<MergeWait>>,
    pub suspended: Option<Suspension>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    Listed,
    Removed,
}

impl Listing {
    pub fn as_str(self) -> &'static str {
        match self {
            Listing::Listed => "listed",
            Listing::Removed => "removed",
        }
    }

    pub fn parse(text: &str) -> Option<Listing> {
        match text {
            "listed" => Some(Listing::Listed),
            "removed" => Some(Listing::Removed),
            _ => None,
        }
    }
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
    #[error("this item waits for a person to allow it")]
    NeedsPerson,
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("{by} withdrew this item")]
    Withdrawn { by: PlumeName },
    #[error("its project was suspended by {by}")]
    Suspended { by: PlumeName },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MergeWaitError {
    #[error("only work that is done can wait to be merged")]
    NotDoneWork,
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
            level: ItemLevel::Standard,
            priority: false,
            tags,
            brief,
            links,
            added_at,
            state: ItemState::Open,
            given_up_by: BTreeMap::new(),
            held_back_by: BTreeMap::new(),
            built_by: BTreeSet::new(),
            needs_person: false,
            to_explain: None,
            withdrawn: None,
            claimed_before: false,
            listing: Listing::Listed,
            first_claimed_at: None,
            worked: Some(Duration::ZERO),
            merge_wait: None,
            suspended: None,
        })
    }

    #[must_use]
    pub fn at_level(self, level: ItemLevel) -> Self {
        Self { level, ..self }
    }

    #[must_use]
    pub fn at_priority(self, priority: bool) -> Self {
        Self { priority, ..self }
    }

    pub fn state_at(&self, now: UnixMillis) -> ItemState {
        match &self.state {
            ItemState::Claimed(claim) if self.is_live(claim, now) => {
                ItemState::Claimed(self.as_of(claim, now))
            }
            ItemState::Claimed(_) => ItemState::Open,
            ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_) => self.state.clone(),
        }
    }

    pub fn failed_tries(&self) -> u32 {
        match &self.state {
            ItemState::Claimed(claim) => claim.failed_tries,
            ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_) => 0,
        }
    }

    #[must_use]
    pub fn allowed(&self) -> Item {
        Item {
            needs_person: false,
            given_up_by: BTreeMap::new(),
            held_back_by: BTreeMap::new(),
            ..self.clone()
        }
    }

    pub fn waiting_to_merge(&self, wait: MergeWait) -> Result<Item, MergeWaitError> {
        match (&self.task, &self.state) {
            (Task::Work, ItemState::Done(_)) => Ok(Item {
                merge_wait: Some(Box::new(wait)),
                withdrawn: None,
                listing: Listing::Listed,
                ..self.clone()
            }),
            (Task::Work, ItemState::Open | ItemState::Waiting(_) | ItemState::Claimed(_))
            | (Task::Verify(_), _) => Err(MergeWaitError::NotDoneWork),
        }
    }

    #[must_use]
    pub fn merge_settled(&self) -> Item {
        Item {
            merge_wait: None,
            ..self.clone()
        }
    }

    pub fn is_allowed(&self) -> bool {
        !self.needs_person && self.given_up_by.is_empty() && self.held_back_by.is_empty()
    }

    pub fn claim(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        lease: Lease,
    ) -> Result<Item, ClaimError> {
        if let Some(withdrawal) = &self.withdrawn {
            return Err(ClaimError::Withdrawn {
                by: withdrawal.by.clone(),
            });
        }
        let failed_tries = match &self.state {
            ItemState::Claimed(claim) if &claim.plume == plume => claim.failed_tries,
            ItemState::Open
            | ItemState::Waiting(_)
            | ItemState::Claimed(_)
            | ItemState::Done(_) => 0,
        };
        let continues = matches!(&self.state, ItemState::Claimed(claim) if &claim.plume == plume && self.is_live(claim, now));
        let claimed_at = match self.state_at(now) {
            ItemState::Open if let Some(suspension) = &self.suspended => {
                return Err(ClaimError::Suspended {
                    by: suspension.by.clone(),
                });
            }
            ItemState::Open if self.needs_person => return Err(ClaimError::NeedsPerson),
            ItemState::Open => now,
            ItemState::Waiting(question) => {
                return Err(ClaimError::AwaitsAnswer {
                    question: question.id,
                });
            }
            ItemState::Claimed(claim) if &claim.plume == plume => claim.resumed_at(now),
            ItemState::Claimed(claim) => {
                return Err(ClaimError::ClaimedByOther { by: claim.plume });
            }
            ItemState::Done(_) => return Err(ClaimError::AlreadyDone),
        };
        Ok(Item {
            claimed_before: true,
            listing: Listing::Listed,
            first_claimed_at: self.picked_up_at().or(Some(now)),
            ..self
                .settled(now, continues)
                .with_state(ItemState::Claimed(Claim {
                    plume: plume.clone(),
                    claimed_at,
                    renewed_at: now,
                    term: Term::leased(now, lease),
                    failed_tries,
                    craft: None,
                }))
        })
    }

    #[must_use]
    pub fn crafted_with(&self, craft: Option<&Craft>) -> Item {
        match &self.state {
            ItemState::Claimed(claim) => self.with_state(ItemState::Claimed(Claim {
                craft: craft.cloned(),
                ..claim.clone()
            })),
            ItemState::Open | ItemState::Waiting(_) | ItemState::Done(_) => self.clone(),
        }
    }

    pub fn renew(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        lease: Lease,
    ) -> Result<Item, HoldError> {
        let claim = self.held_by(plume, now)?;
        Ok(self.with_state(ItemState::Claimed(Claim {
            claimed_at: claim.resumed_at(now),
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
        self.set_down(plume, now, limit, false)
    }

    pub fn await_checks(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        limit: PauseLimit,
    ) -> Result<Item, HoldError> {
        self.set_down(plume, now, limit, true)
    }

    fn set_down(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        limit: PauseLimit,
        for_checks: bool,
    ) -> Result<Item, HoldError> {
        let claim = self.held_by(plume, now)?;
        let term = match claim.term {
            Term::Leased { .. } => Term::Paused {
                since: now,
                until: now.plus(limit.most),
                for_checks,
            },
            Term::Paused { since, until, .. } => Term::Paused {
                since,
                until,
                for_checks,
            },
        };
        Ok(self.stopped(now).with_state(ItemState::Claimed(Claim {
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
        let mut released = self.stopped(now).with_state(ItemState::Open);
        if reason.is_giving_up() {
            released.given_up_by.insert(plume.clone(), now);
            released.needs_person |= released.given_up_by.len() >= GIVE_UPS_THAT_NEED_A_PERSON;
        }
        if reason.is_holding_back() {
            released.held_back_by.insert(plume.clone(), now);
        }
        Ok(released)
    }

    pub fn log(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        note: ProgressNote,
    ) -> Result<(Item, ProgressEntry), HoldError> {
        self.held_by(plume, now)?;
        let item = if note.names_work() {
            self.worked_on_by(plume)
        } else {
            self.clone()
        };
        let entry = ProgressEntry {
            by: plume.clone(),
            at: now,
            note,
        };
        Ok((item, entry))
    }

    pub fn report_status(
        &self,
        plume: &PlumeName,
        now: UnixMillis,
        phase: Phase,
        line: Line,
        issue: Option<Line>,
    ) -> Result<StatusReport, HoldError> {
        self.held_by(plume, now)?;
        Ok(StatusReport {
            by: plume.clone(),
            at: now,
            phase,
            line,
            issue,
        })
    }

    pub(crate) fn worked_on_by(&self, plume: &PlumeName) -> Item {
        let mut item = self.clone();
        item.built_by.insert(plume.clone());
        item
    }

    pub(crate) fn held_by(&self, plume: &PlumeName, now: UnixMillis) -> Result<&Claim, HoldError> {
        match &self.state {
            ItemState::Open | ItemState::Waiting(_) => Err(HoldError::NotClaimed),
            ItemState::Done(_) => Err(HoldError::AlreadyDone),
            ItemState::Claimed(claim) if &claim.plume != plume => {
                if self.is_live(claim, now) {
                    Err(HoldError::ClaimedByOther {
                        by: claim.plume.clone(),
                    })
                } else {
                    Err(HoldError::NotClaimed)
                }
            }
            ItemState::Claimed(claim) if !self.is_live(claim, now) => Err(HoldError::LeaseExpired),
            ItemState::Claimed(claim) => Ok(claim),
        }
    }

    fn settled(&self, now: UnixMillis, continues: bool) -> Item {
        if continues {
            self.clone()
        } else {
            self.stopped(now)
        }
    }

    pub(crate) fn stopped(&self, now: UnixMillis) -> Item {
        Item {
            worked: self.worked_until(now),
            ..self.clone()
        }
    }

    pub(crate) fn with_state(&self, state: ItemState) -> Item {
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
        BranchName, ItemKind, ItemName, Line, MergeWait, Outcome, Phase, PlumeName, Prose,
        ReleaseReason, Title, UnixMillis,
    };

    use super::{
        Claim, ClaimError, Completion, HoldError, Item, ItemState, Lease, Listing, MergeWaitError,
        NewItemError, PauseLimit, Task, Term,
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
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();

        let (_, entry) = claimed.log(&plume("tawny"), at(20), note.clone()).unwrap();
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
    fn only_the_holder_reports_status_and_the_item_stays_as_it_was() {
        let say = |item: &Item, who: &str, now| {
            item.report_status(
                &plume(who),
                at(now),
                Phase::Building,
                Line::parse("Writing the job.").unwrap(),
                None,
            )
        };
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let report = say(&claimed, "tawny", 20).unwrap();
        assert_eq!((report.by, report.at), (plume("tawny"), at(20)));
        assert_eq!(say(&work(), "tawny", 20), Err(HoldError::NotClaimed));
        assert_eq!(
            say(&claimed, "snowy", 20),
            Err(HoldError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(say(&claimed, "tawny", 70), Err(HoldError::LeaseExpired));
    }

    #[test]
    fn whoever_saved_work_on_an_item_stays_on_record() {
        let note = |branch: Option<&str>| ProgressNote {
            done: Prose::parse("Half of it.").unwrap(),
            learned: None,
            left: None,
            branch: branch.map(|raw| BranchName::parse(raw).unwrap()),
            commit: None,
        };
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let (only_words, _) = claimed.log(&plume("tawny"), at(11), note(None)).unwrap();
        assert_eq!(only_words, claimed);

        let (saved, _) = claimed
            .log(&plume("tawny"), at(11), note(Some("plumage-saved/x")))
            .unwrap();
        let released = saved
            .release(&plume("tawny"), at(12), ReleaseReason::PausedTooLong)
            .unwrap();
        let next = released.claim(&plume("snowy"), at(13), LEASE).unwrap();
        assert_eq!(next.built_by, [plume("tawny")].into());
    }

    #[test]
    fn an_item_that_needs_a_person_is_claimed_only_once_allowed() {
        let flagged = Item {
            needs_person: true,
            ..work()
        };
        let claim = |item: &Item| item.claim(&plume("tawny"), at(10), LEASE);
        assert_eq!(claim(&flagged), Err(ClaimError::NeedsPerson));
        assert_eq!(claim(&flagged.allowed()), claim(&work()));
    }

    #[test]
    fn the_second_distinct_plume_to_give_up_an_item_flags_it_for_a_person() {
        let give_up = |item: &Item, who: &str| {
            let claimed = item.claim(&plume(who), at(10), LEASE).unwrap();
            claimed
                .release(&plume(who), at(20), ReleaseReason::GaveUp)
                .unwrap()
        };
        let once = give_up(&work(), "tawny");
        assert!(!once.needs_person);
        let again = give_up(&once, "tawny");
        assert!(!again.needs_person);
        let twice = give_up(&once, "snowy");
        assert!(twice.needs_person);
        assert_eq!(
            twice.claim(&plume("barn"), at(30), LEASE),
            Err(ClaimError::NeedsPerson)
        );
        assert!(twice.allowed().given_up_by.is_empty());
        assert!(!twice.allowed().needs_person);
    }

    fn done() -> Item {
        work().with_state(ItemState::Done(Completion {
            craft: None,
            by: plume("tawny"),
            at: at(20),
            verdict: None,
        }))
    }

    fn merge_wait() -> MergeWait {
        MergeWait {
            why: Line::parse("it changes guarded files").unwrap(),
            pull_request: Line::parse("https://example.test/pull/7").unwrap(),
            gate: None,
        }
    }

    #[test]
    fn done_work_waits_to_be_merged_until_the_merge_is_settled() {
        let waiting = done().waiting_to_merge(merge_wait()).unwrap();

        assert_eq!(waiting.merge_wait, Some(Box::new(merge_wait())));
        assert_eq!(waiting.merge_settled().merge_wait, None);
    }

    #[test]
    fn only_done_work_waits_to_be_merged() {
        assert_eq!(
            work().waiting_to_merge(merge_wait()),
            Err(MergeWaitError::NotDoneWork)
        );
        let verification = Item {
            task: Task::Verify(ItemName::parse("x").unwrap()),
            ..done()
        };
        assert_eq!(
            verification.waiting_to_merge(merge_wait()),
            Err(MergeWaitError::NotDoneWork)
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
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();

        let ItemState::Claimed(claim) = claimed.state else {
            panic!("expected a claim, got {:?}", claimed.state);
        };
        assert_eq!(claim.plume, plume("tawny"));
        assert_eq!(claim.claimed_at, at(10));
        assert_eq!(claim.term, Term::Leased { expires_at: at(70) });
    }

    #[test]
    fn a_live_claim_blocks_other_plumes() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();

        assert_eq!(
            claimed.claim(&plume("snowy"), at(69), LEASE),
            Err(ClaimError::ClaimedByOther { by: plume("tawny") })
        );
    }

    #[test]
    fn reclaiming_your_own_item_keeps_when_it_was_claimed() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let again = claimed.claim(&plume("tawny"), at(30), LEASE).unwrap();

        let ItemState::Claimed(claim) = again.state else {
            panic!("expected a claim");
        };
        assert_eq!(claim.claimed_at, at(10));
        assert_eq!(claim.lapses_at(), at(90));
    }

    #[test]
    fn an_expired_claim_reads_as_open_and_can_be_taken() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();

        assert_eq!(claimed.state_at(at(70)), ItemState::Open);
        assert!(claimed.claim(&plume("snowy"), at(70), LEASE).is_ok());
    }

    #[test]
    fn done_items_cannot_be_claimed() {
        assert_eq!(
            done().claim(&plume("snowy"), at(30), LEASE),
            Err(ClaimError::AlreadyDone)
        );
    }

    #[test]
    fn renewing_extends_the_lease() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        let renewed = claimed.renew(&plume("tawny"), at(50), LEASE).unwrap();

        assert_eq!(renewed.state_at(at(100)), renewed.state);
    }

    #[test]
    fn renewing_after_the_lease_lapsed_fails() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();

        assert_eq!(
            claimed.renew(&plume("tawny"), at(70), LEASE),
            Err(HoldError::LeaseExpired)
        );
    }

    fn paused_at_20() -> Item {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        claimed.pause(&plume("tawny"), at(20), LIMIT).unwrap()
    }

    fn claim_on(item: &Item) -> &Claim {
        let ItemState::Claimed(claim) = &item.state else {
            panic!("expected a claim, got {:?}", item.state);
        };
        claim
    }

    #[test]
    fn work_that_waits_for_its_checks_keeps_its_plume_from_nothing_until_it_is_renewed() {
        let tawny = plume("tawny");
        let paused = paused_at_20();
        assert!(claim_on(&paused).keeps_from_other_work());
        let waiting = paused.await_checks(&tawny, at(30), LIMIT).unwrap();
        assert_eq!(
            claim_on(&waiting).term,
            Term::Paused {
                since: at(20),
                until: at(1_020),
                for_checks: true,
            }
        );
        assert!(!claim_on(&waiting).keeps_from_other_work());
        let renewed = waiting.renew(&tawny, at(40), LEASE).unwrap();
        assert!(claim_on(&renewed).keeps_from_other_work());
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
                until: at(1_020),
                for_checks: false,
            }
        );
        assert_eq!((claim.claimed_at, claim.renewed_at), (at(10), at(10)));
        assert_eq!(paused.state_at(at(1_019)), paused.state);
        assert_eq!(
            paused.claim(&plume("snowy"), at(1_019), LEASE),
            Err(ClaimError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(paused.state_at(at(1_020)), ItemState::Open);
        assert!(paused.claim(&plume("snowy"), at(1_020), LEASE).is_ok());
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
        let again = paused_at_20().claim(&plume("tawny"), at(500), LEASE);
        assert_eq!(claim_on(&again.unwrap()).term, leased);
    }

    #[test]
    fn only_the_holder_pauses_a_live_claim() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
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
        assert_eq!(released, Ok(claimed_once(10)));
    }

    #[test]
    fn holding_needs_a_claim() {
        assert_eq!(
            work().renew(&plume("tawny"), at(1), LEASE),
            Err(HoldError::NotClaimed)
        );
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();
        assert_eq!(
            claimed.renew(&plume("snowy"), at(20), LEASE),
            Err(HoldError::ClaimedByOther { by: plume("tawny") })
        );
        assert_eq!(
            claimed.release(&plume("snowy"), at(80), ReleaseReason::GaveUp),
            Err(HoldError::NotClaimed)
        );
    }

    #[test]
    fn done_items_cannot_be_held() {
        assert_eq!(
            done().release(&plume("tawny"), at(21), ReleaseReason::GaveUp),
            Err(HoldError::AlreadyDone)
        );
    }

    fn claimed_once(worked_secs: u64) -> Item {
        Item {
            claimed_before: true,
            listing: Listing::Listed,
            first_claimed_at: Some(at(10)),
            worked: Some(Duration::from_secs(worked_secs)),
            ..work()
        }
    }

    #[test]
    fn releasing_reopens_the_item() {
        let claimed = work().claim(&plume("tawny"), at(10), LEASE).unwrap();

        for reason in [
            ReleaseReason::WorkspaceFailed,
            ReleaseReason::Split,
            ReleaseReason::AskedQuestion,
            ReleaseReason::PausedTooLong,
            ReleaseReason::PlumeRemoved,
        ] {
            assert_eq!(
                claimed.release(&plume("tawny"), at(20), reason),
                Ok(claimed_once(10))
            );
        }
    }

    #[test]
    fn giving_up_is_remembered_for_each_plume() {
        let mut item = work();
        for who in ["tawny", "snowy", "tawny"] {
            let unflagged = Item {
                needs_person: false,
                ..item
            };
            let claimed = unflagged.claim(&plume(who), at(10), LEASE).unwrap();
            item = claimed
                .release(&plume(who), at(20), ReleaseReason::GaveUp)
                .unwrap();
        }

        assert_eq!(item.state, ItemState::Open);
        assert_eq!(
            item.given_up_by,
            [(plume("snowy"), at(20)), (plume("tawny"), at(20))].into()
        );
    }

    #[test]
    fn holding_back_is_remembered_but_never_flags_the_item_for_a_person() {
        let mut item = work();
        for who in ["tawny", "snowy", "barn"] {
            let claimed = item.claim(&plume(who), at(10), LEASE).unwrap();
            item = claimed
                .release(&plume(who), at(20), ReleaseReason::Overlapping)
                .unwrap();
        }

        assert!(!item.needs_person);
        assert!(item.given_up_by.is_empty());
        assert_eq!(
            item.held_back_by,
            [
                (plume("barn"), at(20)),
                (plume("snowy"), at(20)),
                (plume("tawny"), at(20)),
            ]
            .into()
        );
        assert!(!item.is_allowed());
        assert!(item.allowed().held_back_by.is_empty());
        assert!(item.allowed().is_allowed());
    }
}
