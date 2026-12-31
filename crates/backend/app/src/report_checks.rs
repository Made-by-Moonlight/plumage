use plumage_backend_domain::{Backlog, CheckError, CheckRuns, HoldError};
use plumage_kernel::{CommitId, Fault, ItemName, PlumeName};

use crate::following::merged;
use crate::following::{follow_changes, held};
use crate::small_differences::file_on_merge;
use crate::{
    Change, ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, Stored, UpdateError,
    UsageStore,
};

/// What the board made of the results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    pub passed: bool,
    /// How many submissions in a row failed their checks while this plume held the item. Nothing
    /// stops at a limit here; whoever runs the plume decides when it is enough.
    pub failed_tries: u32,
    /// The item that asks another plume to verify the work. Only when the checks passed.
    pub verification: Option<ItemName>,
}

/// The results were not recorded.
#[derive(Debug, thiserror::Error)]
pub enum ReportChecksError {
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
    #[error("a verification is finished by its verdict and has no checks")]
    ChecksOnVerification,
    #[error("the plume has not submitted this item")]
    NotSubmitted,
    #[error("the results are about another commit than the one submitted last")]
    OtherCommit,
    #[error("the results are not for exactly the checks this item names")]
    ChecksDiffer,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Records how the checks of submitted work went, for exactly the commit that was submitted.
///
/// If all passed, the work is closed and its verification opened in the same step. For work
/// verified after merge, `merged_commit` names the exact commit the merge put on the default
/// branch, and the verification opens on it. If any failed, the plume keeps the item and may
/// submit again. The first report on a submission stands: saying it again, after an answer that
/// got lost, returns the same answer and changes nothing.
pub struct ReportChecks<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> ReportChecks<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        commit: Option<&CommitId>,
        runs: &CheckRuns,
        merged_commit: Option<&CommitId>,
    ) -> Result<CheckReport, ReportChecksError> {
        for _ in 0..MAX_ATTEMPTS {
            let all = self.store.list().await.map_err(unavailable)?;
            let stored = find(&all, name).ok_or(ReportChecksError::NotFound)?;
            let result = self
                .store
                .detail(name)
                .await
                .map_err(unavailable)?
                .ok_or(ReportChecksError::NotFound)?
                .result;
            let now = self.clock.now();
            let tested = stored
                .item
                .check(plume, now, result.as_ref(), commit, runs.clone())
                .map_err(refused)?;
            let backlog = Backlog::new(all.iter().map(|stored| &stored.item), now);
            let mut report = CheckReport {
                passed: tested.passed,
                failed_tries: tested.item.failed_tries(),
                verification: None,
            };
            if tested.known_already {
                if tested.passed {
                    report.verification = backlog.latest_verification_of(name).cloned();
                }
                return Ok(report);
            }
            let mut changes = Vec::new();
            if tested.passed {
                let verified = if tested.item.brief.verify.after_merge() {
                    merged_commit.or(commit)
                } else {
                    commit
                };
                let verification = backlog.verification_for(&tested.item, verified);
                report.verification = Some(verification.name.clone());
                let revision = find(&all, &verification.name).map(|stored| stored.revision);
                changes.push(Change::to(verification, revision));
            }
            changes.push(Change {
                result: Some(tested.result),
                ..Change::to(tested.item, Some(stored.revision))
            });
            let before = held(self.store, &changes).await.map_err(unavailable)?;
            match self.store.apply(&changes).await {
                Ok(()) => {
                    follow_changes(self.store, now, &before, &changes)
                        .await
                        .map_err(unavailable)?;
                    if tested.passed && merged_commit.is_some() {
                        file_on_merge(self.store, name, now)
                            .await
                            .map_err(unavailable)?;
                        merged(self.store, name, now).await.map_err(unavailable)?;
                    }
                    return Ok(report);
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(ReportChecksError::Unavailable(fault));
                }
            }
        }
        Err(ReportChecksError::Contended)
    }
}

pub(crate) fn find<'a>(all: &'a [Stored], name: &ItemName) -> Option<&'a Stored> {
    all.iter().find(|stored| &stored.item.name == name)
}

fn refused(refusal: CheckError) -> ReportChecksError {
    match refusal {
        CheckError::NotHeld(HoldError::NotClaimed) => ReportChecksError::NotClaimed,
        CheckError::NotHeld(HoldError::ClaimedByOther { by }) => {
            ReportChecksError::ClaimedByOther { by }
        }
        CheckError::NotHeld(HoldError::LeaseExpired) => ReportChecksError::LeaseExpired,
        CheckError::NotHeld(HoldError::AlreadyDone) => ReportChecksError::AlreadyDone,
        CheckError::ChecksOnVerification => ReportChecksError::ChecksOnVerification,
        CheckError::NotSubmitted => ReportChecksError::NotSubmitted,
        CheckError::OtherCommit => ReportChecksError::OtherCommit,
        CheckError::ChecksDiffer => ReportChecksError::ChecksDiffer,
    }
}

fn unavailable(error: ItemStoreError) -> ReportChecksError {
    match error {
        ItemStoreError::Unavailable(fault) => ReportChecksError::Unavailable(fault),
    }
}
