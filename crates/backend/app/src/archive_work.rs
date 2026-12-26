use plumage_kernel::{Fault, ProjectId, WorkId};

use crate::{ChatStore, ChatWriteError, ItemStoreError};

#[derive(Debug, thiserror::Error)]
pub enum ArchiveWorkError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// What archiving did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Archived {
    /// All of the work was put away.
    Done,
    /// A plume waits on a person for each of these, so nothing was put away. Archive again, saying
    /// so is meant, to archive them anyway.
    Waiting(Vec<WorkId>),
}

/// Puts pieces of a project's work away, all or none. Their messages and decisions are kept; they
/// are left out of the chat, the work list and the designer's brief until brought back or asked for.
/// A plume's question that waits on a person for some of the work is said first and nothing is
/// archived, unless the caller archives anyway. The work for other questions is never put away.
pub struct ArchiveWork<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> ArchiveWork<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        anyway: bool,
    ) -> Result<Archived, ArchiveWorkError> {
        let projects = self.store.projects().await.map_err(unavailable)?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(ArchiveWorkError::UnknownProject);
        }
        let stored = self
            .store
            .project_work(project)
            .await
            .map_err(unavailable)?;
        let mut waiting = Vec::new();
        for id in work {
            let Some(found) = stored
                .iter()
                .find(|candidate| &candidate.id == id && !candidate.id.is_other_questions())
            else {
                return Err(ArchiveWorkError::UnknownWork);
            };
            if found.waiting.is_some() && !found.archived {
                waiting.push(id.clone());
            }
        }
        if !waiting.is_empty() && !anyway {
            return Ok(Archived::Waiting(waiting));
        }
        self.store
            .set_archived(project, work, true)
            .await
            .map_err(written)?;
        Ok(Archived::Done)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RestoreWorkError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// Brings archived work back, all or none, with every message and decision as before.
pub struct RestoreWork<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> RestoreWork<'_, S> {
    pub async fn run(&self, project: &ProjectId, work: &[WorkId]) -> Result<(), RestoreWorkError> {
        let projects = self.store.projects().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => RestoreWorkError::Unavailable(fault),
        })?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(RestoreWorkError::UnknownProject);
        }
        self.store
            .set_archived(project, work, false)
            .await
            .map_err(|error| match error {
                ChatWriteError::UnknownProject => RestoreWorkError::UnknownProject,
                ChatWriteError::UnknownWork => RestoreWorkError::UnknownWork,
                ChatWriteError::Unavailable(fault) => RestoreWorkError::Unavailable(fault),
                error @ (ChatWriteError::AlreadyExists | ChatWriteError::Changed) => {
                    RestoreWorkError::Unavailable(Fault::new(error))
                }
            })
    }
}

fn unavailable(error: ItemStoreError) -> ArchiveWorkError {
    match error {
        ItemStoreError::Unavailable(fault) => ArchiveWorkError::Unavailable(fault),
    }
}

fn written(error: ChatWriteError) -> ArchiveWorkError {
    match error {
        ChatWriteError::UnknownProject => ArchiveWorkError::UnknownProject,
        ChatWriteError::UnknownWork => ArchiveWorkError::UnknownWork,
        ChatWriteError::Unavailable(fault) => ArchiveWorkError::Unavailable(fault),
        error @ (ChatWriteError::AlreadyExists | ChatWriteError::Changed) => {
            ArchiveWorkError::Unavailable(Fault::new(error))
        }
    }
}
