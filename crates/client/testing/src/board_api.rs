use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    Assignee, BoardApi, BoardApiError, CheckReport, ClaimAction, Clock as _, Draft, Judgement,
    ProgressNote, Snapshot, Submission,
};
use plumage_client_domain::{
    Card, CardState, CheckRun, Checked, ItemDetail, Pausing, ProgressEntry, WorkResult,
};
use plumage_kernel::{
    CommitId, Fault, ItemKind, ItemName, PlumeName, ReleaseReason, UnixMillis, Verdict,
};

use crate::{FakeClock, InjectedFault};

pub const PAUSE_LIMIT: Duration = Duration::from_hours(8);

fn claimed(plume: &PlumeName, now: UnixMillis) -> CardState {
    CardState::Claimed {
        plume: plume.clone(),
        renewed_at: now,
        paused: None,
        failed_tries: 0,
    }
}

fn done(plume: &PlumeName, now: UnixMillis, verdict: Option<Verdict>) -> CardState {
    CardState::Done {
        plume: plume.clone(),
        at: now,
        verdict,
    }
}

fn paused(now: UnixMillis, state: &CardState) -> CardState {
    match state {
        CardState::Claimed {
            plume,
            renewed_at,
            paused: None,
            failed_tries,
        } => CardState::Claimed {
            plume: plume.clone(),
            renewed_at: *renewed_at,
            failed_tries: *failed_tries,
            paused: Some(Pausing {
                since: now,
                until: now.plus(PAUSE_LIMIT),
            }),
        },
        CardState::Claimed { .. } | CardState::Open | CardState::Done { .. } => state.clone(),
    }
}

#[derive(Debug, Default)]
struct State {
    clock: FakeClock,
    lease: Option<Duration>,
    submissions: usize,
    given_up: Vec<(ItemName, PlumeName)>,
    items: Vec<ItemDetail>,
    planned: VecDeque<Option<BoardApiError>>,
    calls: Vec<&'static str>,
    offline: bool,
    takes: Duration,
}

impl State {
    fn has_lapsed(&self, card: &Card) -> bool {
        match (&card.state, self.lease) {
            (
                CardState::Claimed {
                    paused: Some(pausing),
                    ..
                },
                Some(_),
            ) => pausing.until <= self.clock.now(),
            (CardState::Claimed { renewed_at, .. }, Some(lease)) => {
                renewed_at.plus(lease) <= self.clock.now()
            }
            (CardState::Claimed { .. } | CardState::Open | CardState::Done { .. }, _) => false,
        }
    }

    fn as_seen(&self, card: &Card) -> Card {
        let mut card = card.clone();
        if self.has_lapsed(&card) {
            card.state = CardState::Open;
        }
        card
    }

    fn check_hold(&self, name: &ItemName, plume: &PlumeName) -> Result<(), BoardApiError> {
        let item = self.items.iter().find(|item| &item.card.name == name);
        let card = &item.ok_or(BoardApiError::NotFound)?.card;
        match &card.state {
            CardState::Claimed { plume: by, .. } if by == plume => {
                if self.has_lapsed(card) {
                    Err(BoardApiError::LeaseExpired)
                } else {
                    Ok(())
                }
            }
            CardState::Claimed { plume: by, .. } if !self.has_lapsed(card) => {
                Err(BoardApiError::ClaimedByOther { by: by.clone() })
            }
            CardState::Claimed { .. } | CardState::Open => Err(BoardApiError::NotClaimed),
            CardState::Done { .. } => Err(BoardApiError::ItemDone),
        }
    }

    fn called(&mut self, call: &'static str) -> Result<(), BoardApiError> {
        self.calls.push(call);
        if self.offline {
            return Err(BoardApiError::Unreachable(Fault::new(InjectedFault)));
        }
        match self.planned.pop_front().flatten() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct FakeBoardApi(Arc<Mutex<State>>);

impl FakeBoardApi {
    pub fn new(now: UnixMillis) -> Self {
        let state = State {
            clock: FakeClock::at(now),
            ..State::default()
        };
        Self(Arc::new(Mutex::new(state)))
    }

    pub fn leasing(clock: &FakeClock, lease: Duration) -> Self {
        let state = State {
            clock: clock.clone(),
            lease: Some(lease),
            ..State::default()
        };
        Self(Arc::new(Mutex::new(state)))
    }

    pub fn finish(&self, name: &ItemName) {
        let mut state = self.state();
        let now = state.clock.now();
        for item in &mut state.items {
            if &item.card.name == name
                && let CardState::Claimed { plume, .. } = &item.card.state
            {
                item.card.state = done(plume, now, None);
            }
        }
    }

    pub fn submissions(&self) -> usize {
        self.state().submissions
    }

    pub fn is_lapsed(&self, name: &ItemName) -> bool {
        let state = self.state();
        state
            .items
            .iter()
            .any(|item| &item.card.name == name && state.has_lapsed(&item.card))
    }

    pub fn fail_next(&self, error: BoardApiError) {
        self.state().planned.push_back(Some(error));
    }

    pub fn fail_after(&self, calls: usize, error: BoardApiError) {
        let mut state = self.state();
        state.planned.extend((0..calls).map(|_| None));
        state.planned.push_back(Some(error));
    }

    pub fn go_offline(&self, offline: bool) {
        self.state().offline = offline;
    }

    pub fn answer_after(&self, delay: Duration) {
        self.state().takes = delay;
    }

    async fn answering(&self) {
        let (clock, delay) = {
            let state = self.state();
            (state.clock.clone(), state.takes)
        };
        if !delay.is_zero() {
            clock.sleep(delay).await;
        }
    }

    pub fn recover(&self) {
        self.state().planned.clear();
    }

    pub fn calls(&self) -> Vec<&'static str> {
        self.state().calls.clone()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot_now(&self) -> Result<Snapshot, BoardApiError> {
        let mut state = self.state();
        state.called("snapshot")?;
        Ok(Snapshot {
            now: state.clock.now(),
            cards: state
                .items
                .iter()
                .map(|item| state.as_seen(&item.card))
                .collect(),
        })
    }

    fn detail_now(&self, name: &ItemName) -> Result<ItemDetail, BoardApiError> {
        let mut state = self.state();
        state.called("detail")?;
        let now = state.clock.now();
        state
            .items
            .iter()
            .find(|item| &item.card.name == name)
            .map(|item| ItemDetail {
                now,
                card: state.as_seen(&item.card),
                ..item.clone()
            })
            .ok_or(BoardApiError::NotFound)
    }

    fn add_now(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        state.called("add")?;
        if draft.verifies.is_none() && draft.brief.outcome.is_none() {
            return Err(BoardApiError::MissingOutcome);
        }
        if state.items.iter().any(|item| item.card.name == draft.name) {
            return Err(BoardApiError::AlreadyExists);
        }
        let card = Card {
            name: draft.name.clone(),
            title: draft.title.clone(),
            kind: match draft.verifies {
                Some(_) => ItemKind::Verification,
                None => ItemKind::Work,
            },
            verifies: draft.verifies.clone(),
            tags: draft.tags.clone(),
            added_at: state.clock.now(),
            state: CardState::Open,
            needs_person: false,
        };
        let now = state.clock.now();
        state.items.push(ItemDetail {
            now,
            card: card.clone(),
            brief: draft.brief.clone(),
            links: draft.links.clone(),
            progress: Vec::new(),
            result: None,
        });
        Ok(card)
    }

    fn change(
        &self,
        call: &'static str,
        name: &ItemName,
        check: impl FnOnce(&State) -> Result<(), BoardApiError>,
        to: impl FnOnce(UnixMillis, &CardState) -> CardState,
    ) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        state.called(call)?;
        check(&state)?;
        let now = state.clock.now();
        let card = state
            .items
            .iter_mut()
            .map(|item| &mut item.card)
            .find(|card| &card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        card.state = to(now, &card.state);
        Ok(card.clone())
    }

    fn record(
        &self,
        call: &'static str,
        name: &ItemName,
        plume: &PlumeName,
        apply: impl FnOnce(&mut ItemDetail, UnixMillis),
    ) -> Result<(), BoardApiError> {
        let mut state = self.state();
        state.called(call)?;
        state.check_hold(name, plume)?;
        let now = state.clock.now();
        let item = state
            .items
            .iter_mut()
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        apply(item, now);
        Ok(())
    }

    fn claim_now(&self, name: &ItemName, plume: &PlumeName) -> Result<Card, BoardApiError> {
        let free = |state: &State| match state.check_hold(name, plume) {
            Ok(()) | Err(BoardApiError::LeaseExpired | BoardApiError::NotClaimed) => Ok(()),
            Err(error) => Err(error),
        };
        self.change("claim", name, free, |now, _| claimed(plume, now))
    }

    fn assign_item_now(&self, assignee: &Assignee) -> Result<Option<Card>, BoardApiError> {
        let mut state = self.state();
        state.called("assign_item")?;
        let now = state.clock.now();
        let plume = &assignee.plume;
        let seen: Vec<Card> = state
            .items
            .iter()
            .map(|item| state.as_seen(&item.card))
            .collect();
        if let Some(held) = seen
            .iter()
            .find(|card| matches!(&card.state, CardState::Claimed { plume: by, .. } if by == plume))
        {
            return Ok(Some(held.clone()));
        }
        let given_up = state.given_up.clone();
        Ok(state
            .items
            .iter_mut()
            .zip(seen)
            .find(|(item, seen)| {
                seen.state == CardState::Open
                    && item.brief.repo.as_ref() == Some(&assignee.repo)
                    && !given_up.contains(&(seen.name.clone(), plume.clone()))
            })
            .map(|(item, _)| {
                item.card.state = claimed(plume, now);
                item.card.clone()
            }))
    }

    fn act_now(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> Result<Card, BoardApiError> {
        let call = match action {
            ClaimAction::Renew => "renew",
            ClaimAction::Pause => "pause",
            ClaimAction::Release(_) => "release",
        };
        let held = |state: &State| state.check_hold(name, plume);
        let card = self.change(call, name, held, |now, state| match action {
            ClaimAction::Renew => claimed(plume, now),
            ClaimAction::Pause => paused(now, state),
            ClaimAction::Release(_) => CardState::Open,
        })?;
        if action == ClaimAction::Release(ReleaseReason::GaveUp) {
            self.state().given_up.push((name.clone(), plume.clone()));
        }
        Ok(card)
    }
}

impl BoardApi for FakeBoardApi {
    async fn snapshot(&self) -> Result<Snapshot, BoardApiError> {
        self.answering().await;
        self.snapshot_now()
    }

    async fn detail(&self, name: &ItemName) -> Result<ItemDetail, BoardApiError> {
        self.answering().await;
        self.detail_now(name)
    }

    async fn add(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.add_now(draft)
    }

    async fn claim(&self, name: &ItemName, plume: &PlumeName) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.claim_now(name, plume)
    }

    async fn assign_item(&self, assignee: &Assignee) -> Result<Option<Card>, BoardApiError> {
        self.answering().await;
        self.assign_item_now(assignee)
    }

    async fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.act_now(name, plume, action)
    }

    async fn save_progress(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        note: &ProgressNote,
    ) -> Result<(), BoardApiError> {
        self.answering().await;
        self.record("save_progress", name, plume, |item, now| {
            item.progress.push(ProgressEntry {
                plume: plume.clone(),
                at: now,
                done: note.done.clone(),
                learned: note.learned.clone(),
                left: note.left.clone(),
                branch: note.branch.clone(),
                commit: note.commit.clone(),
            });
        })
    }

    async fn submit(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        submission: &Submission,
    ) -> Result<(), BoardApiError> {
        self.answering().await;
        let submitted = self.record("submit", name, plume, |item, _now| {
            item.result = Some(WorkResult {
                summary: submission.summary.clone(),
                final_commit: submission.final_commit.clone(),
                checked: None,
            });
        });
        if submitted.is_ok() {
            self.state().submissions += 1;
        }
        submitted
    }

    async fn judge(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        judgement: &Judgement,
    ) -> Result<Option<ItemName>, BoardApiError> {
        self.answering().await;
        self.record("judge", name, plume, |item, now| {
            item.card.state = done(plume, now, Some(judgement.verdict));
            item.result = Some(WorkResult {
                summary: judgement.reasons.clone(),
                final_commit: judgement.commit.clone(),
                checked: None,
            });
        })?;
        Ok(match judgement.verdict {
            Verdict::Pass => None,
            Verdict::Fail => Some(ItemName::for_rework(name, 1)),
        })
    }

    async fn report_checks(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        _commit: Option<&CommitId>,
        runs: &[CheckRun],
    ) -> Result<CheckReport, BoardApiError> {
        self.answering().await;
        let passed = runs.iter().all(|run| run.passed);
        self.record("report_checks", name, plume, |item, now| {
            if let Some(result) = &mut item.result {
                result.checked = Some(Checked {
                    at: now,
                    runs: runs.to_vec(),
                });
            }
            if passed {
                item.card.state = done(plume, now, None);
            }
        })?;
        Ok(CheckReport {
            passed,
            failed_tries: u32::from(!passed),
            verification: passed.then(|| ItemName::for_verification(name, 1)),
        })
    }

    async fn allow(&self, name: &ItemName) -> Result<Card, BoardApiError> {
        self.answering().await;
        self.change("allow", name, |_| Ok(()), |_, state| state.clone())
    }
}
