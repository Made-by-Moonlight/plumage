use plumage_backend_domain::{Item, ItemState};
use plumage_kernel::{Fault, UnixMillis};

use crate::{Clock, ItemStore, ItemStoreError};

/// Every item on the board, each with its state as of `now`: lapsed claims read as open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub now: UnixMillis,
    pub items: Vec<Item>,
}

#[derive(Debug, thiserror::Error)]
pub enum ListBoardError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

pub struct ListBoard<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> ListBoard<'_, S, C> {
    pub async fn run(&self) -> Result<Board, ListBoardError> {
        let now = self.clock.now();
        let stored = self.store.list().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => ListBoardError::Unavailable(fault),
        })?;
        let items = stored
            .into_iter()
            .map(|stored| {
                let state: ItemState = stored.item.state_at(now);
                Item {
                    state,
                    ..stored.item
                }
            })
            .collect();
        Ok(Board { now, items })
    }
}
