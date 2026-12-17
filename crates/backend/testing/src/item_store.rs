use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use plumage_backend_app::{
    Change, Detail, InsertError, ItemStore, ItemStoreError, Revision, Stored, TakeError,
    UpdateError,
};
use plumage_backend_domain::{Item, ItemState, ProgressEntry, Question, WorkResult};
use plumage_kernel::{Fault, ItemName, PlumeName, QuestionId, UnixMillis};

use crate::InjectedFault;

#[derive(Debug, Clone)]
struct Entry {
    revision: Revision,
    item: Item,
    progress: Vec<ProgressEntry>,
    result: Option<WorkResult>,
    questions: Vec<Question>,
}

impl Entry {
    fn stored(&self) -> Stored {
        Stored {
            item: self.item.clone(),
            revision: self.revision,
        }
    }

    fn detail(&self) -> Detail {
        Detail {
            item: self.item.clone(),
            progress: self.progress.clone(),
            result: self.result.clone(),
            questions: self.questions.clone(),
        }
    }
}

#[derive(Debug, Default)]
pub struct InMemoryItemStore {
    items: Mutex<BTreeMap<ItemName, Entry>>,
    unavailable: AtomicBool,
    stale_updates: AtomicUsize,
}

impl InMemoryItemStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_unavailable(&self, unavailable: bool) {
        self.unavailable.store(unavailable, Ordering::SeqCst);
    }

    pub fn lose_next_updates(&self, count: usize) {
        self.stale_updates.store(count, Ordering::SeqCst);
    }

    fn items(&self) -> MutexGuard<'_, BTreeMap<ItemName, Entry>> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn fault(&self) -> Option<Fault> {
        self.unavailable
            .load(Ordering::SeqCst)
            .then(|| Fault::new(InjectedFault))
    }

    fn take_stale(&self) -> bool {
        self.stale_updates
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok()
    }
}

impl InMemoryItemStore {
    fn get_now(&self, name: &ItemName) -> Result<Option<Stored>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        Ok(self.items().get(name).map(Entry::stored))
    }

    fn detail_now(&self, name: &ItemName) -> Result<Option<Detail>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        Ok(self.items().get(name).map(Entry::detail))
    }

    fn list_now(&self) -> Result<Vec<Stored>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        Ok(self.items().values().map(Entry::stored).collect())
    }

    fn questions_now(&self) -> Result<Vec<Question>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        let items = self.items();
        let questions = items.values().flat_map(|entry| entry.questions.clone());
        Ok(questions.collect())
    }

    fn latest_questions(&self, most_answered: usize) -> Result<Vec<Question>, ItemStoreError> {
        let (mut open, mut answered): (Vec<_>, Vec<_>) = self
            .questions_now()?
            .into_iter()
            .partition(|question| question.answer.is_none());
        open.sort_by(|a, b| (a.asked_at, &a.id).cmp(&(b.asked_at, &b.id)));
        answered.sort_by_key(|question| {
            let answered_at = question.answer.as_ref().map(|answer| answer.at);
            (Reverse(answered_at), question.asked_at, question.id.clone())
        });
        answered.truncate(most_answered);
        open.append(&mut answered);
        Ok(open)
    }

    fn insert_now(&self, item: &Item) -> Result<(), InsertError> {
        if let Some(fault) = self.fault() {
            return Err(InsertError::Unavailable(fault));
        }
        let mut items = self.items();
        if items.contains_key(&item.name) {
            return Err(InsertError::AlreadyExists);
        }
        items.insert(
            item.name.clone(),
            Entry {
                revision: Revision::FIRST,
                item: item.clone(),
                progress: Vec::new(),
                result: None,
                questions: Vec::new(),
            },
        );
        Ok(())
    }

    fn apply_now(&self, changes: &[Change]) -> Result<(), UpdateError> {
        if let Some(fault) = self.fault() {
            return Err(UpdateError::Unavailable(fault));
        }
        if self.take_stale() {
            return Err(UpdateError::Stale);
        }
        let mut items = self.items();
        let mut written = items.clone();
        for change in changes {
            let before = written.remove(&change.item.name);
            if before.as_ref().map(|entry| entry.revision) != change.expected {
                return Err(UpdateError::Stale);
            }
            let (progress, result, mut questions) = before.map_or_else(Default::default, |entry| {
                (entry.progress, entry.result, entry.questions)
            });
            if let Some(question) = &change.question {
                questions.retain(|known| known.id != question.id);
                questions.push(question.clone());
            }
            let revision = change.expected.map_or(Revision::FIRST, Revision::next);
            written.insert(
                change.item.name.clone(),
                Entry {
                    revision,
                    item: change.item.clone(),
                    progress: progress
                        .into_iter()
                        .chain(change.progress.clone())
                        .collect(),
                    result: change.result.clone().or(result),
                    questions,
                },
            );
        }
        *items = written;
        Ok(())
    }

    fn take_now(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        expected: Revision,
    ) -> Result<(), TakeError> {
        if let Some(fault) = self.fault() {
            return Err(TakeError::Unavailable(fault));
        }
        if self.take_stale() {
            return Err(TakeError::Stale);
        }
        let mut items = self.items();
        let holding = items.values().any(|entry| {
            matches!(entry.item.state_at(now), ItemState::Claimed(claim) if &claim.plume == plume)
        });
        if holding {
            return Err(TakeError::AlreadyHolding);
        }
        match items.get_mut(&item.name) {
            Some(entry) if entry.revision == expected => {
                entry.item = item.clone();
                entry.revision = expected.next();
                Ok(())
            }
            Some(_) | None => Err(TakeError::Stale),
        }
    }
}

impl ItemStore for InMemoryItemStore {
    fn get(&self, name: &ItemName) -> impl Future<Output = Result<Option<Stored>, ItemStoreError>> {
        ready(self.get_now(name))
    }

    fn detail(
        &self,
        name: &ItemName,
    ) -> impl Future<Output = Result<Option<Detail>, ItemStoreError>> {
        ready(self.detail_now(name))
    }

    fn list(&self) -> impl Future<Output = Result<Vec<Stored>, ItemStoreError>> {
        ready(self.list_now())
    }

    fn question(
        &self,
        id: &QuestionId,
    ) -> impl Future<Output = Result<Option<Question>, ItemStoreError>> {
        let questions = self.questions_now();
        ready(questions.map(|all| all.into_iter().find(|question| &question.id == id)))
    }

    fn questions(
        &self,
        most_answered: usize,
    ) -> impl Future<Output = Result<Vec<Question>, ItemStoreError>> {
        ready(self.latest_questions(most_answered))
    }

    fn insert(&self, item: &Item) -> impl Future<Output = Result<(), InsertError>> {
        ready(self.insert_now(item))
    }

    fn update(
        &self,
        item: &Item,
        expected: Revision,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        ready(self.apply_now(&[Change::to(item.clone(), Some(expected))]))
    }

    fn take(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        expected: Revision,
    ) -> impl Future<Output = Result<(), TakeError>> {
        ready(self.take_now(item, plume, now, expected))
    }

    fn apply(&self, changes: &[Change]) -> impl Future<Output = Result<(), UpdateError>> {
        ready(self.apply_now(changes))
    }
}
