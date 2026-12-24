use plumage_backend_domain::ask_designer;
use plumage_kernel::{
    ChatMessage, Fault, PlumeName, ProjectId, Prose, UnixMillis, WorkId, WorkState,
};

use crate::{ChatStore, ChatWriteError, Clock, ItemStoreError, MAX_ATTEMPTS};

#[derive(Debug, thiserror::Error)]
pub enum SayInProjectError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the work is archived; bring it back to say more in it")]
    Archived,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person says something in a project's chat, filed under one of its pieces of work, which
/// then waits for the designer to answer it unless the work is done.
pub struct SayInProject<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore, C: Clock> SayInProject<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        text: &Prose,
    ) -> Result<ChatMessage, SayInProjectError> {
        let projects = self.store.projects().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
        })?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(SayInProjectError::UnknownProject);
        }
        let stored = self
            .store
            .project_work(project)
            .await
            .map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
            })?;
        if stored
            .iter()
            .any(|found| &found.id == work && found.archived)
        {
            return Err(SayInProjectError::Archived);
        }
        let message = ChatMessage {
            work: work.clone(),
            by: by.clone(),
            at: self.clock.now(),
            text: text.clone(),
        };
        self.store
            .file_message(project, &message)
            .await
            .map_err(|error| match error {
                ChatWriteError::UnknownProject => SayInProjectError::UnknownProject,
                ChatWriteError::UnknownWork => SayInProjectError::UnknownWork,
                ChatWriteError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
                error @ (ChatWriteError::AlreadyExists | ChatWriteError::Changed) => {
                    SayInProjectError::Unavailable(Fault::new(error))
                }
            })?;
        self.mark_waiting(project, work, message.at).await?;
        Ok(message)
    }

    async fn mark_waiting(
        &self,
        project: &ProjectId,
        work: &WorkId,
        at: UnixMillis,
    ) -> Result<(), SayInProjectError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .project_work(project)
                .await
                .map_err(|error| match error {
                    ItemStoreError::Unavailable(fault) => SayInProjectError::Unavailable(fault),
                })?;
            let Some(found) = stored.iter().find(|found| &found.id == work) else {
                return Err(SayInProjectError::UnknownWork);
            };
            if found.state == WorkState::Done {
                return Ok(());
            }
            let asked = ask_designer(found, at);
            match self
                .store
                .swap_awaited(project, work, found.awaited.as_ref(), Some(&asked))
                .await
            {
                Ok(()) => return Ok(()),
                Err(ChatWriteError::Changed) => {}
                Err(ChatWriteError::UnknownProject) => {
                    return Err(SayInProjectError::UnknownProject);
                }
                Err(ChatWriteError::UnknownWork) => return Err(SayInProjectError::UnknownWork),
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(SayInProjectError::Unavailable(fault));
                }
                Err(error @ ChatWriteError::AlreadyExists) => {
                    return Err(SayInProjectError::Unavailable(Fault::new(error)));
                }
            }
        }
        Err(SayInProjectError::Unavailable(Fault::new(
            ChatWriteError::Changed,
        )))
    }
}
