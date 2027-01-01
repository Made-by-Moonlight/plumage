use plumage_backend_domain::{ItemState, ProgressEntry, ProgressNote};
use plumage_kernel::{
    AERIE_WAKER, AnswerText, ChatMessage, Fault, ItemName, PlumeName, ProjectId, Prose, Settling,
    SpecCause, TextError, WorkId,
};

use crate::following::follow;
use crate::spec::{WriteSpecLine, WriteSpecLineError};
use crate::{
    AnswerQuestion, AnswerQuestionError, Change, ChatStore, Clock, ItemStore, ItemStoreError,
    MAX_ATTEMPTS, PresenceStore, SpecStore, UpdateError, UsageStore,
};

/// What waited on a person was not settled.
#[derive(Debug, thiserror::Error)]
pub enum SettleInChatError {
    #[error("a person did not write last in this thread, so nothing they decided can be settled")]
    NotDecidedByPerson,
    #[error("there is no item {0}")]
    UnknownItem(ItemName),
    #[error(
        "item {0} neither waits on an answer nor was given back, so there is nothing to settle"
    )]
    NothingToSettle(ItemName),
    #[error("spec lines come from an answer, and item {0} waits on no question")]
    LinesNeedAQuestion(ItemName),
    #[error("what the builder is told is at most 5,000 characters when it answers a question")]
    TooLongToAnswer(#[source] TextError),
    #[error("others kept changing the item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// The designer settles what waited on a person about one item of a thread, once the person decided
/// it there: the item's question is answered with what the builder is told, as the designer acting
/// for that person, and the spec lines the answer causes are added; or an item that builders gave
/// back is let go on, with what the builder is told as the next note in its log. Only a thread whose
/// last message is a person's can be settled, so a discussion settles nothing until they decide.
pub struct SettleInChat<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S, C> SettleInChat<'_, S, C>
where
    S: ChatStore + ItemStore + UsageStore + SpecStore + PresenceStore,
    C: Clock,
{
    pub async fn run(
        &self,
        designer: &PlumeName,
        project: &ProjectId,
        work: &WorkId,
        settling: &Settling,
    ) -> Result<(), SettleInChatError> {
        let person = self.person_last(project, work).await?;
        let for_person = designer.acting_for(&person);
        let stored = self
            .store
            .get(&settling.item)
            .await
            .map_err(unavailable)?
            .ok_or_else(|| SettleInChatError::UnknownItem(settling.item.clone()))?;
        if stored.item.links.project.as_ref() != Some(project) {
            return Err(SettleInChatError::UnknownItem(settling.item.clone()));
        }
        if let ItemState::Waiting(question) = &stored.item.state {
            let answer = AnswerText::parse(settling.told.as_str())
                .map_err(SettleInChatError::TooLongToAnswer)?;
            self.answer(&question.id, &for_person, &answer).await?;
            for line in &settling.lines {
                WriteSpecLine {
                    store: self.store,
                    clock: self.clock,
                }
                .run(
                    project,
                    work,
                    designer,
                    line,
                    &SpecCause::Answered(question.id.clone()),
                )
                .await
                .map_err(spec_unwritten)?;
            }
            return Ok(());
        }
        if !stored.item.needs_person {
            return Err(SettleInChatError::NothingToSettle(settling.item.clone()));
        }
        if !settling.lines.is_empty() {
            return Err(SettleInChatError::LinesNeedAQuestion(settling.item.clone()));
        }
        self.let_go_on(&for_person, settling).await
    }

    async fn person_last(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<PlumeName, SettleInChatError> {
        let messages = self
            .store
            .chat_messages(project, Some(work))
            .await
            .map_err(unavailable)?;
        let plumes = self.store.plumes().await.map_err(unavailable)?;
        let last: Option<&ChatMessage> = messages.last();
        match last {
            Some(message)
                if !message.by.is_acting_for()
                    && message.by.as_str() != AERIE_WAKER
                    && plumes.iter().all(|known| known.plume != message.by) =>
            {
                Ok(message.by.clone())
            }
            Some(_) | None => Err(SettleInChatError::NotDecidedByPerson),
        }
    }

    async fn answer(
        &self,
        question: &plumage_kernel::QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
    ) -> Result<(), SettleInChatError> {
        let answering = AnswerQuestion {
            store: self.store,
            clock: self.clock,
        };
        match answering.run(question, by, answer).await {
            Ok(_) => Ok(()),
            Err(
                error @ (AnswerQuestionError::NotFound
                | AnswerQuestionError::Withdrawn { .. }
                | AnswerQuestionError::AlreadyAnswered { .. }),
            ) => Err(SettleInChatError::Unavailable(Fault::new(error))),
            Err(AnswerQuestionError::Contended) => Err(SettleInChatError::Contended),
            Err(AnswerQuestionError::Unavailable(fault)) => {
                Err(SettleInChatError::Unavailable(fault))
            }
        }
    }

    async fn let_go_on(
        &self,
        by: &PlumeName,
        settling: &Settling,
    ) -> Result<(), SettleInChatError> {
        let done = Prose::parse(&format!(
            "Decided with a person in the chat: {}\n{}",
            settling.decided, settling.told
        ))
        .unwrap_or_else(|_too_long| settling.told.clone());
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(&settling.item)
                .await
                .map_err(unavailable)?
                .ok_or_else(|| SettleInChatError::UnknownItem(settling.item.clone()))?;
            let at = self.clock.now();
            let allowed = stored.item.allowed();
            let change = Change {
                progress: Some(ProgressEntry {
                    by: by.clone(),
                    at,
                    note: ProgressNote {
                        done: done.clone(),
                        learned: None,
                        left: None,
                        branch: None,
                        commit: None,
                    },
                }),
                ..Change::to(allowed.clone(), Some(stored.revision))
            };
            match self.store.apply(&[change]).await {
                Ok(()) => {
                    return follow(self.store, at, Some(&stored.item), &allowed)
                        .await
                        .map_err(unavailable);
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(SettleInChatError::Unavailable(fault));
                }
            }
        }
        Err(SettleInChatError::Contended)
    }
}

fn spec_unwritten(error: WriteSpecLineError) -> SettleInChatError {
    match error {
        WriteSpecLineError::Contended => SettleInChatError::Contended,
        WriteSpecLineError::Unavailable(fault) => SettleInChatError::Unavailable(fault),
        error @ (WriteSpecLineError::UnknownWork(_) | WriteSpecLineError::Cause(_)) => {
            SettleInChatError::Unavailable(Fault::new(error))
        }
    }
}

fn unavailable(error: ItemStoreError) -> SettleInChatError {
    match error {
        ItemStoreError::Unavailable(fault) => SettleInChatError::Unavailable(fault),
    }
}
