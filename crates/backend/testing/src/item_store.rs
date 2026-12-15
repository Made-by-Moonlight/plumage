use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use plumage_backend_app::{
    Detail, InsertError, ItemStore, ItemStoreError, Revision, Stored, TakeError, UpdateError,
};
use plumage_backend_domain::{Item, ItemState, ProgressEntry, WorkResult};
use plumage_kernel::{Fault, ItemName, PlumeName, UnixMillis};

use crate::InjectedFault;

#[derive(Debug)]
struct Entry {
    revision: Revision,
    detail: Detail,
}

impl Entry {
    fn stored(&self) -> Stored {
        Stored {
            item: self.detail.item.clone(),
            revision: self.revision,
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
        Ok(self.items().get(name).map(|entry| entry.detail.clone()))
    }

    fn list_now(&self) -> Result<Vec<Stored>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        Ok(self.items().values().map(Entry::stored).collect())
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
                detail: Detail {
                    item: item.clone(),
                    progress: Vec::new(),
                    result: None,
                },
            },
        );
        Ok(())
    }

    fn change(
        &self,
        name: &ItemName,
        expected: Revision,
        apply: impl FnOnce(&mut Detail),
    ) -> Result<(), UpdateError> {
        if let Some(fault) = self.fault() {
            return Err(UpdateError::Unavailable(fault));
        }
        if self.take_stale() {
            return Err(UpdateError::Stale);
        }
        let mut items = self.items();
        match items.get_mut(name) {
            Some(entry) if entry.revision == expected => {
                apply(&mut entry.detail);
                entry.revision = expected.next();
                Ok(())
            }
            Some(_) | None => Err(UpdateError::Stale),
        }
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
            matches!(entry.detail.item.state_at(now), ItemState::Claimed(claim) if &claim.plume == plume)
        });
        if holding {
            return Err(TakeError::AlreadyHolding);
        }
        match items.get_mut(&item.name) {
            Some(entry) if entry.revision == expected => {
                entry.detail.item = item.clone();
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

    fn insert(&self, item: &Item) -> impl Future<Output = Result<(), InsertError>> {
        ready(self.insert_now(item))
    }

    fn update(
        &self,
        item: &Item,
        expected: Revision,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        ready(self.change(&item.name, expected, |detail| {
            detail.item = item.clone();
        }))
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

    fn append_progress(
        &self,
        name: &ItemName,
        entry: &ProgressEntry,
        expected: Revision,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        ready(self.change(name, expected, |detail| {
            detail.progress.push(entry.clone());
        }))
    }

    fn record_result(
        &self,
        name: &ItemName,
        result: &WorkResult,
        expected: Revision,
    ) -> impl Future<Output = Result<(), UpdateError>> {
        ready(self.change(name, expected, |detail| {
            detail.result = Some(result.clone());
        }))
    }
}
