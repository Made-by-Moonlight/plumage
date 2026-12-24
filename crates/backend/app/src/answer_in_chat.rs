use plumage_backend_domain::{AnswerError, answered_wait, own_hold};
use plumage_kernel::{ChatMessage, Fault, PlumeName, ProjectId, Prose, WorkId};

use crate::{ChatStore, ChatWriteError, Clock, ItemStoreError, MAX_ATTEMPTS};

#[derive(Debug, thiserror::Error)]
pub enum AnswerInChatError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("nobody waits for the designer in this work")]
    NotAwaited,
    #[error("the work is not held by anyone; take it first")]
    NotHeld,
    #[error("{by} answers in this work")]
    HeldByOther { by: PlumeName },
    #[error("others kept writing in this work; try again")]
    Contended,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// The designer that holds a piece of work answers in its chat, which clears the mark that the
/// work waits for the designer. If a person wrote in it since the designer took it, the mark stays,
/// free for the next take.
pub struct AnswerInChat<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore, C: Clock> AnswerInChat<'_, S, C> {
    pub async fn run(
        &self,
        plume: &PlumeName,
        project: &ProjectId,
        work: &WorkId,
        text: &Prose,
    ) -> Result<ChatMessage, AnswerInChatError> {
        let stored = self.find(project, work).await?;
        own_hold(&stored, plume).map_err(answer_refused)?;
        let message = ChatMessage {
            work: work.clone(),
            by: plume.clone(),
            at: self.clock.now(),
            text: text.clone(),
        };
        self.store
            .file_message(project, &message)
            .await
            .map_err(written)?;
        for _ in 0..MAX_ATTEMPTS {
            let current = self.find(project, work).await?;
            let hold = own_hold(&current, plume).map_err(answer_refused)?;
            let next = current
                .awaited
                .as_ref()
                .and_then(|awaited| answered_wait(awaited, hold));
            match self
                .store
                .swap_awaited(project, work, current.awaited.as_ref(), next.as_ref())
                .await
            {
                Ok(()) => return Ok(message),
                Err(ChatWriteError::Changed) => {}
                Err(error) => return Err(written(error)),
            }
        }
        Err(AnswerInChatError::Contended)
    }

    async fn find(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<plumage_kernel::Work, AnswerInChatError> {
        let projects = self.store.projects().await.map_err(unreadable)?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(AnswerInChatError::UnknownProject);
        }
        self.store
            .project_work(project)
            .await
            .map_err(unreadable)?
            .into_iter()
            .find(|found| &found.id == work)
            .ok_or(AnswerInChatError::UnknownWork)
    }
}

fn answer_refused(error: AnswerError) -> AnswerInChatError {
    match error {
        AnswerError::NotAwaited => AnswerInChatError::NotAwaited,
        AnswerError::NotHeld => AnswerInChatError::NotHeld,
        AnswerError::HeldByOther { by } => AnswerInChatError::HeldByOther { by },
    }
}

fn unreadable(error: ItemStoreError) -> AnswerInChatError {
    match error {
        ItemStoreError::Unavailable(fault) => AnswerInChatError::Unavailable(fault),
    }
}

fn written(error: ChatWriteError) -> AnswerInChatError {
    match error {
        ChatWriteError::UnknownProject => AnswerInChatError::UnknownProject,
        ChatWriteError::UnknownWork => AnswerInChatError::UnknownWork,
        ChatWriteError::Unavailable(fault) => AnswerInChatError::Unavailable(fault),
        error @ (ChatWriteError::AlreadyExists | ChatWriteError::Changed) => {
            AnswerInChatError::Unavailable(Fault::new(error))
        }
    }
}
