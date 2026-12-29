use plumage_backend_domain::{HoldError, Question, Settled, Step, WithdrawError};
use plumage_kernel::{Fault, PlumeName, QuestionId, Remark, StepKind};

use crate::on_question::{OnQuestion, on_question};
use crate::ports::Recorded;
use crate::{Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore};

/// A question was not withdrawn.
#[derive(Debug, thiserror::Error)]
pub enum WithdrawQuestionError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("nobody holds the item this question is about")]
    NotClaimed,
    #[error("{by} holds the item this question is about")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("plumes kept changing the item this question is about; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// The plume that was to explain a question found that it needs no answer. It keeps the item and
/// goes on with it. Sending the very same reason again is fine.
pub struct WithdrawQuestion<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore, C: Clock> WithdrawQuestion<'_, S, C> {
    pub async fn run(
        &self,
        id: &QuestionId,
        plume: &PlumeName,
        reason: &Remark,
    ) -> Result<Question, WithdrawQuestionError> {
        let step = Step::Withdrawn(reason.clone());
        for _ in 0..MAX_ATTEMPTS {
            let found = on_question(self.store, id).await.map_err(unavailable)?;
            let (question, stored) = match found {
                OnQuestion::Unknown => return Err(WithdrawQuestionError::NotFound),
                OnQuestion::Moved => continue,
                OnQuestion::Found { question, stored } => (question, stored),
            };
            if question.ends_with(plume, &step) {
                return Ok(*question);
            }
            let now = self.clock.now();
            let noted = stored
                .item
                .withdraw(&question, plume, now, reason)
                .map_err(refused)?;
            match self.store.apply(&[noted.change(stored.revision)]).await {
                Ok(()) => {
                    let name = &stored.item.name;
                    let person = StepKind::WaitingForPerson;
                    let ended = self.store.end_steps(name, person, now).await;
                    ended.map_err(unavailable)?;
                    return Ok(noted.question);
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(WithdrawQuestionError::Unavailable(fault));
                }
            }
        }
        Err(WithdrawQuestionError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> WithdrawQuestionError {
    match error {
        ItemStoreError::Unavailable(fault) => WithdrawQuestionError::Unavailable(fault),
    }
}

fn refused(refusal: WithdrawError) -> WithdrawQuestionError {
    match refusal {
        WithdrawError::Settled(Settled::Answered { by }) => {
            WithdrawQuestionError::AlreadyAnswered { by }
        }
        WithdrawError::Settled(Settled::Withdrawn { by }) => {
            WithdrawQuestionError::Withdrawn { by }
        }
        WithdrawError::NotHeld(HoldError::NotClaimed | HoldError::AlreadyDone) => {
            WithdrawQuestionError::NotClaimed
        }
        WithdrawError::NotHeld(HoldError::ClaimedByOther { by }) => {
            WithdrawQuestionError::ClaimedByOther { by }
        }
        WithdrawError::NotHeld(HoldError::LeaseExpired) => WithdrawQuestionError::LeaseExpired,
    }
}
