use plumage_backend_domain::{Item, ItemState};
use plumage_kernel::{Fault, ItemName, QuestionId};

use crate::{ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

#[derive(Debug, thiserror::Error)]
pub enum AllowItemError {
    #[error("there is no item with this name")]
    NotFound,
    /// Only an answer frees the item.
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person lets plumes take an item that was held back for them, such as the next rework after
/// too many failed ones. Allowing an item that was not held back changes nothing.
pub struct AllowItem<'a, S> {
    pub store: &'a S,
}

impl<S: ItemStore> AllowItem<'_, S> {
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
                return Err(AllowItemError::AwaitsAnswer {
                    question: question.id,
                });
            }
            if !stored.item.needs_person {
                return Ok(stored.item);
            }
            let allowed = stored.item.allowed();
            match self.store.update(&allowed, stored.revision).await {
                Ok(()) => return Ok(allowed),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(AllowItemError::Unavailable(fault));
                }
            }
        }
        Err(AllowItemError::Contended)
    }
}
