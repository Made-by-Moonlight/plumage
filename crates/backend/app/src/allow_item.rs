use plumage_backend_domain::{Item, ItemState};
use plumage_kernel::{Fault, ItemName, QuestionId};

use crate::following::follow;
use crate::{ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore};

#[derive(Debug, thiserror::Error)]
pub enum AllowItemError {
    #[error("there is no item with this name")]
    NotFound,
    /// Only an answer frees the item.
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    /// The item waits because its reworks failed with nothing new to go on.
    #[error(
        "nothing new is known since this item's last rework failed: answer {question}, edit the \
         item, or reword its decision, and plumes may take it again"
    )]
    NothingNew { question: QuestionId },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person lets plumes take an item that was held back for them, and offers it again to the plumes
/// that gave it back. A rework that waits for something new to be known is not freed this way.
/// Allowing an item that was not held back changes nothing.
pub struct AllowItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> AllowItem<'_, S, C> {
    pub async fn run(&self, name: &ItemName) -> Result<Item, AllowItemError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(|error| match error {
                    ItemStoreError::Unavailable(fault) => AllowItemError::Unavailable(fault),
                })?
                .ok_or(AllowItemError::NotFound)?;
            if let ItemState::Waiting(question) = stored.item.state {
                let question = question.id;
                return Err(if stored.item.needs_person {
                    AllowItemError::NothingNew { question }
                } else {
                    AllowItemError::AwaitsAnswer { question }
                });
            }
            if stored.item.is_allowed() {
                return Ok(stored.item);
            }
            let allowed = stored.item.allowed();
            match self.store.update(&allowed, stored.revision).await {
                Ok(()) => {
                    let at = self.clock.now();
                    follow(self.store, at, Some(&stored.item), &allowed)
                        .await
                        .map_err(|error| match error {
                            ItemStoreError::Unavailable(fault) => {
                                AllowItemError::Unavailable(fault)
                            }
                        })?;
                    return Ok(allowed);
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(AllowItemError::Unavailable(fault));
                }
            }
        }
        Err(AllowItemError::Contended)
    }
}
