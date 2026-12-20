use plumage_backend_domain::{DesignUsage, SessionUsage};
use plumage_kernel::Fault;

use crate::{ItemStore, ItemStoreError, ThreadStore, UsageStore};

#[derive(Debug, thiserror::Error)]
pub enum ReportUsageError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A roost says how many tokens a session of its plume spent on an item, as the harness reported
/// them. Saying it again replaces the earlier figure for the same run, so the last report is the
/// total. Nothing is priced here: prices are applied when the item is read, so that a change to
/// the price table changes every cost.
pub struct ReportUsage<'a, S> {
    pub store: &'a S,
}

impl<S: ItemStore + UsageStore> ReportUsage<'_, S> {
    pub async fn run(&self, usage: &SessionUsage) -> Result<(), ReportUsageError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => ReportUsageError::Unavailable(fault),
        };
        self.store
            .get(&usage.item)
            .await
            .map_err(unavailable)?
            .ok_or(ReportUsageError::NotFound)?;
        self.store.record_usage(usage).await.map_err(unavailable)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReportDesignUsageError {
    #[error("there is no design thread with this name")]
    NotFound,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A roost says how many tokens a designer's session spent in a thread, as the harness reported
/// them. It is kept on the thread, because the items it will send do not exist yet, and is only
/// split between them, or not, when an item is read.
pub struct ReportDesignUsage<'a, S> {
    pub store: &'a S,
}

impl<S: ThreadStore + UsageStore> ReportDesignUsage<'_, S> {
    pub async fn run(&self, usage: &DesignUsage) -> Result<(), ReportDesignUsageError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => ReportDesignUsageError::Unavailable(fault),
        };
        self.store
            .thread(&usage.thread)
            .await
            .map_err(unavailable)?
            .ok_or(ReportDesignUsageError::NotFound)?;
        self.store
            .record_design_usage(usage)
            .await
            .map_err(unavailable)
    }
}
