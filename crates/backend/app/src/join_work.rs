use plumage_kernel::{Fault, ProjectId, WorkId};

use crate::{ChatStore, ChatWriteError, ItemStoreError};

#[derive(Debug, thiserror::Error)]
pub enum JoinWorkError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("a piece of work cannot be joined into itself")]
    SameWork,
    #[error("a plume waits on a person in both pieces of work, so they cannot be joined yet")]
    BothWaiting,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// Joins two threads of a project that are really one: every message, decision, proposal and sent
/// item of `from` moves into `into` in time order, the items on the board keep their link to
/// their decision, and `from` is gone. Nothing is lost.
pub struct JoinWork<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> JoinWork<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> Result<(), JoinWorkError> {
        let projects = self.store.projects().await.map_err(unavailable)?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(JoinWorkError::UnknownProject);
        }
        if from == into {
            return Err(JoinWorkError::SameWork);
        }
        let stored = self
            .store
            .project_work(project)
            .await
            .map_err(unavailable)?;
        let find = |id: &WorkId| stored.iter().find(|candidate| &candidate.id == id);
        let (Some(gone), Some(kept)) = (find(from), find(into)) else {
            return Err(JoinWorkError::UnknownWork);
        };
        if gone.waiting.is_some() && kept.waiting.is_some() {
            return Err(JoinWorkError::BothWaiting);
        }
        self.store
            .join_work(project, from, into)
            .await
            .map_err(|error| match error {
                ChatWriteError::UnknownProject => JoinWorkError::UnknownProject,
                ChatWriteError::UnknownWork => JoinWorkError::UnknownWork,
                ChatWriteError::Unavailable(fault) => JoinWorkError::Unavailable(fault),
                error @ (ChatWriteError::AlreadyExists | ChatWriteError::Changed) => {
                    JoinWorkError::Unavailable(Fault::new(error))
                }
            })
    }
}

fn unavailable(error: ItemStoreError) -> JoinWorkError {
    match error {
        ItemStoreError::Unavailable(fault) => JoinWorkError::Unavailable(fault),
    }
}
