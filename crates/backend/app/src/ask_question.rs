use plumage_backend_domain::{
    Asking, HoldError, Item, Question, Settled, Stage, TooLong, question_fits, thread,
};
use plumage_kernel::{Fault, ItemName, PlumeName, QuestionId, UnixMillis};

use crate::ports::Recorded;
use crate::question_threads::open_thread_for;
use crate::rewrite::thread_of;
use crate::{
    Change, Clock, Detail, ItemStore, ItemStoreError, MAX_ATTEMPTS, ThreadChange, ThreadStore,
    UpdateError,
};

/// A question was not put to a person.
#[derive(Debug, thiserror::Error)]
pub enum AskQuestionError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("this item has no question with this id")]
    UnknownQuestion,
    /// What was to be explained needs nothing more.
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    /// A person reads a short question first, and asks for more context if they need it.
    #[error(
        "the question and why it matters are over {max} characters together; say it shorter, and \
         give the detail if the person asks for more context"
    )]
    TooLong { max: usize },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A plume cannot go on with the item it holds until a person decides something, or it explains
/// the item's open question to a person who wanted more context.
///
/// The question, the note in the progress log with the saved work, and the end of the claim are
/// one write, so none of them is ever there without the others. Until the person reacts, nobody
/// can take the item. It does not count as giving up. A plume that asks the same again because it
/// did not hear the answer to its call gets the question it asked. An explanation goes on the
/// question that is open; a plume that names the one it explains never asks a new one by mistake,
/// as when a person answered meanwhile.
///
/// A person reads the question and why it matters first, so together they are short, unless the
/// plume explains the question to a person who wanted more context.
///
/// Every question is answered in a design thread: the one its item came from, which opens again if
/// it was closed, or else one opened for the item and named after it, in the same write. A
/// designer that is on in the thread looks at the question.
pub struct AskQuestion<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + ThreadStore, C: Clock> AskQuestion<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        asking: &Asking,
        explains: Option<&QuestionId>,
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
            if let Some(id) = explains {
                let question = explained(&detail, id)?;
                if question.was_put_by(plume, &asking.statement) {
                    return Ok(question.clone());
                }
                still_open(question)?;
            }
            let explaining = stored.item.to_explain.is_some();
            question_fits(&asking.statement, explaining)
                .map_err(|TooLong { max }| AskQuestionError::TooLong { max })?;
            let now = self.clock.now();
            let asked = stored.item.ask(plume, now, asking, detail.questions.len());
            let noted = match asked {
                Ok(noted) => noted,
                Err(refusal) => {
                    let last = detail.questions.into_iter().next_back();
                    return last
                        .filter(|question| question.was_put_by(plume, &asking.statement))
                        .ok_or_else(|| refused(refusal));
                }
            };
            let change = noted.change(stored.revision);
            match self.in_thread(&stored.item, plume, now, change).await? {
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

impl<S: ItemStore + ThreadStore, C: Clock> AskQuestion<'_, S, C> {
    async fn in_thread(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        change: Change,
    ) -> Result<Result<(), UpdateError>, AskQuestionError> {
        let found = thread_of(self.store, item).await.map_err(unavailable)?;
        let Some(id) = found else {
            let opened = open_thread_for(self.store, item, plume, now, &[change]).await;
            return Ok(opened.map_err(unavailable)?.map(|_id| ()));
        };
        let Some(current) = self.store.thread(&id).await.map_err(unavailable)? else {
            return Ok(self.store.apply(&[change]).await);
        };
        let asked = ThreadChange {
            thread: thread::asked_in(&current.thread, now),
            expected: Some(current.revision),
        };
        Ok(self.store.write_thread(&asked, &[change]).await)
    }
}

fn explained<'d>(detail: &'d Detail, id: &QuestionId) -> Result<&'d Question, AskQuestionError> {
    detail
        .questions
        .iter()
        .find(|question| &question.id == id)
        .ok_or(AskQuestionError::UnknownQuestion)
}

fn still_open(question: &Question) -> Result<(), AskQuestionError> {
    match question.stage() {
        Stage::AwaitsPerson | Stage::AwaitsPlume { .. } => Ok(()),
        Stage::Settled(Settled::Answered { by }) => Err(AskQuestionError::AlreadyAnswered { by }),
        Stage::Settled(Settled::Withdrawn { by }) => Err(AskQuestionError::Withdrawn { by }),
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
