use plumage_backend_domain::{HoldError, ProgressNote};
use plumage_kernel::{Fault, ItemName, PlumeName};

use crate::{Change, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

/// A note was not added to an item's progress log.
#[derive(Debug, thiserror::Error)]
pub enum SaveProgressError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A plume adds a note to the progress log of the item it holds. The lease is left as it was.
pub struct SaveProgress<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> SaveProgress<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        note: &ProgressNote,
    ) -> Result<(), SaveProgressError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(|error| match error {
                    ItemStoreError::Unavailable(fault) => SaveProgressError::Unavailable(fault),
                })?
                .ok_or(SaveProgressError::NotFound)?;
            let (item, entry) = stored
                .item
                .log(plume, self.clock.now(), note.clone())
                .map_err(|refusal| match refusal {
                    HoldError::NotClaimed => SaveProgressError::NotClaimed,
                    HoldError::ClaimedByOther { by } => SaveProgressError::ClaimedByOther { by },
                    HoldError::LeaseExpired => SaveProgressError::LeaseExpired,
                    HoldError::AlreadyDone => SaveProgressError::AlreadyDone,
                })?;
            let change = Change {
                progress: Some(entry),
                ..Change::to(item, Some(stored.revision))
            };
            match self.store.apply(&[change]).await {
                Ok(()) => return Ok(()),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(SaveProgressError::Unavailable(fault));
                }
            }
        }
        Err(SaveProgressError::Contended)
    }
}
