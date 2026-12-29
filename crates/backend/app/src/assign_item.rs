use plumage_backend_domain::{Assignee, Backlog, Item, Lease};
use plumage_kernel::{Fault, PlumePresence, PlumeRole};

use crate::following::follow;
use crate::signed_designs::signed_off_designs;
use crate::{
    ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, PresenceStore, TakeError,
    UsageStore, WorkAsked,
};

#[derive(Debug, thiserror::Error)]
pub enum AssignItemError {
    #[error("other plumes kept taking the items this one could have; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Picks an item for a plume and claims it.
///
/// The roost asks on the plume's behalf when a fresh agent session calls `whoami`. A plume that
/// already holds an item gets that one back, its lease left as it was, so asking again is always
/// safe. One session works on one item; the roost enforces that, not this use case. `None` means
/// nothing on the board is for this plume now. Asking is also how people see which plumes are
/// around and which repos some roost has, so the plume and its repos are noted every time.
pub struct AssignItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: Lease,
}

impl<S: ItemStore + PresenceStore + ChatStore + UsageStore, C: Clock> AssignItem<'_, S, C> {
    pub async fn run(&self, assignee: &Assignee) -> Result<Option<Item>, AssignItemError> {
        let at = self.clock.now();
        let asked: Vec<WorkAsked> = assignee
            .repos
            .iter()
            .map(|repo| WorkAsked {
                repo: repo.clone(),
                at,
            })
            .collect();
        let presence = PlumePresence {
            plume: assignee.plume.clone(),
            role: PlumeRole::Builder,
            repos: assignee.repos.clone(),
            tags: assignee.tags.clone(),
            asked_at: at,
            craft: assignee.craft.clone(),
        };
        self.store
            .note_plume(&presence)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| AssignItemError::Unavailable(fault))?;
        self.store
            .asked_for_work(&asked)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| AssignItemError::Unavailable(fault))?;
        for _ in 0..MAX_ATTEMPTS {
            let stored = self.store.list().await.map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => AssignItemError::Unavailable(fault),
            })?;
            let now = self.clock.now();
            let signed_off = Box::pin(signed_off_designs(
                self.store,
                stored.iter().map(|stored| &stored.item),
            ))
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| AssignItemError::Unavailable(fault))?;
            let backlog = Backlog::new(stored.iter().map(|stored| &stored.item), now)
                .with_signed_off(signed_off);
            if let Some(held) = backlog.held_by(&assignee.plume) {
                return Ok(Some(held.clone()));
            }
            let mut offers: Vec<_> = stored
                .iter()
                .filter_map(|stored| {
                    backlog
                        .offer(&stored.item, assignee, self.lease)
                        .map(|offer| (offer, stored.revision))
                })
                .collect();
            if offers.is_empty() {
                return Ok(None);
            }
            offers.sort_by(|(a, _), (b, _)| a.rank.cmp(&b.rank));
            for (offer, revision) in offers {
                let item = offer.claimed;
                match self.store.take(&item, &assignee.plume, now, revision).await {
                    Ok(()) => {
                        let before = stored.iter().find(|stored| stored.item.name == item.name);
                        follow(self.store, now, before.map(|stored| &stored.item), &item)
                            .await
                            .map_err(|ItemStoreError::Unavailable(fault)| {
                                AssignItemError::Unavailable(fault)
                            })?;
                        return Ok(Some(item));
                    }
                    Err(TakeError::Stale) => {}
                    Err(TakeError::AlreadyHolding) => break,
                    Err(TakeError::Unavailable(fault)) => {
                        return Err(AssignItemError::Unavailable(fault));
                    }
                }
            }
        }
        Err(AssignItemError::Contended)
    }
}
