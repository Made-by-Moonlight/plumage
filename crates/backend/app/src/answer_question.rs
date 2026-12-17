use plumage_backend_domain::{AnswerError, Question};
use plumage_kernel::{AnswerText, Fault, PlumeName, QuestionId};

use crate::{Change, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

/// An answer was not recorded.
#[derive(Debug, thiserror::Error)]
pub enum AnswerQuestionError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("plumes kept changing the item this question is about; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person answers a question. The answer, its note in the item's progress log and the opening
/// of the item are one write. A question is answered once; sending the very same answer again, as
/// after a lost reply, is fine.
pub struct AnswerQuestion<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> AnswerQuestion<'_, S, C> {
    pub async fn run(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
    ) -> Result<Question, AnswerQuestionError> {
        for _ in 0..MAX_ATTEMPTS {
            let question = self
                .store
                .question(id)
                .await
                .map_err(unavailable)?
                .ok_or(AnswerQuestionError::NotFound)?;
            if let Some(kept) = &question.answer
                && &kept.by == by
                && &kept.text == answer
            {
                return Ok(question);
            }
            let stored = self
                .store
                .get(&question.item)
                .await
                .map_err(unavailable)?
                .ok_or(AnswerQuestionError::NotFound)?;
            let noted = stored
                .item
                .answer(&question, by, self.clock.now(), answer)
                .map_err(|refusal| match refusal {
                    AnswerError::AlreadyAnswered { by } => {
                        AnswerQuestionError::AlreadyAnswered { by }
                    }
                })?;
            let change = Change {
                progress: Some(noted.entry),
                question: Some(noted.question.clone()),
                ..Change::to(noted.item, Some(stored.revision))
            };
            match self.store.apply(&[change]).await {
                Ok(()) => return Ok(noted.question),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(AnswerQuestionError::Unavailable(fault));
                }
            }
        }
        Err(AnswerQuestionError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> AnswerQuestionError {
    match error {
        ItemStoreError::Unavailable(fault) => AnswerQuestionError::Unavailable(fault),
    }
}
