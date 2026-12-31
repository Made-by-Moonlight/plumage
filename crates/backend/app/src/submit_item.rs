use plumage_backend_domain::{
    Backlog, FailedVerdict, HoldError, ItemState, JudgeError, Judgement, Reviewed, SubmitError,
    Task,
};
use plumage_kernel::{
    CommitId, Fault, ItemName, PlumeName, Prose, QuestionId, Results, ResultsError, UnixMillis,
    Verdict,
};

use crate::following::{follow_changes, held};
use crate::ports::Recorded as _;
use crate::report_checks::find;
use crate::small_differences::file_on_verdict;
use crate::{
    Change, ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, Stored, UpdateError,
    UsageStore,
};

/// What a plume hands in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    /// What was built and tried, or the reasons for the verdict, point by point.
    pub summary: Prose,
    /// The commit that was built, or the one the verdict is about.
    pub final_commit: Option<CommitId>,
    /// A verification needs one and work must not have one.
    pub verdict: Option<Verdict>,
    /// A verdict is given with a result for each point to judge, and a fault that belongs to no
    /// point if there is one. Work has none.
    pub results: Option<Results>,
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
    #[error("the results do not fit the points to judge and the verdict")]
    ResultsRefused(ResultsError),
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
/// [`crate::ReportChecks`] says its checks passed. A rework handed in at the very commit it started
/// from is not checked or verified again: the plume's claim ends and the item waits for a person,
/// with the plume's summary as its question. A verification is closed at once by its verdict, and
/// a failing one opens the rework in the same step. When the work it failed was itself a rework,
/// that next rework waits for a person, with both verdicts side by side, until something new is
/// known. Giving the same verdict again changes nothing. The answer names that rework.
pub struct SubmitItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> SubmitItem<'_, S, C> {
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
                None => (self.handed_in(&stored, plume, now, submission).await?, None),
                Some(verdict) => {
                    let judgement = Judgement {
                        verdict,
                        reasons: submission.summary.clone(),
                        commit: submission.final_commit.clone(),
                        results: submission.results.clone(),
                    };
                    match self.judged(name, plume, now, &judgement).await? {
                        Judged::Before { rework } => return Ok(rework),
                        Judged::Now { changes, rework } => (changes, rework),
                    }
                }
            };
            let before = held(self.store, &changes).await.map_err(unavailable)?;
            match self.store.apply(&changes).await {
                Ok(()) => {
                    follow_changes(self.store, now, &before, &changes)
                        .await
                        .map_err(unavailable)?;
                    if let (Task::Verify(work), Some(Verdict::Pass)) =
                        (&stored.item.task, submission.verdict)
                    {
                        file_on_verdict(self.store, work, now)
                            .await
                            .map_err(unavailable)?;
                    }
                    return Ok(rework);
                }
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
        };
        let (item, result) = stored
            .item
            .judge(plume, now, judgement, &reviewed)
            .map_err(not_judged)?;
        let mut changes = Vec::new();
        let mut rework = None;
        if judgement.verdict == Verdict::Fail {
            let mut before = Vec::new();
            let mut judged_before = verified;
            while let Some(put_right) = backlog.reworked_by(judged_before) {
                judged_before = put_right;
                let Some(verification) = backlog.latest_verification_of(put_right) else {
                    continue;
                };
                let detail = self
                    .store
                    .detail(verification)
                    .await
                    .map_err(unavailable)?
                    .filter(|detail| match &detail.item.state {
                        ItemState::Done(completion) => completion.verdict == Some(Verdict::Fail),
                        ItemState::Open | ItemState::Waiting(_) | ItemState::Claimed(_) => false,
                    })
                    .and_then(|detail| detail.result);
                if let Some(result) = detail {
                    before.push((verification.clone(), result.summary, result.results));
                }
            }
            before.reverse();
            let earlier: Vec<FailedVerdict<'_>> = before
                .iter()
                .map(|(verification, reasons, results)| FailedVerdict {
                    verification,
                    reasons,
                    results: results.as_ref(),
                })
                .collect();
            let (item, entry) = backlog.rework_for(&work.item, name, &earlier, &result, plume);
            rework = Some(item.name.clone());
            let revision = find(&all, &item.name).map(|stored| stored.revision);
            let question = match revision {
                None => item.open_question().cloned(),
                Some(_) => None,
            };
            changes.push(Change {
                progress: Some(entry),
                question,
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

impl<S: ItemStore, C: Clock> SubmitItem<'_, S, C> {
    async fn handed_in(
        &self,
        stored: &Stored,
        plume: &PlumeName,
        now: UnixMillis,
        submission: &Submission,
    ) -> Result<Vec<Change>, SubmitItemError> {
        let changes = recorded(stored, plume, now, submission)?;
        let commit = submission.final_commit.as_ref();
        let Some(commit) = commit.filter(|_| stored.item.hands_in_unchanged(commit)) else {
            return Ok(changes);
        };
        let asked_before = self
            .store
            .detail(&stored.item.name)
            .await
            .map_err(unavailable)?
            .map_or(0, |detail| detail.questions.len());
        let handed_in = (commit, &submission.summary);
        let noted = stored
            .item
            .wait_unchanged(plume, now, handed_in, asked_before)
            .map_err(not_held)?;
        Ok(vec![noted.change(stored.revision)])
    }
}

fn recorded(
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
        JudgeError::QuestionOpen { question } => SubmitItemError::QuestionOpen { question },
        JudgeError::Results(refusal) => SubmitItemError::ResultsRefused(refusal),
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
