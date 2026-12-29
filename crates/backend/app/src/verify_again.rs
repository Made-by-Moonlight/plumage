use plumage_backend_domain::Backlog;
use plumage_kernel::{CommitId, Fault, ItemName, PlumeName, VerifyAgainReason};

use crate::following::{follow_changes, held};
use crate::{
    Change, ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore,
};

#[derive(Debug, thiserror::Error)]
pub enum VerifyAgainError {
    #[error("there is no item with this name")]
    NotFound,
    /// Only built work that passed its verification, was not reworked since and is not being
    /// verified now can be verified again.
    #[error("this is not work that was verified and left as it was")]
    NotVerified,
    /// The work was verified as often as it may be, so a person looks at it instead.
    #[error("this work was verified again as often as it may be")]
    TooOften,
    #[error("other plumes kept changing the board; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Work that was verified changed before it landed, so it is verified once more at the commit
/// given, and the new verification's first progress note says why. Asking again for the same
/// commit and reason names the verification opened before and changes nothing, even once it is
/// done. Work is verified at most a few times in all, so a branch that keeps changing does not
/// keep plumes verifying it. The answer names the verification.
pub struct VerifyAgain<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> VerifyAgain<'_, S, C> {
    pub async fn run(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: VerifyAgainReason,
        by: &PlumeName,
    ) -> Result<ItemName, VerifyAgainError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => VerifyAgainError::Unavailable(fault),
        };
        for _ in 0..MAX_ATTEMPTS {
            let all = self.store.list().await.map_err(unavailable)?;
            let backlog = Backlog::new(all.iter().map(|stored| &stored.item), self.clock.now());
            let opened = Backlog::verify_again_note(commit, reason);
            for verification in backlog.verifications_listed(work) {
                let detail = self.store.detail(verification).await.map_err(unavailable)?;
                let before = detail
                    .is_some_and(|detail| detail.progress.iter().any(|entry| entry.note == opened));
                if before {
                    return Ok(verification.clone());
                }
            }
            let verified = all
                .iter()
                .find(|stored| &stored.item.name == work)
                .ok_or(VerifyAgainError::NotFound)?;
            if !backlog.can_verify_again(work) {
                return Err(VerifyAgainError::NotVerified);
            }
            if backlog.verifies_too_often(work) {
                return Err(VerifyAgainError::TooOften);
            }
            let (item, entry) = backlog.verification_again(&verified.item, commit, reason, by);
            let name = item.name.clone();
            let change = Change {
                progress: Some(entry),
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
                    return Err(VerifyAgainError::Unavailable(fault));
                }
            }
        }
        Err(VerifyAgainError::Contended)
    }
}
