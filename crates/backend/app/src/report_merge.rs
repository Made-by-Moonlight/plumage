use plumage_backend_domain::{ItemState, Task};
use plumage_kernel::{Fault, ItemName, Line, MergeWait};

use crate::following::{follow, merged};
use crate::small_differences::file_on_merge;
use crate::{ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore};
use plumage_backend_domain::MergeWaitError;

#[derive(Debug, thiserror::Error)]
pub enum ReportMergeError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("only work that is done can wait to be merged")]
    NotDoneWork,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A roost says that work a verifier passed waits for a person to merge it, and why, or that its
/// pull request is merged or closed and nothing waits any more. Saying the same again changes
/// nothing.
pub struct ReportMerge<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> ReportMerge<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        wait: Option<MergeWait>,
    ) -> Result<(), ReportMergeError> {
        self.report(name, wait, &[]).await
    }

    /// Says that the work reached the default branch, and which kept pictures it changed. The
    /// first report of pictures for the work stands, so saying it again changes nothing.
    pub async fn landed(&self, name: &ItemName, pictures: &[Line]) -> Result<(), ReportMergeError> {
        self.report(name, None, pictures).await
    }

    async fn report(
        &self,
        name: &ItemName,
        wait: Option<MergeWait>,
        pictures: &[Line],
    ) -> Result<(), ReportMergeError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => ReportMergeError::Unavailable(fault),
        };
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(unavailable)?
                .ok_or(ReportMergeError::NotFound)?;
            let changed = match &wait {
                Some(wait) => stored
                    .item
                    .waiting_to_merge(wait.clone())
                    .map_err(|MergeWaitError::NotDoneWork| ReportMergeError::NotDoneWork)?,
                None => stored.item.merge_settled(),
            };
            let now = self.clock.now();
            let counts = wait.is_none()
                && stored.item.withdrawn.is_none()
                && matches!(stored.item.task, Task::Work)
                && matches!(stored.item.state, ItemState::Done(_));
            if counts && !pictures.is_empty() {
                self.store
                    .keep_pictures(name, now, pictures)
                    .await
                    .map_err(unavailable)?;
            }
            if changed == stored.item {
                let landed = wait.is_none()
                    && stored.item.withdrawn.is_none()
                    && matches!(
                        (&stored.item.task, &stored.item.state),
                        (Task::Work, ItemState::Done(_))
                    );
                if landed {
                    file_on_merge(self.store, name, now)
                        .await
                        .map_err(unavailable)?;
                    merged(self.store, name, now).await.map_err(unavailable)?;
                }
                return Ok(());
            }
            match self.store.update(&changed, stored.revision).await {
                Ok(()) => {
                    if wait.is_none()
                        && stored.item.merge_wait.is_some()
                        && changed.withdrawn.is_none()
                        && matches!(changed.task, Task::Work)
                    {
                        file_on_merge(self.store, name, now)
                            .await
                            .map_err(unavailable)?;
                    }
                    follow(self.store, now, Some(&stored.item), &changed)
                        .await
                        .map_err(unavailable)?;
                    return Ok(());
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(ReportMergeError::Unavailable(fault));
                }
            }
        }
        Err(ReportMergeError::Contended)
    }
}
