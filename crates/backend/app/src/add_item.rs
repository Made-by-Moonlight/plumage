use std::collections::BTreeSet;

use plumage_backend_domain::{Brief, DefaultChecks, Item, Links, NewItemError, Task};
use plumage_kernel::{Fault, ItemLevel, ItemName, Tag, Title};

use crate::following::follow;
use crate::{ChatStore, Clock, InsertError, ItemStore, ItemStoreError, UsageStore};

/// What a person or plume asks to put on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub name: ItemName,
    pub title: Title,
    pub task: Task,
    pub level: ItemLevel,
    pub tags: BTreeSet<Tag>,
    pub brief: Brief,
    pub links: Links,
}

#[derive(Debug, thiserror::Error)]
pub enum AddItemError {
    #[error("a work item needs an outcome: one sentence saying what is true once it is done")]
    MissingOutcome,
    #[error("an item with this name exists")]
    AlreadyExists,
    #[error("there is no item named {0} to verify")]
    UnknownVerifiedItem(ItemName),
    #[error("a verification item can only verify work, not another verification")]
    VerifiesAVerification,
    /// The parent, a prerequisite or the reworked item does not exist.
    #[error("there is no item named {0} to link to")]
    UnknownLinkedItem(ItemName),
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Puts a new open item on the board.
///
/// Work that names a repo but no checks gets that repo's default checks, copied onto the item so
/// later changes to the defaults leave it alone.
pub struct AddItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub default_checks: &'a DefaultChecks,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> AddItem<'_, S, C> {
    pub async fn run(&self, new: NewItem) -> Result<Item, AddItemError> {
        let item = self.prepare(new).await?;
        self.store.insert(&item).await.map_err(insert_failed)?;
        follow(self.store, item.added_at, None, &item)
            .await
            .map_err(unavailable)?;
        Ok(item)
    }

    pub(crate) async fn prepare(&self, new: NewItem) -> Result<Item, AddItemError> {
        let brief = match &new.task {
            Task::Work => self.default_checks.fill(new.brief),
            Task::Verify(_) => new.brief,
        };
        let item = Item::new(
            new.name,
            new.title,
            new.task,
            new.tags,
            brief,
            new.links,
            self.clock.now(),
        )
        .map_err(|refusal| match refusal {
            NewItemError::MissingOutcome => AddItemError::MissingOutcome,
        })?
        .at_level(new.level);
        if let Task::Verify(verified) = &item.task {
            let target = self.store.get(verified).await.map_err(unavailable)?;
            match target.map(|stored| stored.item.task) {
                None => return Err(AddItemError::UnknownVerifiedItem(verified.clone())),
                Some(Task::Verify(_)) => return Err(AddItemError::VerifiesAVerification),
                Some(Task::Work) => {}
            }
        }
        for linked in item.links.items() {
            if self.store.get(linked).await.map_err(unavailable)?.is_none() {
                return Err(AddItemError::UnknownLinkedItem(linked.clone()));
            }
        }
        Ok(item)
    }
}

pub(crate) fn insert_failed(error: InsertError) -> AddItemError {
    match error {
        InsertError::AlreadyExists => AddItemError::AlreadyExists,
        InsertError::Unavailable(fault) => AddItemError::Unavailable(fault),
    }
}

pub(crate) fn unavailable(error: ItemStoreError) -> AddItemError {
    match error {
        ItemStoreError::Unavailable(fault) => AddItemError::Unavailable(fault),
    }
}
