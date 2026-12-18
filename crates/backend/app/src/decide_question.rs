use plumage_backend_domain::{Closed, DecideError, OnlyProposes, Settled, Step, thread};
use plumage_kernel::{
    AnswerText, Decision, Fault, PlumeName, Question, QuestionId, Ruling, ThreadId,
};

use crate::on_question::{OnQuestion, on_question};
use crate::ports::Recorded as _;
use crate::rewrite::thread_of;
use crate::{
    Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, ThreadChange, ThreadStore, UpdateError,
};

#[derive(Debug, thiserror::Error)]
pub enum DecideQuestionError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("this question is about an item that came from no design thread")]
    NotFromAThread,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("{by} closed the thread this question belongs to; reopen it first")]
    Closed { by: PlumeName },
    #[error("{by} answers in that thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("plumes or people kept changing the item or its thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// What answering a question in its thread did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    pub question: Question,
    pub thread: ThreadId,
    pub decision: Decision,
}

/// A person answers a plume's question about an item that came from a design thread, and records
/// the answer as a decision of that thread. The answer, the opening of the item and the decision
/// are one write. Answering it with `AnswerQuestion` stays as it is: it records no decision.
pub struct DecideQuestion<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + ThreadStore, C: Clock> DecideQuestion<'_, S, C> {
    pub async fn run(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
        ruling: &Ruling,
    ) -> Result<Decided, DecideQuestionError> {
        let step = Step::Answered(answer.clone());
        for _ in 0..MAX_ATTEMPTS {
            let found = on_question(self.store, id).await.map_err(unavailable)?;
            let (question, stored) = match found {
                OnQuestion::Unknown => return Err(DecideQuestionError::NotFound),
                OnQuestion::Moved => continue,
                OnQuestion::Found { question, stored } => (question, stored),
            };
            let thread_id = thread_of(self.store, &stored.item)
                .await
                .map_err(unavailable)?
                .ok_or(DecideQuestionError::NotFromAThread)?;
            let current = self
                .store
                .thread(&thread_id)
                .await
                .map_err(unavailable)?
                .ok_or(DecideQuestionError::NotFromAThread)?;
            let earlier = current
                .thread
                .decisions
                .iter()
                .find(|decision| decision.answers.as_ref() == Some(id));
            let repeated = question.ends_with(by, &step);
            if let (true, Some(decision)) = (repeated, earlier) {
                return Ok(Decided {
                    question: *question,
                    thread: thread_id,
                    decision: decision.clone(),
                });
            }
            let now = self.clock.now();
            let (thread, decision) =
                thread::decide(&current.thread, by, now, ruling.clone(), Some(id.clone()))
                    .map_err(|refusal| match refusal {
                        DecideError::Closed(Closed { by }) => DecideQuestionError::Closed { by },
                        DecideError::OnlyProposes(OnlyProposes { by }) => {
                            DecideQuestionError::OnlyProposes { by }
                        }
                    })?;
            let (answered, items) = if repeated {
                (*question, Vec::new())
            } else {
                let noted = stored
                    .item
                    .answer(&question, by, now, answer)
                    .map_err(refused)?;
                let change = noted.change(stored.revision);
                (noted.question, vec![change])
            };
            let change = ThreadChange {
                thread,
                expected: Some(current.revision),
            };
            match self.store.write_thread(&change, &items).await {
                Ok(()) => {
                    return Ok(Decided {
                        question: answered,
                        thread: thread_id,
                        decision,
                    });
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(DecideQuestionError::Unavailable(fault));
                }
            }
        }
        Err(DecideQuestionError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> DecideQuestionError {
    match error {
        ItemStoreError::Unavailable(fault) => DecideQuestionError::Unavailable(fault),
    }
}

fn refused(settled: Settled) -> DecideQuestionError {
    match settled {
        Settled::Answered { by } => DecideQuestionError::AlreadyAnswered { by },
        Settled::Withdrawn { by } => DecideQuestionError::Withdrawn { by },
    }
}
