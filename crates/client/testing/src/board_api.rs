use std::collections::VecDeque;
use std::future::{Future, ready};
use std::sync::{Mutex, MutexGuard, PoisonError};

use plumage_client_app::{BoardApi, BoardApiError, ClaimAction, Draft, Snapshot};
use plumage_client_domain::{Card, CardState};
use plumage_kernel::{ItemKind, ItemName, PlumeName, UnixMillis};

#[derive(Debug, Default)]
struct State {
    now: i64,
    cards: Vec<Card>,
    failures: VecDeque<BoardApiError>,
}

#[derive(Debug, Default)]
pub struct FakeBoardApi(Mutex<State>);

impl FakeBoardApi {
    pub fn new(now: UnixMillis) -> Self {
        let api = Self::default();
        api.state().now = now.get();
        api
    }

    pub fn fail_next(&self, error: BoardApiError) {
        self.state().failures.push_back(error);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn snapshot_now(&self) -> Result<Snapshot, BoardApiError> {
        let mut state = self.state();
        if let Some(error) = state.failures.pop_front() {
            return Err(error);
        }
        Ok(Snapshot {
            now: UnixMillis::new(state.now),
            cards: state.cards.clone(),
        })
    }

    fn add_now(&self, draft: &Draft) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        if let Some(error) = state.failures.pop_front() {
            return Err(error);
        }
        if state.cards.iter().any(|card| card.name == draft.name) {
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
        state.cards.push(card.clone());
        Ok(card)
    }

    fn change(
        &self,
        name: &ItemName,
        to: impl FnOnce(UnixMillis) -> CardState,
    ) -> Result<Card, BoardApiError> {
        let mut state = self.state();
        if let Some(error) = state.failures.pop_front() {
            return Err(error);
        }
        let now = UnixMillis::new(state.now);
        let card = state
            .cards
            .iter_mut()
            .find(|card| &card.name == name)
            .ok_or(BoardApiError::NotFound)?;
        card.state = to(now);
        Ok(card.clone())
    }
}

impl BoardApi for FakeBoardApi {
    fn snapshot(&self) -> impl Future<Output = Result<Snapshot, BoardApiError>> {
        ready(self.snapshot_now())
    }

    fn add(&self, draft: &Draft) -> impl Future<Output = Result<Card, BoardApiError>> {
        ready(self.add_now(draft))
    }

    fn claim(
        &self,
        name: &ItemName,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<Card, BoardApiError>> {
        ready(self.change(name, |now| CardState::Claimed {
            plume: plume.clone(),
            renewed_at: now,
        }))
    }

    fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> impl Future<Output = Result<Card, BoardApiError>> {
        ready(self.change(name, |now| match action {
            ClaimAction::Renew => CardState::Claimed {
                plume: plume.clone(),
                renewed_at: now,
            },
            ClaimAction::Release => CardState::Open,
            ClaimAction::Complete => CardState::Done {
                plume: plume.clone(),
                at: now,
            },
        }))
    }
}
