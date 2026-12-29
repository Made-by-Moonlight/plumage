use plumage_backend_domain::{Question, Settled, Step};
use plumage_kernel::{AnswerText, Fault, PlumeName, QuestionId};

use crate::following::follow;
use crate::on_question::{OnQuestion, on_question};
use crate::ports::Recorded;
use crate::{ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore};

/// An answer was not recorded.
#[derive(Debug, thiserror::Error)]
pub enum AnswerQuestionError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("plumes kept changing the item this question is about; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person answers a question. The answer, its note in the item's progress log and the opening
/// of the item are one write. An answer that picks "right as it is" on a rework handed in unchanged
/// also records that work as submitted by nobody, so its checks can be reported and verification
/// follows, instead of the same question being asked again. A question is answered once; sending
/// the very same answer again, as
/// after a lost reply, is fine. A person who asked for more context may answer before they get it:
/// a plume that is explaining keeps the item and goes on with the answer.
pub struct AnswerQuestion<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> AnswerQuestion<'_, S, C> {
    pub async fn run(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
    ) -> Result<Question, AnswerQuestionError> {
        let step = Step::Answered(answer.clone());
        for _ in 0..MAX_ATTEMPTS {
            let found = on_question(self.store, id).await.map_err(unavailable)?;
            let (question, stored) = match found {
                OnQuestion::Unknown => return Err(AnswerQuestionError::NotFound),
                OnQuestion::Moved => continue,
                OnQuestion::Found { question, stored } => (question, stored),
            };
            if question.ends_with(by, &step) {
                return Ok(*question);
            }
            let now = self.clock.now();
            let noted = stored
                .item
                .answer(&question, by, now, answer)
                .map_err(refused)?;
            let mut change = noted.change(stored.revision);
            if let Some((result, accepted)) = stored.item.accepted_unchanged(&question, answer) {
                change.result = Some(result);
                let mut entry = noted.entry.clone();
                entry.note.learned = Some(accepted);
                change.progress = Some(entry);
            }
            let after = change.item.clone();
            match self.store.apply(&[change]).await {
                Ok(()) => {
                    follow(self.store, now, Some(&stored.item), &after)
                        .await
                        .map_err(unavailable)?;
                    return Ok(noted.question);
                }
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

fn refused(settled: Settled) -> AnswerQuestionError {
    match settled {
        Settled::Answered { by } => AnswerQuestionError::AlreadyAnswered { by },
        Settled::Withdrawn { by } => AnswerQuestionError::Withdrawn { by },
    }
}
