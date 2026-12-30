use std::collections::BTreeMap;

use plumage_kernel::{
    Fault, NamedWork, ProjectId, Title, WorkRef, WorkWait, WorkWaitError, WorkWaits,
};

use crate::{ChatStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, WorkWaitStore};

pub(crate) struct Labels<'a, S> {
    store: &'a S,
    projects: BTreeMap<ProjectId, BTreeMap<plumage_kernel::WorkId, Title>>,
}

impl<'a, S: ChatStore> Labels<'a, S> {
    pub(crate) fn new(store: &'a S) -> Self {
        Self {
            store,
            projects: BTreeMap::new(),
        }
    }

    pub(crate) async fn label(
        &mut self,
        feature: &WorkRef,
    ) -> Result<Option<Title>, ItemStoreError> {
        if !self.projects.contains_key(&feature.project) {
            let work = self.store.project_work(&feature.project).await?;
            self.projects.insert(
                feature.project.clone(),
                work.into_iter().map(|work| (work.id, work.label)).collect(),
            );
        }
        Ok(self
            .projects
            .get(&feature.project)
            .and_then(|known| known.get(&feature.work))
            .cloned())
    }

    pub(crate) async fn named(&mut self, feature: &WorkRef) -> Result<NamedWork, ItemStoreError> {
        let label = self.label(feature).await?.map_or_else(
            || feature.work.to_string(),
            |title| title.as_str().to_owned(),
        );
        Ok(NamedWork {
            work: feature.clone(),
            label,
        })
    }
}

/// A link between features was not kept.
#[derive(Debug, thiserror::Error)]
pub enum AddWorkWaitError {
    #[error("there is no feature {0}")]
    UnknownWork(WorkRef),
    #[error("{0} cannot wait on itself")]
    OnItself(NamedWork),
    #[error("these links make {} wait on itself: {}", first(chain), names(chain))]
    Loop { chain: Vec<NamedWork> },
    #[error("plumes kept changing what features wait on; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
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

fn unavailable(error: ItemStoreError) -> AddWorkWaitError {
    match error {
        ItemStoreError::Unavailable(fault) => AddWorkWaitError::Unavailable(fault),
    }
}

/// Says that one feature waits for another to merge first, in the same project or in another. A
/// link that would make a feature wait on itself, straight or through others, is refused with the
/// features of the loop named. Saying a link again changes nothing.
pub struct AddWorkWait<'a, S> {
    pub store: &'a S,
}

impl<S: WorkWaitStore + ChatStore> AddWorkWait<'_, S> {
    pub async fn run(&self, wait: &WorkWait) -> Result<(), AddWorkWaitError> {
        let mut labels = Labels::new(self.store);
        for feature in [&wait.work, &wait.needs] {
            if labels.label(feature).await.map_err(unavailable)?.is_none() {
                return Err(AddWorkWaitError::UnknownWork(feature.clone()));
            }
        }
        for _ in 0..MAX_ATTEMPTS {
            let held = self.store.work_waits().await.map_err(unavailable)?;
            if held.contains(wait) {
                return Ok(());
            }
            if let Err(refused) = wait.allowed_beside(&held) {
                return Err(match refused {
                    WorkWaitError::OnItself(feature) => AddWorkWaitError::OnItself(
                        labels.named(&feature).await.map_err(unavailable)?,
                    ),
                    WorkWaitError::Loop { chain } => {
                        let mut named = Vec::with_capacity(chain.len());
                        for feature in &chain {
                            named.push(labels.named(feature).await.map_err(unavailable)?);
                        }
                        AddWorkWaitError::Loop { chain: named }
                    }
                });
            }
            match self.store.add_work_wait(wait, &held).await {
                Ok(()) => return Ok(()),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(AddWorkWaitError::Unavailable(fault));
                }
            }
        }
        Err(AddWorkWaitError::Contended)
    }
}

/// A link between features was not taken away.
#[derive(Debug, thiserror::Error)]
pub enum RemoveWorkWaitError {
    #[error("{0} does not wait on {1}")]
    NoSuchLink(WorkRef, WorkRef),
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Says that one feature no longer waits for another.
pub struct RemoveWorkWait<'a, S> {
    pub store: &'a S,
}

impl<S: WorkWaitStore> RemoveWorkWait<'_, S> {
    pub async fn run(&self, wait: &WorkWait) -> Result<(), RemoveWorkWaitError> {
        let removed = self
            .store
            .remove_work_wait(wait)
            .await
            .map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => RemoveWorkWaitError::Unavailable(fault),
            })?;
        if removed {
            Ok(())
        } else {
            Err(RemoveWorkWaitError::NoSuchLink(
                wait.work.clone(),
                wait.needs.clone(),
            ))
        }
    }
}

/// What a feature's links could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadWorkWaitsError {
    #[error("there is no feature {0}")]
    UnknownWork(WorkRef),
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

fn unreadable(error: ItemStoreError) -> ReadWorkWaitsError {
    match error {
        ItemStoreError::Unavailable(fault) => ReadWorkWaitsError::Unavailable(fault),
    }
}

/// Reads what a feature waits on and what waits on it, across projects.
pub struct ReadWorkWaits<'a, S> {
    pub store: &'a S,
}

impl<S: WorkWaitStore + ChatStore> ReadWorkWaits<'_, S> {
    pub async fn run(&self, feature: &WorkRef) -> Result<WorkWaits, ReadWorkWaitsError> {
        let mut labels = Labels::new(self.store);
        if labels.label(feature).await.map_err(unreadable)?.is_none() {
            return Err(ReadWorkWaitsError::UnknownWork(feature.clone()));
        }
        let mut held = self.store.work_waits().await.map_err(unreadable)?;
        held.sort();
        let mut waits = WorkWaits::default();
        for link in &held {
            if &link.work == feature {
                waits
                    .needs
                    .push(labels.named(&link.needs).await.map_err(unreadable)?);
            }
            if &link.needs == feature {
                waits
                    .needed_by
                    .push(labels.named(&link.work).await.map_err(unreadable)?);
            }
        }
        Ok(waits)
    }
}
