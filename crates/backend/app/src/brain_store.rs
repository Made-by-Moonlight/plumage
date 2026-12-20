use std::future::Future;

use plumage_backend_domain::{Entry, Field, PageError};
use plumage_kernel::{EntryName, Fault, ItemName, Line, PlumeName, UnixMillis};

/// Who a write is on behalf of. A store that keeps history records it with each change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    pub plume: PlumeName,
    pub item: ItemName,
    pub model: Line,
}

/// One page of the brain. A page a person broke by hand is kept with what is wrong with it, so it
/// can be shown and fixed instead of vanishing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub name: EntryName,
    pub entry: Result<Entry, PageError>,
}

/// How current the local copy of a brain is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// There is no remote: the copy is the brain.
    Local,
    /// The remote was last reached at this time.
    Synced(UnixMillis),
    /// The remote has not been reached since the copy was made, or not yet.
    NeverSynced,
}

/// What a store holds, ordered by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brain {
    pub entries: Vec<Kept>,
    pub freshness: Freshness,
}

/// A change to one entry, made from `base`, the entry as its writer last read it, or `None` for
/// an entry its writer believes is new.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub name: EntryName,
    pub base: Option<Entry>,
    pub entry: Entry,
    pub author: Author,
}

/// Fields two edits of one entry changed differently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overlap {
    pub name: EntryName,
    pub fields: Vec<Field>,
}

/// What a write left in the store. When someone else changed the entry since the writer read it,
/// this is the two edits brought together, and `overlap` names what they disagreed on, which the
/// roost raises in the Big picture thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub entry: Entry,
    pub overlap: Option<Overlap>,
}

#[derive(Debug, thiserror::Error)]
pub enum BrainStoreError {
    /// The remote cannot be reached. Reading never says this: it serves the local copy.
    #[error("the brain's remote cannot be reached")]
    Unreachable(#[source] Fault),
    #[error("the brain store is unavailable")]
    Unavailable(#[source] Fault),
}

/// Where the brain lives: one Markdown page per entry, in a folder, a git repo or S3-compatible
/// storage. Every adapter must pass `plumage_backend_testing::brain_store_contract`.
pub trait BrainStore: Send + Sync {
    /// Every page of the local copy. Never waits for the remote, so it answers when the remote is
    /// down.
    fn brain(&self) -> impl Future<Output = Result<Brain, BrainStoreError>> + Send;

    /// Brings the local copy up to date, with one cheap request when nothing changed.
    fn sync(&self) -> impl Future<Output = Result<Freshness, BrainStoreError>> + Send;

    /// Writes the entry. Only the plume's own edit is applied when nobody else touched the entry;
    /// otherwise the two edits are reconciled, never one silently dropped.
    fn write(&self, edit: &Edit) -> impl Future<Output = Result<Written, BrainStoreError>> + Send;
}
