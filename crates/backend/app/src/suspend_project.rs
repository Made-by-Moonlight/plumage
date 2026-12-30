use plumage_backend_domain::Item;
use plumage_kernel::{Fault, PlumeName, ProjectId, Suspension};

use crate::{
    Change, ChatStore, ChatWriteError, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS,
    PresenceStore, SuspensionWrite,
};

#[derive(Debug, thiserror::Error)]
pub enum SuspendProjectError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("{by} is a plume; only a person or the designer suspends a project")]
    NotAPersonOrDesigner { by: PlumeName },
    #[error("the project kept changing; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A suspension as it stands, and whether this request is what put the project aside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suspended {
    pub suspension: Suspension,
    pub began: bool,
}

/// Puts a project aside. No plume takes work of it any more; a piece being done is finished and
/// handed in first, unless its sessions are to end at once. Asked again it keeps who put it aside
/// and when, and can still have the sessions end.
pub struct SuspendProject<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore + PresenceStore, C: Clock> SuspendProject<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        by: &PlumeName,
        ends_sessions: bool,
    ) -> Result<Suspended, SuspendProjectError> {
        let unreadable =
            |ItemStoreError::Unavailable(fault)| SuspendProjectError::Unavailable(fault);
        if is_plume(self.store, by).await.map_err(unreadable)? {
            return Err(SuspendProjectError::NotAPersonOrDesigner { by: by.clone() });
        }
        for _ in 0..MAX_ATTEMPTS {
            let now = current(self.store, project).await.map_err(unreadable)?;
            let (next, write) = match &now {
                None => {
                    let suspension = Suspension {
                        by: by.clone(),
                        at: self.clock.now(),
                        ends_sessions,
                    };
                    (suspension.clone(), SuspensionWrite::Begin(suspension))
                }
                Some(already) if ends_sessions && !already.ends_sessions => (
                    Suspension {
                        ends_sessions,
                        ..already.clone()
                    },
                    SuspensionWrite::EndSessions,
                ),
                Some(already) => {
                    return Ok(Suspended {
                        suspension: already.clone(),
                        began: false,
                    });
                }
            };
            match self
                .store
                .write_suspension(project, now.as_ref(), &write, &[])
                .await
            {
                Ok(()) => {
                    return Ok(Suspended {
                        suspension: next,
                        began: now.is_none(),
                    });
                }
                Err(ChatWriteError::Changed) => {}
                Err(ChatWriteError::UnknownProject) => {
                    return Err(SuspendProjectError::UnknownProject);
                }
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(SuspendProjectError::Unavailable(fault));
                }
                Err(error @ (ChatWriteError::AlreadyExists | ChatWriteError::UnknownWork)) => {
                    return Err(SuspendProjectError::Unavailable(Fault::new(error)));
                }
            }
        }
        Err(SuspendProjectError::Contended)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UnsuspendProjectError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("{by} is a plume; only a person or the designer takes a project up again")]
    NotAPersonOrDesigner { by: PlumeName },
    #[error("the project's items kept changing; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Takes a project up again where it stopped: every claim, pause and wait of its items has as long
/// left as it had. Returns the suspension that ended, or `None` if the project was not put aside.
pub struct UnsuspendProject<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore + ItemStore + PresenceStore, C: Clock> UnsuspendProject<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        by: &PlumeName,
    ) -> Result<Option<Suspension>, UnsuspendProjectError> {
        if is_plume(self.store, by).await.map_err(unreadable)? {
            return Err(UnsuspendProjectError::NotAPersonOrDesigner { by: by.clone() });
        }
        for _ in 0..MAX_ATTEMPTS {
            let known = self.store.projects().await.map_err(unreadable)?;
            if known.iter().all(|one| &one.id != project) {
                return Err(UnsuspendProjectError::UnknownProject);
            }
            let Some(suspension) = current(self.store, project).await.map_err(unreadable)? else {
                return Ok(None);
            };
            let at = self.clock.now();
            let board = self.store.list().await.map_err(unreadable)?;
            let changes: Vec<Change> = board
                .iter()
                .filter(|stored| stored.item.links.project.as_ref() == Some(project))
                .filter_map(|stored| {
                    let again = stored.item.taken_up_again(at);
                    let as_stored = Item {
                        suspended: None,
                        ..stored.item.clone()
                    };
                    (again != as_stored).then(|| Change::to(again, Some(stored.revision)))
                })
                .collect();
            let write = SuspensionWrite::TakeUp { by: by.clone(), at };
            match self
                .store
                .write_suspension(project, Some(&suspension), &write, &changes)
                .await
            {
                Ok(()) => return Ok(Some(suspension)),
                Err(ChatWriteError::Changed) => {}
                Err(ChatWriteError::UnknownProject) => {
                    return Err(UnsuspendProjectError::UnknownProject);
                }
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(UnsuspendProjectError::Unavailable(fault));
                }
                Err(error @ (ChatWriteError::AlreadyExists | ChatWriteError::UnknownWork)) => {
                    return Err(UnsuspendProjectError::Unavailable(Fault::new(error)));
                }
            }
        }
        Err(UnsuspendProjectError::Contended)
    }
}

fn unreadable(error: ItemStoreError) -> UnsuspendProjectError {
    match error {
        ItemStoreError::Unavailable(fault) => UnsuspendProjectError::Unavailable(fault),
    }
}

async fn is_plume<S: PresenceStore>(store: &S, by: &PlumeName) -> Result<bool, ItemStoreError> {
    let plumes = store.plumes().await?;
    Ok(!by.is_acting_for() && plumes.iter().any(|known| &known.plume == by))
}

async fn current<S: ChatStore>(
    store: &S,
    project: &ProjectId,
) -> Result<Option<Suspension>, ItemStoreError> {
    let all = store.suspensions(project).await?;
    Ok(all
        .into_iter()
        .find(|past| past.ended.is_none())
        .map(|past| past.suspension))
}
