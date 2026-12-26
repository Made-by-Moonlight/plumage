use plumage_backend_domain::{Backlog, Item, ItemState};
use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{Fault, ItemName, UnixMillis};

use crate::{Clock, ItemStore, ItemStoreError};

/// Every item on the board, each with its state as of `now`: lapsed claims read as open, and only
/// the plumes it is still not offered to as having given it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub now: UnixMillis,
    pub items: Vec<Item>,
    /// For each item that needs withdrawn items, those. Such an item waits for good.
    pub waits_on_withdrawn: BTreeMap<ItemName, Vec<ItemName>>,
    /// Every work item with a passing verification.
    pub verified: BTreeSet<ItemName>,
    /// The work being done now, which held-back items wait to end.
    pub in_progress: Vec<ItemName>,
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
        let backlog = Backlog::new(stored.iter().map(|stored| &stored.item), now);
        let items = stored
            .iter()
            .map(|stored| {
                let state: ItemState = stored.item.state_at(now);
                Item {
                    state,
                    ..backlog.as_skipping(&stored.item)
                }
            })
            .collect::<Vec<Item>>();
        let withdrawn: BTreeSet<&ItemName> = items
            .iter()
            .filter(|item| item.withdrawn.is_some())
            .map(|item| &item.name)
            .collect();
        let waits_on_withdrawn = items
            .iter()
            .filter_map(|item| {
                let needs = item.links.needs.iter();
                let gone: Vec<ItemName> = needs
                    .filter(|need| withdrawn.contains(need))
                    .cloned()
                    .collect();
                (!gone.is_empty()).then(|| (item.name.clone(), gone))
            })
            .collect();
        let verified: BTreeSet<ItemName> = items
            .iter()
            .filter(|item| backlog.has_passed_verification(&item.name))
            .map(|item| item.name.clone())
            .collect();
        Ok(Board {
            now,
            items,
            waits_on_withdrawn,
            verified,
            in_progress: backlog.in_progress(),
        })
    }
}
