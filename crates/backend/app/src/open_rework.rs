use plumage_backend_domain::Backlog;
use plumage_kernel::{CommitId, Fault, ItemName, PlumeName, Prose, ReworkReason};

use crate::following::{follow_changes, held};
use crate::{
    Change, ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore,
};

#[derive(Debug, thiserror::Error)]
pub enum OpenReworkError {
    #[error("there is no item with this name")]
    NotFound,
    /// Only built work that passed its verification and was not reworked since can be reworked
    /// this way. A failed verification opens its own rework.
    #[error("this is not work that was verified and left as it was")]
    NotVerified,
    /// The work was put right as often as it may be and still cannot land, so a person looks at
    /// it instead.
    #[error("this work was reworked as often as it may be")]
    TooOften,
    #[error("other plumes kept changing the board; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Work that was verified cannot land as it is, so a rework is opened to put it right. It starts
/// from the commit that has to be put right and its first progress note says why. Asking again
/// for the same commit and reason names the rework opened before and changes nothing, even once
/// that rework is done. A rework's progress note also holds `why`, which says which check failed
/// or what conflicts. Work that was reworked twice for this is not reworked again. The answer
/// names the rework.
pub struct OpenRework<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> OpenRework<'_, S, C> {
    pub async fn run(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: ReworkReason,
        why: &Prose,
        by: &PlumeName,
    ) -> Result<ItemName, OpenReworkError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => OpenReworkError::Unavailable(fault),
        };
        for _ in 0..MAX_ATTEMPTS {
            let all = self.store.list().await.map_err(unavailable)?;
            let backlog = Backlog::new(all.iter().map(|stored| &stored.item), self.clock.now());
            let opened = Backlog::rework_note(commit, reason);
            for rework in backlog.reworks_listed(work) {
                let detail = self.store.detail(rework).await.map_err(unavailable)?;
                let before = detail.is_some_and(|detail| {
                    detail.progress.iter().any(|entry| {
                        entry.note.done == opened.done && entry.note.commit == opened.commit
                    })
                });
                if before {
                    return Ok(rework.clone());
                }
            }
            let verified = all
                .iter()
                .find(|stored| &stored.item.name == work)
                .ok_or(OpenReworkError::NotFound)?;
            if !backlog.is_verified_and_not_reworked(work) {
                return Err(OpenReworkError::NotVerified);
            }
            if backlog.reworks_too_often(&verified.item) {
                return Err(OpenReworkError::TooOften);
            }
            let (item, entry) = backlog.rework_after(&verified.item, commit, reason, why, by);
            let name = item.name.clone();
            let question = item.open_question().cloned();
            let change = Change {
                progress: Some(entry),
                question,
                ..Change::to(item, None)
            };
            let changes = [change];
            let before = held(self.store, &changes).await.map_err(unavailable)?;
            match self.store.apply(&changes).await {
                Ok(()) => {
                    let at = self.clock.now();
                    follow_changes(self.store, at, &before, &changes)
                        .await
                        .map_err(unavailable)?;
                    return Ok(name);
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(OpenReworkError::Unavailable(fault));
                }
            }
        }
        Err(OpenReworkError::Contended)
    }
}
