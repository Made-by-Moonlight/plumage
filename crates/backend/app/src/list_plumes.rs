use plumage_kernel::{Fault, PlumePresence, PlumeRole};

use crate::{ItemStoreError, PresenceStore};

#[derive(Debug, thiserror::Error)]
pub enum ListPlumesError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Every plume that asked for work, ordered by name. A designer is not a plume and is left out,
/// even where an earlier version noted it.
pub struct ListPlumes<'a, S> {
    pub store: &'a S,
}

impl<S: PresenceStore> ListPlumes<'_, S> {
    pub async fn run(&self) -> Result<Vec<PlumePresence>, ListPlumesError> {
        let noted = self
            .store
            .plumes()
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| ListPlumesError::Unavailable(fault))?;
        Ok(noted
            .into_iter()
            .filter(|seen| seen.role == PlumeRole::Builder)
            .collect())
    }
}
