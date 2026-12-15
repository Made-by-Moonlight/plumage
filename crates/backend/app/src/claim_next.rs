use plumage_backend_domain::{Backlog, Item, Lease, Seeker};
use plumage_kernel::Fault;

use crate::{Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, TakeError};

#[derive(Debug, thiserror::Error)]
pub enum ClaimNextError {
    #[error("other plumes kept taking the items this one could have; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Picks a plume's next item and claims it.
///
/// A plume that holds an item gets that one back, its lease left as it was, so asking again is
/// always safe. `None` means nothing on the board is for this plume now.
pub struct ClaimNext<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: Lease,
}

impl<S: ItemStore, C: Clock> ClaimNext<'_, S, C> {
    pub async fn run(&self, seeker: &Seeker) -> Result<Option<Item>, ClaimNextError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self.store.list().await.map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => ClaimNextError::Unavailable(fault),
            })?;
            let now = self.clock.now();
            let backlog = Backlog::new(stored.iter().map(|stored| &stored.item), now);
            if let Some(held) = backlog.held_by(&seeker.plume) {
                return Ok(Some(held.clone()));
            }
            let mut offers: Vec<_> = stored
                .iter()
                .filter_map(|stored| {
                    backlog
                        .offer(&stored.item, seeker, self.lease)
                        .map(|offer| (offer, stored.revision))
                })
                .collect();
            if offers.is_empty() {
                return Ok(None);
            }
            offers.sort_by(|(a, _), (b, _)| a.rank.cmp(&b.rank));
            for (offer, revision) in offers {
                let item = offer.claimed;
                match self.store.take(&item, &seeker.plume, now, revision).await {
                    Ok(()) => return Ok(Some(item)),
                    Err(TakeError::Stale) => {}
                    Err(TakeError::AlreadyHolding) => break,
                    Err(TakeError::Unavailable(fault)) => {
                        return Err(ClaimNextError::Unavailable(fault));
                    }
                }
            }
        }
        Err(ClaimNextError::Contended)
    }
}
