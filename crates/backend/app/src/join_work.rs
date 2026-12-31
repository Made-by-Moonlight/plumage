use plumage_kernel::{Fault, NamedWork, ProjectId, WorkId, WorkRef, WorkWait, WorkWaitError};

use crate::work_waits::Labels;
use crate::{ChatStore, ChatWriteError, ItemStoreError, MAX_ATTEMPTS, WorkWaitStore};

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
    #[error("joining them makes {} wait on itself: {}", first(chain), names(chain))]
    WaitLoop { chain: Vec<NamedWork> },
    #[error("plumes kept changing what features wait on; try again")]
    Contended,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// Joins two threads of a project that are really one: every message, decision, proposal and sent
/// item of `from` moves into `into` in time order, the items on the board keep their link to
/// their decision, and `from` is gone. Nothing is lost. What `from` waits on, and what waits on
/// it, go to `into`. A join that would make a feature wait on itself, through others, is refused
/// with the features of the loop named.
pub struct JoinWork<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore + WorkWaitStore> JoinWork<'_, S> {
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
        let mut labels = Labels::new(self.store);
        for _ in 0..MAX_ATTEMPTS {
            let held = self.store.work_waits().await.map_err(unavailable)?;
            if let Err(WorkWaitError::Loop { chain }) = WorkWait::joined(&held, project, from, into)
            {
                return Err(JoinWorkError::WaitLoop {
                    chain: named(&mut labels, &chain).await?,
                });
            }
            match self.store.join_work(project, from, into).await {
                Ok(()) => return Ok(()),
                Err(ChatWriteError::Changed) => {}
                Err(ChatWriteError::UnknownProject) => return Err(JoinWorkError::UnknownProject),
                Err(ChatWriteError::UnknownWork) => return Err(JoinWorkError::UnknownWork),
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(JoinWorkError::Unavailable(fault));
                }
                Err(error @ ChatWriteError::AlreadyExists) => {
                    return Err(JoinWorkError::Unavailable(Fault::new(error)));
                }
            }
        }
        Err(JoinWorkError::Contended)
    }
}

async fn named<S: ChatStore>(
    labels: &mut Labels<'_, S>,
    chain: &[WorkRef],
) -> Result<Vec<NamedWork>, JoinWorkError> {
    let mut named = Vec::with_capacity(chain.len());
    for feature in chain {
        named.push(labels.named(feature).await.map_err(unavailable)?);
    }
    Ok(named)
}

fn first(chain: &[NamedWork]) -> String {
    chain.first().map_or_else(String::new, ToString::to_string)
}

fn names(chain: &[NamedWork]) -> String {
    chain
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(" -> ")
}

fn unavailable(error: ItemStoreError) -> JoinWorkError {
    match error {
        ItemStoreError::Unavailable(fault) => JoinWorkError::Unavailable(fault),
    }
}
