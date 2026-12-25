use plumage_backend_domain::Item;
use plumage_kernel::{Fault, ItemName, PlumeName};

use crate::{Change, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

#[derive(Debug, thiserror::Error)]
pub enum OfferAgainError {
    #[error("other plumes kept changing these items; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person has the board offer a plume again every item it gave back, as when what made it give
/// them back is put right. All of them change in one write. The answer names them, ordered by name.
pub struct OfferAgain<'a, S> {
    pub store: &'a S,
}

impl<S: ItemStore> OfferAgain<'_, S> {
    pub async fn run(&self, plume: &PlumeName) -> Result<Vec<ItemName>, OfferAgainError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => OfferAgainError::Unavailable(fault),
        };
        for _ in 0..MAX_ATTEMPTS {
            let listed = self.store.list().await.map_err(unavailable)?;
            let changes: Vec<Change> = listed
                .into_iter()
                .filter(|stored| {
                    stored.item.given_up_by.contains_key(plume)
                        || stored.item.held_back_by.contains_key(plume)
                })
                .map(|stored| {
                    let mut item: Item = stored.item;
                    item.given_up_by.remove(plume);
                    item.held_back_by.remove(plume);
                    Change::to(item, Some(stored.revision))
                })
                .collect();
            let offered = changes.iter().map(|change| change.item.name.clone());
            let offered: Vec<ItemName> = offered.collect();
            if changes.is_empty() {
                return Ok(offered);
            }
            match self.store.apply(&changes).await {
                Ok(()) => return Ok(offered),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(OfferAgainError::Unavailable(fault));
                }
            }
        }
        Err(OfferAgainError::Contended)
    }
}
