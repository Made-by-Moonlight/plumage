use plumage_backend_domain::{Asking, HoldError, Question};
use plumage_kernel::{Fault, ItemName, PlumeName};

use crate::{Change, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

/// A question was not put to a person.
#[derive(Debug, thiserror::Error)]
pub enum AskQuestionError {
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

/// A plume cannot go on with the item it holds until a person decides something.
///
/// The question, the note in the progress log with the saved work, and the end of the claim are
/// one write, so none of them is ever there without the others. Until the question is answered,
/// nobody can take the item. It does not count as giving up. A plume that asks the same again
/// because it did not hear the answer to its call gets the question it asked.
pub struct AskQuestion<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> AskQuestion<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        asking: &Asking,
    ) -> Result<Question, AskQuestionError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(unavailable)?
                .ok_or(AskQuestionError::NotFound)?;
            let detail = self
                .store
                .detail(name)
                .await
                .map_err(unavailable)?
                .ok_or(AskQuestionError::NotFound)?;
            let asked = stored
                .item
                .ask(plume, self.clock.now(), asking, detail.questions.len());
            let noted = match asked {
                Ok(noted) => noted,
                Err(refusal) => {
                    let last = detail.questions.into_iter().next_back();
                    return last
                        .filter(|question| question.repeats(plume, asking))
                        .ok_or_else(|| refused(refusal));
                }
            };
            let change = Change {
                progress: Some(noted.entry),
                question: Some(noted.question.clone()),
                ..Change::to(noted.item, Some(stored.revision))
            };
            match self.store.apply(&[change]).await {
                Ok(()) => return Ok(noted.question),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(AskQuestionError::Unavailable(fault));
                }
            }
        }
        Err(AskQuestionError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> AskQuestionError {
    match error {
        ItemStoreError::Unavailable(fault) => AskQuestionError::Unavailable(fault),
    }
}

fn refused(refusal: HoldError) -> AskQuestionError {
    match refusal {
        HoldError::NotClaimed => AskQuestionError::NotClaimed,
        HoldError::ClaimedByOther { by } => AskQuestionError::ClaimedByOther { by },
        HoldError::LeaseExpired => AskQuestionError::LeaseExpired,
        HoldError::AlreadyDone => AskQuestionError::AlreadyDone,
    }
}
