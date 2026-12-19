use std::collections::BTreeSet;

use plumage_backend_domain::{Backlog, ClaimError, Item, Lease, Task};
use plumage_kernel::{Fault, ItemName, PlumeName, QuestionId};

use crate::{Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

#[derive(Debug, thiserror::Error)]
pub enum ClaimItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("this item is done")]
    AlreadyDone,
    #[error("a plume cannot verify work it built")]
    OwnWork,
    #[error("this item waits for a person to allow it")]
    NeedsPerson,
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("{by} withdrew this item")]
    Withdrawn { by: PlumeName },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A plume takes an open item, or renews its own claim on it.
pub struct ClaimItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: Lease,
}

impl<S: ItemStore, C: Clock> ClaimItem<'_, S, C> {
    pub async fn run(&self, name: &ItemName, plume: &PlumeName) -> Result<Item, ClaimItemError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(unavailable)?
                .ok_or(ClaimItemError::NotFound)?;
            let now = self.clock.now();
            let builders = match &stored.item.task {
                Task::Work => BTreeSet::new(),
                Task::Verify(_) => {
                    let all = self.store.list().await.map_err(unavailable)?;
                    Backlog::new(all.iter().map(|stored| &stored.item), now)
                        .builders_of_verified(&stored.item)
                }
            };
            let claimed = stored
                .item
                .claim(plume, now, self.lease, &builders)
                .map_err(|refusal| match refusal {
                    ClaimError::ClaimedByOther { by } => ClaimItemError::ClaimedByOther { by },
                    ClaimError::AlreadyDone => ClaimItemError::AlreadyDone,
                    ClaimError::OwnWork => ClaimItemError::OwnWork,
                    ClaimError::NeedsPerson => ClaimItemError::NeedsPerson,
                    ClaimError::AwaitsAnswer { question } => {
                        ClaimItemError::AwaitsAnswer { question }
                    }
                    ClaimError::Withdrawn { by } => ClaimItemError::Withdrawn { by },
                })?;
            match self.store.update(&claimed, stored.revision).await {
                Ok(()) => return Ok(claimed),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(ClaimItemError::Unavailable(fault));
                }
            }
        }
        Err(ClaimItemError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> ClaimItemError {
    match error {
        ItemStoreError::Unavailable(fault) => ClaimItemError::Unavailable(fault),
    }
}
