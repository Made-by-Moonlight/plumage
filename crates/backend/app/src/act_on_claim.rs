use plumage_backend_domain::{HoldError, Item, Lease, PauseLimit, ProgressEntry, ProgressNote};
use plumage_kernel::{Fault, ItemName, PlumeName, Prose, ReleaseReason};

use crate::following::follow;
use crate::{
    Change, ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore,
};

/// What a plume does with an item it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimAction {
    /// Extend the lease, to show it is still working.
    Renew,
    /// Keep the item although nobody works on it, for at most the server's limit. Renewing or
    /// claiming it again ends the pause; pausing again does not extend it.
    Pause,
    /// Keep the item, which is handed in, while its checks run elsewhere. It lasts as long as a
    /// pause and ends like one, but the plume may take other work meanwhile.
    AwaitChecks,
    /// Give the item back to the board, unfinished. Giving up keeps it from being assigned to the plume again.
    Release(ReleaseReason),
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

/// A plume renews, pauses or releases an item it holds. When the second distinct plume gives an
/// item up, the item is flagged as needing a person and the reason goes in its progress log.
pub struct ActOnClaim<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: Lease,
    pub pause_limit: PauseLimit,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> ActOnClaim<'_, S, C> {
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
                ClaimAction::AwaitChecks => stored.item.await_checks(plume, now, self.pause_limit),
                ClaimAction::Release(reason) => stored.item.release(plume, now, reason),
            }
            .map_err(|refusal| match refusal {
                HoldError::NotClaimed => ActOnClaimError::NotClaimed,
                HoldError::ClaimedByOther { by } => ActOnClaimError::ClaimedByOther { by },
                HoldError::LeaseExpired => ActOnClaimError::LeaseExpired,
                HoldError::AlreadyDone => ActOnClaimError::AlreadyDone,
            })?;
            let mut change = Change::to(changed.clone(), Some(stored.revision));
            if changed.needs_person && !stored.item.needs_person {
                let givers = changed.given_up_by.len();
                change.progress = Some(ProgressEntry {
                    by: plume.clone(),
                    at: now,
                    note: ProgressNote {
                        done: Prose::given_up_by_several(givers),
                        learned: None,
                        left: None,
                        branch: None,
                        commit: None,
                    },
                });
            }
            match self.store.apply(&[change]).await {
                Ok(()) => {
                    follow(self.store, now, Some(&stored.item), &changed)
                        .await
                        .map_err(unavailable)?;
                    return Ok(Item {
                        state: changed.state_at(now),
                        ..changed
                    });
                }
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
