use plumage_backend_domain::Item;
use plumage_kernel::{Fault, ItemName, UnixMillis};

use crate::{Clock, Detail, ItemStore, ItemStoreError};

/// Everything known about one item, with its state as of `now`: a lapsed claim reads as open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemView {
    pub now: UnixMillis,
    pub detail: Detail,
}

#[derive(Debug, thiserror::Error)]
pub enum GetItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads one item in full, so a plume can pick it up cold.
pub struct GetItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> GetItem<'_, S, C> {
    pub async fn run(&self, name: &ItemName) -> Result<ItemView, GetItemError> {
        let now = self.clock.now();
        let detail = self
            .store
            .detail(name)
            .await
            .map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => GetItemError::Unavailable(fault),
            })?
            .ok_or(GetItemError::NotFound)?;
        Ok(ItemView {
            now,
            detail: Detail {
                item: Item {
                    state: detail.item.state_at(now),
                    ..detail.item
                },
                ..detail
            },
        })
    }
}
