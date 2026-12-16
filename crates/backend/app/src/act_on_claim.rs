use plumage_backend_domain::{HoldError, Item, Lease, PauseLimit};
use plumage_kernel::{Fault, ItemName, PlumeName, ReleaseReason};

use crate::{Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

/// What a plume does with an item it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimAction {
    /// Extend the lease, to show it is still working.
    Renew,
    /// Keep the item although nobody works on it, for at most the server's limit. Renewing or
    /// claiming it again ends the pause; pausing again does not extend it.
    Pause,
    /// Give the item back to the board, unfinished. Giving up keeps it from being assigned to the plume again.
    Release(ReleaseReason),
    /// Mark the item done.
    Complete,
}

#[derive(Debug, thiserror::Error)]
pub enum ActOnClaimError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed before it was renewed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A plume renews, pauses, releases or completes an item it holds.
pub struct ActOnClaim<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: Lease,
    pub pause_limit: PauseLimit,
}

impl<S: ItemStore, C: Clock> ActOnClaim<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> Result<Item, ActOnClaimError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(unavailable)?
                .ok_or(ActOnClaimError::NotFound)?;
            let now = self.clock.now();
            let changed = match action {
                ClaimAction::Renew => stored.item.renew(plume, now, self.lease),
                ClaimAction::Pause => stored.item.pause(plume, now, self.pause_limit),
                ClaimAction::Release(reason) => stored.item.release(plume, now, reason),
                ClaimAction::Complete => stored.item.complete(plume, now),
            }
            .map_err(|refusal| match refusal {
                HoldError::NotClaimed => ActOnClaimError::NotClaimed,
                HoldError::ClaimedByOther { by } => ActOnClaimError::ClaimedByOther { by },
                HoldError::LeaseExpired => ActOnClaimError::LeaseExpired,
                HoldError::AlreadyDone => ActOnClaimError::AlreadyDone,
            })?;
            match self.store.update(&changed, stored.revision).await {
                Ok(()) => return Ok(changed),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(ActOnClaimError::Unavailable(fault));
                }
            }
        }
        Err(ActOnClaimError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> ActOnClaimError {
    match error {
        ItemStoreError::Unavailable(fault) => ActOnClaimError::Unavailable(fault),
    }
}
