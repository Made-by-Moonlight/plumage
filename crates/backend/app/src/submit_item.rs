use plumage_backend_domain::{
    Backlog, HoldError, JudgeError, Judgement, Reviewed, SubmitError, Task,
};
use plumage_kernel::{
    CommitId, Fault, ItemName, PlumeName, Prose, QuestionId, UnixMillis, Verdict,
};

use crate::report_checks::find;
use crate::{Change, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, Stored, UpdateError};

/// What a plume hands in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    /// What was built and tried, or the reasons for the verdict, point by point.
    pub summary: Prose,
    /// The commit that was built, or the one the verdict is about.
    pub final_commit: Option<CommitId>,
    /// A verification needs one and work must not have one.
    pub verdict: Option<Verdict>,
}

/// A submission was not recorded.
#[derive(Debug, thiserror::Error)]
pub enum SubmitItemError {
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
    #[error("a verification is submitted with a verdict: pass or fail")]
    MissingVerdict,
    #[error("only a verification has a verdict")]
    VerdictOnWork,
    #[error("work in a repo is submitted with the commit to check")]
    MissingCommit,
    #[error("the work to verify is not built yet")]
    WorkNotBuilt,
    #[error("the verdict is about another commit than the one to verify")]
    OtherCommit,
    #[error("a plume cannot verify work it built")]
    OwnWork,
    #[error("{question} is still open: explain it or withdraw it first")]
    QuestionOpen { question: QuestionId },
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A plume hands in the item it holds.
///
/// Work is recorded, in place of any earlier submission, and stays claimed: it is not done until
/// [`crate::ReportChecks`] says its checks passed. A verification is closed at once by its verdict,
/// and a failing one opens the rework in the same step. Giving the same verdict again changes
/// nothing. The answer names that rework.
pub struct SubmitItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore, C: Clock> SubmitItem<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        submission: &Submission,
    ) -> Result<Option<ItemName>, SubmitItemError> {
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(unavailable)?
                .ok_or(SubmitItemError::NotFound)?;
            let now = self.clock.now();
            let (changes, rework) = match submission.verdict {
                None => (handed_in(&stored, plume, now, submission)?, None),
                Some(verdict) => {
                    let judgement = Judgement {
                        verdict,
                        reasons: submission.summary.clone(),
                        commit: submission.final_commit.clone(),
                    };
                    match self.judged(name, plume, now, &judgement).await? {
                        Judged::Before { rework } => return Ok(rework),
                        Judged::Now { changes, rework } => (changes, rework),
                    }
                }
            };
            match self.store.apply(&changes).await {
                Ok(()) => return Ok(rework),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(SubmitItemError::Unavailable(fault));
                }
            }
        }
        Err(SubmitItemError::Contended)
    }

    async fn judged(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        now: UnixMillis,
        judgement: &Judgement,
    ) -> Result<Judged, SubmitItemError> {
        let all = self.store.list().await.map_err(unavailable)?;
        let stored = find(&all, name).ok_or(SubmitItemError::NotFound)?;
        let backlog = Backlog::new(all.iter().map(|stored| &stored.item), now);
        let Task::Verify(verified) = &stored.item.task else {
            return Err(SubmitItemError::VerdictOnWork);
        };
        if stored.item.has_judged(plume, judgement.verdict) {
            let rework = match judgement.verdict {
                Verdict::Pass => None,
                Verdict::Fail => backlog.latest_rework_of(verified).cloned(),
            };
            return Ok(Judged::Before { rework });
        }
        let work = self
            .store
            .detail(verified)
            .await
            .map_err(unavailable)?
            .ok_or(SubmitItemError::WorkNotBuilt)?;
        let built = work.result.and_then(|result| result.final_commit);
        let reviewed = Reviewed {
            work: &work.item,
            commit: stored.item.brief.base_commit.as_ref().or(built.as_ref()),
            builders: backlog.builders(verified),
        };
        let (item, result) = stored
            .item
            .judge(plume, now, judgement, &reviewed)
            .map_err(not_judged)?;
        let mut changes = Vec::new();
        let mut rework = None;
        if judgement.verdict == Verdict::Fail {
            let (item, entry) = backlog.rework_for(&work.item, name, &result, plume);
            rework = Some(item.name.clone());
            let revision = find(&all, &item.name).map(|stored| stored.revision);
            changes.push(Change {
                progress: Some(entry),
                ..Change::to(item, revision)
            });
        }
        changes.push(Change {
            result: Some(result),
            ..Change::to(item, Some(stored.revision))
        });
        Ok(Judged::Now { changes, rework })
    }
}

enum Judged {
    Before {
        rework: Option<ItemName>,
    },
    Now {
        changes: Vec<Change>,
        rework: Option<ItemName>,
    },
}

fn handed_in(
    stored: &Stored,
    plume: &PlumeName,
    now: UnixMillis,
    submission: &Submission,
) -> Result<Vec<Change>, SubmitItemError> {
    let (item, result) = stored
        .item
        .submit(
            plume,
            now,
            submission.summary.clone(),
            submission.final_commit.clone(),
        )
        .map_err(|refusal| match refusal {
            SubmitError::NotHeld(refusal) => not_held(refusal),
            SubmitError::MissingVerdict => SubmitItemError::MissingVerdict,
            SubmitError::MissingCommit => SubmitItemError::MissingCommit,
            SubmitError::QuestionOpen { question } => SubmitItemError::QuestionOpen { question },
        })?;
    Ok(vec![Change {
        result: Some(result),
        ..Change::to(item, Some(stored.revision))
    }])
}

fn not_judged(refusal: JudgeError) -> SubmitItemError {
    match refusal {
        JudgeError::NotHeld(refusal) => not_held(refusal),
        JudgeError::VerdictOnWork => SubmitItemError::VerdictOnWork,
        JudgeError::WorkNotBuilt => SubmitItemError::WorkNotBuilt,
        JudgeError::OtherCommit => SubmitItemError::OtherCommit,
        JudgeError::OwnWork => SubmitItemError::OwnWork,
        JudgeError::QuestionOpen { question } => SubmitItemError::QuestionOpen { question },
    }
}

fn not_held(refusal: HoldError) -> SubmitItemError {
    match refusal {
        HoldError::NotClaimed => SubmitItemError::NotClaimed,
        HoldError::ClaimedByOther { by } => SubmitItemError::ClaimedByOther { by },
        HoldError::LeaseExpired => SubmitItemError::LeaseExpired,
        HoldError::AlreadyDone => SubmitItemError::AlreadyDone,
    }
}

fn unavailable(error: ItemStoreError) -> SubmitItemError {
    match error {
        ItemStoreError::Unavailable(fault) => SubmitItemError::Unavailable(fault),
    }
}
