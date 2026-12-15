use plumage_backend_domain::HoldError;
use plumage_kernel::{CommitId, Fault, ItemName, PlumeName, Prose};

use crate::{Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

/// A submission was not recorded.
#[derive(Debug, thiserror::Error)]
pub enum SubmitItemError {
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

/// A plume offers the item it holds as finished. Its summary is recorded, in place of any earlier
/// one, and nothing else changes: the item is not done and the plume still holds it.
pub struct SubmitItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> SubmitItem<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        summary: &Prose,
        final_commit: Option<&CommitId>,
    ) -> Result<(), SubmitItemError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(|error| match error {
                    ItemStoreError::Unavailable(fault) => SubmitItemError::Unavailable(fault),
                })?
                .ok_or(SubmitItemError::NotFound)?;
            let record = stored
                .item
                .submit(
                    plume,
                    self.clock.now(),
                    summary.clone(),
                    final_commit.cloned(),
                )
                .map_err(|refusal| match refusal {
                    HoldError::NotClaimed => SubmitItemError::NotClaimed,
                    HoldError::ClaimedByOther { by } => SubmitItemError::ClaimedByOther { by },
                    HoldError::LeaseExpired => SubmitItemError::LeaseExpired,
                    HoldError::AlreadyDone => SubmitItemError::AlreadyDone,
                })?;
            match self
                .store
                .record_result(name, &record, stored.revision)
                .await
            {
                Ok(()) => return Ok(()),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(SubmitItemError::Unavailable(fault));
                }
            }
        }
        Err(SubmitItemError::Contended)
    }
}
