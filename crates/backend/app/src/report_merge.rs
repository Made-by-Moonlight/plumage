use plumage_backend_domain::{ItemState, Task};
use plumage_kernel::{Fault, ItemName, MergeWait};

use crate::following::{follow, merged};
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
            if changed == stored.item {
                let landed = wait.is_none()
                    && stored.item.withdrawn.is_none()
                    && matches!(
                        (&stored.item.task, &stored.item.state),
                        (Task::Work, ItemState::Done(_))
                    );
                if landed {
                    merged(self.store, name, now).await.map_err(unavailable)?;
                }
                return Ok(());
            }
            match self.store.update(&changed, stored.revision).await {
                Ok(()) => {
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
