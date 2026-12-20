use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use plumage_backend_app::{
    Brain, BrainStore, BrainStoreError, Clock, Edit, Freshness, Kept, Overlap, Written,
};
use plumage_backend_domain::{Entry, settle};
use plumage_kernel::{EntryName, Fault, UnixMillis};

use crate::InjectedFault;

#[derive(Debug, Default)]
struct Held {
    entries: BTreeMap<EntryName, Entry>,
    synced_at: Option<UnixMillis>,
}

#[derive(Debug)]
pub struct InMemoryBrainStore<C> {
    clock: C,
    held: Mutex<Held>,
    unreachable: AtomicBool,
}

impl<C: Clock> InMemoryBrainStore<C> {
    pub fn new(clock: C) -> Self {
        Self {
            clock,
            held: Mutex::default(),
            unreachable: AtomicBool::new(false),
        }
    }

    pub fn set_unreachable(&self, unreachable: bool) {
        self.unreachable.store(unreachable, Ordering::SeqCst);
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn unreachable(&self) -> Result<(), BrainStoreError> {
        if self.unreachable.load(Ordering::SeqCst) {
            return Err(BrainStoreError::Unreachable(Fault::new(InjectedFault)));
        }
        Ok(())
    }

    fn write_now(&self, edit: &Edit) -> Result<Written, BrainStoreError> {
        self.unreachable()?;
        let mut held = self.held();
        let settled = settle(
            edit.base.as_ref(),
            &edit.entry,
            held.entries.get(&edit.name),
        );
        held.entries
            .insert(edit.name.clone(), settled.entry.clone());
        held.synced_at = Some(self.clock.now());
        let overlap = (!settled.overlaps.is_empty()).then(|| Overlap {
            name: edit.name.clone(),
            fields: settled.overlaps,
        });
        Ok(Written {
            entry: settled.entry,
            overlap,
        })
    }
}

impl<C: Clock> BrainStore for InMemoryBrainStore<C> {
    fn brain(&self) -> impl Future<Output = Result<Brain, BrainStoreError>> + Send {
        let held = self.held();
        ready(Ok(Brain {
            entries: held
                .entries
                .iter()
                .map(|(name, entry)| Kept {
                    name: name.clone(),
                    entry: Ok(entry.clone()),
                })
                .collect(),
            freshness: held
                .synced_at
                .map_or(Freshness::NeverSynced, Freshness::Synced),
        }))
    }

    fn sync(&self) -> impl Future<Output = Result<Freshness, BrainStoreError>> + Send {
        ready(self.unreachable().map(|()| {
            let now = self.clock.now();
            self.held().synced_at = Some(now);
            Freshness::Synced(now)
        }))
    }

    fn write(&self, edit: &Edit) -> impl Future<Output = Result<Written, BrainStoreError>> + Send {
        ready(self.write_now(edit))
    }
}
