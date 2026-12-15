use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use plumage_backend_app::{InsertError, ItemStore, ItemStoreError, Revision, Stored, UpdateError};
use plumage_backend_domain::Item;
use plumage_kernel::{Fault, ItemName};

use crate::InjectedFault;

#[derive(Debug, Default)]
pub struct InMemoryItemStore {
    items: Mutex<BTreeMap<ItemName, Stored>>,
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

    fn items(&self) -> MutexGuard<'_, BTreeMap<ItemName, Stored>> {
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
        Ok(self.items().get(name).cloned())
    }

    fn list_now(&self) -> Result<Vec<Stored>, ItemStoreError> {
        if let Some(fault) = self.fault() {
            return Err(ItemStoreError::Unavailable(fault));
        }
        Ok(self.items().values().cloned().collect())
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
            Stored {
                item: item.clone(),
                revision: Revision::FIRST,
            },
        );
        Ok(())
    }

    fn update_now(&self, item: &Item, expected: Revision) -> Result<(), UpdateError> {
        if let Some(fault) = self.fault() {
            return Err(UpdateError::Unavailable(fault));
        }
        if self.take_stale() {
            return Err(UpdateError::Stale);
        }
        let mut items = self.items();
        match items.get_mut(&item.name) {
            Some(stored) if stored.revision == expected => {
                *stored = Stored {
                    item: item.clone(),
                    revision: expected.next(),
                };
                Ok(())
            }
            Some(_) | None => Err(UpdateError::Stale),
        }
    }
}

impl ItemStore for InMemoryItemStore {
    fn get(&self, name: &ItemName) -> impl Future<Output = Result<Option<Stored>, ItemStoreError>> {
        ready(self.get_now(name))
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
        ready(self.update_now(item, expected))
    }
}
