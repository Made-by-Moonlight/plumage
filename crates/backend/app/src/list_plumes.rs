use plumage_kernel::{Fault, PlumePresence};

use crate::{ItemStoreError, PresenceStore};

#[derive(Debug, thiserror::Error)]
pub enum ListPlumesError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Every plume that asked for work, builders and designers alike, ordered by name.
pub struct ListPlumes<'a, S> {
    pub store: &'a S,
}

impl<S: PresenceStore> ListPlumes<'_, S> {
    pub async fn run(&self) -> Result<Vec<PlumePresence>, ListPlumesError> {
        self.store
            .plumes()
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| ListPlumesError::Unavailable(fault))
    }
}
