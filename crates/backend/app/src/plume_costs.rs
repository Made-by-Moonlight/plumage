use plumage_backend_domain::{day_start, plume_costs};
use plumage_kernel::{Fault, ItemCost, PlumeName, UnixMillis};

use crate::{Clock, ItemStoreError, UsageStore};

#[derive(Debug, thiserror::Error)]
pub enum ListPlumeCostsError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// What each plume spent since the given instant (typically local midnight on the caller's
/// machine), summed over the runs of its sessions on items and in the chat of work that started at
/// or after it, each priced from the price table as it stands now. When `since` is `None`, counts
/// since midnight UTC of the server's clock. A plume with no run since then is not listed. Runs
/// that reported nothing are counted, not priced.
pub struct ListPlumeCosts<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: UsageStore, C: Clock> ListPlumeCosts<'_, S, C> {
    pub async fn run(
        &self,
        since: Option<UnixMillis>,
    ) -> Result<Vec<(PlumeName, ItemCost)>, ListPlumeCostsError> {
        let unavailable =
            |ItemStoreError::Unavailable(fault)| ListPlumeCostsError::Unavailable(fault);
        let since = since.unwrap_or_else(|| day_start(self.clock.now()));
        let sessions = self.store.usages_since(since).await.map_err(unavailable)?;
        let designs = self
            .store
            .design_usages_since(since)
            .await
            .map_err(unavailable)?;
        let prices = self.store.prices().await.map_err(unavailable)?;
        Ok(plume_costs(&sessions, &designs, &prices)
            .into_iter()
            .collect())
    }
}
