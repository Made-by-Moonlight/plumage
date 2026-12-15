use std::collections::BTreeSet;

use plumage_backend_domain::{Item, Task};
use plumage_kernel::{Fault, ItemName, Tag, Title};

use crate::{Clock, InsertError, ItemStore, ItemStoreError};

/// What a person or plume asks to put on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub name: ItemName,
    pub title: Title,
    pub task: Task,
    pub tags: BTreeSet<Tag>,
}

#[derive(Debug, thiserror::Error)]
pub enum AddItemError {
    #[error("an item with this name exists")]
    AlreadyExists,
    #[error("there is no item named {0} to verify")]
    UnknownVerifiedItem(ItemName),
    #[error("a verification item can only verify work, not another verification")]
    VerifiesAVerification,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Puts a new open item on the board.
pub struct AddItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> AddItem<'_, S, C> {
    pub async fn run(&self, new: NewItem) -> Result<Item, AddItemError> {
        if let Task::Verify(verified) = &new.task {
            let target = self.store.get(verified).await.map_err(unavailable)?;
            match target.map(|stored| stored.item.task) {
                None => return Err(AddItemError::UnknownVerifiedItem(verified.clone())),
                Some(Task::Verify(_)) => return Err(AddItemError::VerifiesAVerification),
                Some(Task::Work) => {}
            }
        }
        let item = Item::new(new.name, new.title, new.task, new.tags, self.clock.now());
        self.store
            .insert(&item)
            .await
            .map_err(|error| match error {
                InsertError::AlreadyExists => AddItemError::AlreadyExists,
                InsertError::Unavailable(fault) => AddItemError::Unavailable(fault),
            })?;
        Ok(item)
    }
}

fn unavailable(error: ItemStoreError) -> AddItemError {
    match error {
        ItemStoreError::Unavailable(fault) => AddItemError::Unavailable(fault),
    }
}
