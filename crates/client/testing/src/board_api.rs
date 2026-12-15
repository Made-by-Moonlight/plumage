use std::collections::VecDeque;
use std::future::{Future, ready};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{
    Assignee, BoardApi, BoardApiError, ClaimAction, Draft, ProgressNote, Snapshot, Submission,
};
use plumage_client_domain::{Card, CardState, ItemDetail, ProgressEntry, WorkResult};
use plumage_kernel::{ItemKind, ItemName, PlumeName, UnixMillis};

#[derive(Debug, Default)]
struct State {
    now: i64,
    items: Vec<ItemDetail>,
    planned: VecDeque<Option<BoardApiError>>,
    calls: Vec<&'static str>,
}

impl State {
    fn called(&mut self, call: &'static str) -> Result<(), BoardApiError> {
        self.calls.push(call);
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
        let api = Self::default();
        api.state().now = now.get();
        api
    }

    pub fn fail_next(&self, error: BoardApiError) {
        self.state().planned.push_back(Some(error));
    }

    pub fn fail_after(&self, calls: usize, error: BoardApiError) {
        let mut state = self.state();
        state.planned.extend((0..calls).map(|_| None));
        state.planned.push_back(Some(error));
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
            now: UnixMillis::new(state.now),
            cards: state.items.iter().map(|item| item.card.clone()).collect(),
        })
    }

    fn detail_now(&self, name: &ItemName) -> Result<ItemDetail, BoardApiError> {
        let mut state = self.state();
        state.called("detail")?;
        let now = UnixMillis::new(state.now);
        state
            .items
            .iter()
            .find(|item| &item.card.name == name)
            .map(|item| ItemDetail {
                now,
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
            added_at: UnixMillis::new(state.now),
            state: CardState::Open,
        };
        let now = UnixMillis::new(state.now);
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
        to: impl FnOnce(UnixMillis) -> CardState,
    ) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        state.called(call)?;
        let now = UnixMillis::new(state.now);
        let card = state
            .items
            .iter_mut()
            .map(|item| &mut item.card)
            .find(|card| &card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        card.state = to(now);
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
        let now = UnixMillis::new(state.now);
        let item = state
            .items
            .iter_mut()
            .find(|item| &item.card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        match &item.card.state {
            CardState::Claimed { plume: by, .. } if by == plume => {
                apply(item, now);
                Ok(())
            }
            CardState::Claimed { plume: by, .. } => {
                Err(BoardApiError::ClaimedByOther { by: by.clone() })
            }
            CardState::Open => Err(BoardApiError::NotClaimed),
            CardState::Done { .. } => Err(BoardApiError::ItemDone),
        }
    }

    fn assign_item_now(&self, assignee: &Assignee) -> Result<Option<Card>, BoardApiError> {
        let mut state = self.state();
        state.called("assign_item")?;
        let now = UnixMillis::new(state.now);
        let items = &mut state.items;
        if let Some(held) = items.iter().find(|item| {
            matches!(&item.card.state, CardState::Claimed { plume, .. } if plume == &assignee.plume)
        }) {
            return Ok(Some(held.card.clone()));
        }
        Ok(items
            .iter_mut()
            .find(|item| {
                item.card.state == CardState::Open
                    && item.brief.repo.as_ref() == Some(&assignee.repo)
            })
            .map(|item| {
                item.card.state = CardState::Claimed {
                    plume: assignee.plume.clone(),
                    renewed_at: now,
                };
                item.card.clone()
            }))
    }
}

impl BoardApi for FakeBoardApi {
    fn snapshot(&self) -> impl Future<Output = Result<Snapshot, BoardApiError>> {
        ready(self.snapshot_now())
    }

    fn detail(&self, name: &ItemName) -> impl Future<Output = Result<ItemDetail, BoardApiError>> {
        ready(self.detail_now(name))
    }

    fn add(&self, draft: &Draft) -> impl Future<Output = Result<Card, BoardApiError>> {
        ready(self.add_now(draft))
    }

    fn claim(
        &self,
        name: &ItemName,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<Card, BoardApiError>> {
        ready(self.change("claim", name, |now| CardState::Claimed {
            plume: plume.clone(),
            renewed_at: now,
        }))
    }

    fn assign_item(
        &self,
        assignee: &Assignee,
    ) -> impl Future<Output = Result<Option<Card>, BoardApiError>> {
        ready(self.assign_item_now(assignee))
    }

    fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> impl Future<Output = Result<Card, BoardApiError>> {
        let call = match action {
            ClaimAction::Renew => "renew",
            ClaimAction::Release(_) => "release",
            ClaimAction::Complete => "complete",
        };
        ready(self.change(call, name, |now| match action {
            ClaimAction::Renew => CardState::Claimed {
                plume: plume.clone(),
                renewed_at: now,
            },
            ClaimAction::Release(_) => CardState::Open,
            ClaimAction::Complete => CardState::Done {
                plume: plume.clone(),
                at: now,
            },
        }))
    }

    fn save_progress(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        note: &ProgressNote,
    ) -> impl Future<Output = Result<(), BoardApiError>> {
        ready(self.record("save_progress", name, plume, |item, now| {
            item.progress.push(ProgressEntry {
                plume: plume.clone(),
                at: now,
                done: note.done.clone(),
                learned: note.learned.clone(),
                left: note.left.clone(),
                branch: note.branch.clone(),
                commit: note.commit.clone(),
            });
        }))
    }

    fn submit(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        submission: &Submission,
    ) -> impl Future<Output = Result<(), BoardApiError>> {
        ready(self.record("submit", name, plume, |item, _now| {
            item.result = Some(WorkResult {
                summary: submission.summary.clone(),
                final_commit: submission.final_commit.clone(),
                check_output: None,
            });
        }))
    }
}
