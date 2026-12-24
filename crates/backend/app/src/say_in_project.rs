use plumage_kernel::{ChatMessage, Fault, PlumeName, ProjectId, Prose, WorkId};

use crate::{ChatStore, ChatWriteError, Clock, ItemStoreError};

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

/// Somebody says something in a project's chat, filed under one of its pieces of work.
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
                ChatWriteError::AlreadyExists => {
                    SayInProjectError::Unavailable(Fault::new(ChatWriteError::AlreadyExists))
                }
            })?;
        Ok(message)
    }
}
