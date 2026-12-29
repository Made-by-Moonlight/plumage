use plumage_kernel::{Fault, ItemName, MergeWait, StepKind};

use crate::{Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore};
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

impl<S: ItemStore + UsageStore, C: Clock> ReportMerge<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        wait: Option<MergeWait>,
    ) -> Result<(), ReportMergeError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(|error| match error {
                    ItemStoreError::Unavailable(fault) => ReportMergeError::Unavailable(fault),
                })?
                .ok_or(ReportMergeError::NotFound)?;
            let changed = match &wait {
                Some(wait) => stored
                    .item
                    .waiting_to_merge(wait.clone())
                    .map_err(|MergeWaitError::NotDoneWork| ReportMergeError::NotDoneWork)?,
                None => stored.item.merge_settled(),
            };
            if changed == stored.item {
                return Ok(());
            }
            match self.store.update(&changed, stored.revision).await {
                Ok(()) => return self.record(name, wait.is_some()).await,
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(ReportMergeError::Unavailable(fault));
                }
            }
        }
        Err(ReportMergeError::Contended)
    }
}

impl<S: ItemStore + UsageStore, C: Clock> ReportMerge<'_, S, C> {
    async fn record(&self, name: &ItemName, waits: bool) -> Result<(), ReportMergeError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => ReportMergeError::Unavailable(fault),
        };
        let now = self.clock.now();
        let person = StepKind::WaitingForPerson;
        if waits {
            return self
                .store
                .begin_step(name, person, now)
                .await
                .map_err(unavailable);
        }
        self.store
            .end_steps(name, person, now)
            .await
            .map_err(unavailable)?;
        self.store
            .begin_step(name, StepKind::Merged, now)
            .await
            .map_err(unavailable)?;
        self.store
            .end_steps(name, StepKind::Merged, now)
            .await
            .map_err(unavailable)
    }
}
