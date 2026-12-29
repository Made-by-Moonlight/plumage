use plumage_backend_domain::{Question, Settled, Step, WantMoreError};
use plumage_kernel::{Fault, PlumeName, QuestionId, Remark};

use crate::following::follow;
use crate::on_question::{OnQuestion, on_question};
use crate::ports::Recorded;
use crate::{ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore};

/// A request for more context was not recorded.
#[derive(Debug, thiserror::Error)]
pub enum RequestContextError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("{by} already asked for more context, and no plume has explained it yet")]
    AlreadyWanted { by: PlumeName },
    #[error("plumes kept changing the item this question is about; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person wants more context before they answer, and may say what is missing. The question goes
/// back to the plumes: whoever is given the item next explains it, with [`crate::AskQuestion`].
/// Sending the very same request again is fine.
pub struct RequestContext<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> RequestContext<'_, S, C> {
    pub async fn run(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        missing: Option<&Remark>,
    ) -> Result<Question, RequestContextError> {
        let step = Step::MoreWanted(missing.cloned());
        for _ in 0..MAX_ATTEMPTS {
            let found = on_question(self.store, id).await.map_err(unavailable)?;
            let (question, stored) = match found {
                OnQuestion::Unknown => return Err(RequestContextError::NotFound),
                OnQuestion::Moved => continue,
                OnQuestion::Found { question, stored } => (question, stored),
            };
            if question.ends_with(by, &step) {
                return Ok(*question);
            }
            let now = self.clock.now();
            let noted = stored
                .item
                .want_more(&question, by, now, missing)
                .map_err(refused)?;
            match self.store.apply(&[noted.change(stored.revision)]).await {
                Ok(()) => {
                    follow(self.store, now, Some(&stored.item), &noted.item)
                        .await
                        .map_err(unavailable)?;
                    return Ok(noted.question);
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(RequestContextError::Unavailable(fault));
                }
            }
        }
        Err(RequestContextError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> RequestContextError {
    match error {
        ItemStoreError::Unavailable(fault) => RequestContextError::Unavailable(fault),
    }
}

fn refused(refusal: WantMoreError) -> RequestContextError {
    match refusal {
        WantMoreError::Settled(Settled::Answered { by }) => {
            RequestContextError::AlreadyAnswered { by }
        }
        WantMoreError::Settled(Settled::Withdrawn { by }) => RequestContextError::Withdrawn { by },
        WantMoreError::AlreadyWanted { by } => RequestContextError::AlreadyWanted { by },
    }
}
