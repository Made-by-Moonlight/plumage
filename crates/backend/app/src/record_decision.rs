use plumage_backend_domain::{Closed, DecideError, OnlyProposes, thread};
use plumage_kernel::{Decision, Fault, PlumeName, Ruling, ThreadId};

use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{Clock, ThreadStore};

#[derive(Debug, thiserror::Error)]
pub enum RecordDecisionError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Records what a thread decided, why, and what else was considered. Recording the very same
/// decision again, as after a lost reply, gives the one recorded.
pub struct RecordDecision<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore, C: Clock> RecordDecision<'_, S, C> {
    pub async fn run(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, RecordDecisionError> {
        let now = self.clock.now();
        rewrite(self.store, id, |current| {
            let last = current.decisions.last();
            if let Some(last) = last.filter(|last| {
                last.edits.is_empty() && &last.first.by == by && &last.first.ruling == ruling
            }) {
                return Ok(Rewrite::Unchanged(last.clone()));
            }
            let (decided, decision) = thread::decide(current, by, now, ruling.clone(), None)?;
            Ok(Rewrite::thread(decided, decision))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => RecordDecisionError::NotFound,
            Failed::Refused(DecideError::Closed(Closed { by })) => {
                RecordDecisionError::Closed { by }
            }
            Failed::Refused(DecideError::OnlyProposes(OnlyProposes { by })) => {
                RecordDecisionError::OnlyProposes { by }
            }
            Failed::Contended => RecordDecisionError::Contended,
            Failed::Unavailable(fault) => RecordDecisionError::Unavailable(fault),
        })
    }
}
