use std::future::Future;

use plumage_backend_domain::Item;
use plumage_kernel::{Fault, ItemName, UnixMillis};

/// The time now. Comes in through a port so tests and simulations control it.
pub trait Clock: Send + Sync {
    fn now(&self) -> UnixMillis;
}

/// A counter the store bumps on every write, so two writers can't both win a race.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(pub u64);

impl Revision {
    pub const FIRST: Revision = Revision(1);

    #[must_use]
    pub fn next(self) -> Revision {
        Revision(self.0.saturating_add(1))
    }
}

/// An item as the store holds it, with the revision an update must name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub item: Item,
    pub revision: Revision,
}

#[derive(Debug, thiserror::Error)]
pub enum ItemStoreError {
    #[error("the item store is unavailable")]
    Unavailable(#[source] Fault),
}

#[derive(Debug, thiserror::Error)]
pub enum InsertError {
    #[error("an item with this name exists")]
    AlreadyExists,
    #[error("the item store is unavailable")]
    Unavailable(#[source] Fault),
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// Someone else wrote the item since it was read, or it is gone.
    #[error("the item changed since it was read")]
    Stale,
    #[error("the item store is unavailable")]
    Unavailable(#[source] Fault),
}

/// Where board items live. Every adapter must pass `plumage_backend_testing::item_store_contract`.
pub trait ItemStore: Send + Sync {
    fn get(
        &self,
        name: &ItemName,
    ) -> impl Future<Output = Result<Option<Stored>, ItemStoreError>> + Send;

    /// Every item, ordered by name.
    fn list(&self) -> impl Future<Output = Result<Vec<Stored>, ItemStoreError>> + Send;

    /// Stores a new item at [`Revision::FIRST`].
    fn insert(&self, item: &Item) -> impl Future<Output = Result<(), InsertError>> + Send;

    /// Replaces the item only if it is still at `expected`, and moves it to the next revision.
    fn update(
        &self,
        item: &Item,
        expected: Revision,
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;
}
