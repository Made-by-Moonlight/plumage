use plumage_backend_domain::HoldError;
use plumage_kernel::{Fault, ItemName, Line, Phase, PlumeName, StatusSource};

use crate::{Change, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError};

/// A status was not kept with an item.
#[derive(Debug, thiserror::Error)]
pub enum ReportStatusError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A plume says how it is going with the item it holds, or its roost says what it sees. The item
/// keeps the last thing said from each source, apart from the progress log and from each other,
/// and the lease is left as it was.
pub struct ReportStatus<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> ReportStatus<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        source: StatusSource,
        phase: Phase,
        line: &Line,
        issue: Option<&Line>,
    ) -> Result<(), ReportStatusError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(|error| match error {
                    ItemStoreError::Unavailable(fault) => ReportStatusError::Unavailable(fault),
                })?
                .ok_or(ReportStatusError::NotFound)?;
            let report = stored
                .item
                .report_status(plume, self.clock.now(), phase, line.clone(), issue.cloned())
                .map_err(|refusal| match refusal {
                    HoldError::NotClaimed => ReportStatusError::NotClaimed,
                    HoldError::ClaimedByOther { by } => ReportStatusError::ClaimedByOther { by },
                    HoldError::LeaseExpired => ReportStatusError::LeaseExpired,
                    HoldError::AlreadyDone => ReportStatusError::AlreadyDone,
                })?;
            let change = match source {
                StatusSource::Reported => Change {
                    status: Some(report),
                    ..Change::to(stored.item, Some(stored.revision))
                },
                StatusSource::Observed => Change {
                    observed: Some(report),
                    ..Change::to(stored.item, Some(stored.revision))
                },
            };
            match self.store.apply(&[change]).await {
                Ok(()) => return Ok(()),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(ReportStatusError::Unavailable(fault));
                }
            }
        }
        Err(ReportStatusError::Contended)
    }
}
