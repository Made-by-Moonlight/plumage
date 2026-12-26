use plumage_backend_domain::{AnswerError, Lease, kept_wait, own_hold};
use plumage_kernel::{Fault, PlumeName, ProjectId, WorkId};

use crate::{ChatStore, ChatWriteError, Clock, ItemStoreError, MAX_ATTEMPTS};

#[derive(Debug, thiserror::Error)]
pub enum KeepChatReplyError {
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

/// Renews a designer's hold on the work it answers in, or lets go of it so that another designer
/// may take it. The work stays marked as waiting.
pub struct KeepChatReply<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: &'a Lease,
}

impl<S: ChatStore, C: Clock> KeepChatReply<'_, S, C> {
    pub async fn run(
        &self,
        plume: &PlumeName,
        project: &ProjectId,
        work: &WorkId,
        let_go: bool,
    ) -> Result<(), KeepChatReplyError> {
        let now = self.clock.now();
        for _ in 0..MAX_ATTEMPTS {
            let current = self.find(project, work).await?;
            let hold = own_hold(&current, plume).map_err(refused)?;
            let Some(awaited) = current.awaited.as_ref() else {
                return Err(KeepChatReplyError::NotAwaited);
            };
            let next = kept_wait(awaited, hold, now, self.lease, let_go);
            match self
                .store
                .swap_awaited(project, work, Some(awaited), Some(&next))
                .await
            {
                Ok(()) => return Ok(()),
                Err(ChatWriteError::Changed) => {}
                Err(ChatWriteError::UnknownProject) => {
                    return Err(KeepChatReplyError::UnknownProject);
                }
                Err(ChatWriteError::UnknownWork) => return Err(KeepChatReplyError::UnknownWork),
                Err(ChatWriteError::AlreadyExists) => {
                    return Err(KeepChatReplyError::Unavailable(Fault::new(
                        ChatWriteError::AlreadyExists,
                    )));
                }
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(KeepChatReplyError::Unavailable(fault));
                }
            }
        }
        Err(KeepChatReplyError::Contended)
    }

    async fn find(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<plumage_kernel::Work, KeepChatReplyError> {
        let projects = self.store.projects().await.map_err(unavailable)?;
        if projects.iter().all(|found| &found.id != project) {
            return Err(KeepChatReplyError::UnknownProject);
        }
        self.store
            .project_work(project)
            .await
            .map_err(unavailable)?
            .into_iter()
            .find(|found| &found.id == work)
            .ok_or(KeepChatReplyError::UnknownWork)
    }
}

fn refused(error: AnswerError) -> KeepChatReplyError {
    match error {
        AnswerError::NotAwaited => KeepChatReplyError::NotAwaited,
        AnswerError::NotHeld => KeepChatReplyError::NotHeld,
        AnswerError::HeldByOther { by } => KeepChatReplyError::HeldByOther { by },
    }
}

fn unavailable(error: ItemStoreError) -> KeepChatReplyError {
    match error {
        ItemStoreError::Unavailable(fault) => KeepChatReplyError::Unavailable(fault),
    }
}
