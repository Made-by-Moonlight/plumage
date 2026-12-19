use plumage_backend_domain::Item;
use plumage_kernel::{Decision, Fault, ItemName, UnixMillis};

use crate::{Clock, Detail, ItemStore, ItemStoreError, ThreadStore};

/// Everything known about one item, with its state as of `now`: a lapsed claim reads as open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemView {
    pub now: UnixMillis,
    pub detail: Detail,
    /// The decision the item carries out, as it is worded now, if it came from a design thread.
    pub decision: Option<Decision>,
    /// The items it needs that were withdrawn, so that it waits for good.
    pub waits_on_withdrawn: Vec<ItemName>,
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

impl<S: ItemStore + ThreadStore, C: Clock> GetItem<'_, S, C> {
    pub async fn run(&self, name: &ItemName) -> Result<ItemView, GetItemError> {
        let now = self.clock.now();
        let detail = self
            .store
            .detail(name)
            .await
            .map_err(unavailable)?
            .ok_or(GetItemError::NotFound)?;
        let decision = match &detail.item.links.decided_in {
            Some(id) => self
                .store
                .thread(id.thread())
                .await
                .map_err(unavailable)?
                .and_then(|stored| stored.thread.decision(id).cloned()),
            None => None,
        };
        let mut waits_on_withdrawn = Vec::new();
        for need in &detail.item.links.needs {
            let found = self.store.get(need).await.map_err(unavailable)?;
            if found.is_some_and(|stored| stored.item.withdrawn.is_some()) {
                waits_on_withdrawn.push(need.clone());
            }
        }
        Ok(ItemView {
            now,
            decision,
            waits_on_withdrawn,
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

fn unavailable(error: ItemStoreError) -> GetItemError {
    match error {
        ItemStoreError::Unavailable(fault) => GetItemError::Unavailable(fault),
    }
}
