use plumage_backend_domain::{EditError, OnlyProposes, UnknownDecision, thread};
use plumage_kernel::{Decision, DecisionId, Fault, PlumeName, Ruling};

use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{Clock, ThreadStore};

#[derive(Debug, thiserror::Error)]
pub enum EditDecisionError {
    #[error("there is no decision with this id")]
    NotFound,
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Words a decision anew. The new wording holds from now on, and every earlier one is kept and
/// shown with it, so nothing that was decided is rewritten unseen. Sending the very same edit
/// again changes nothing.
pub struct EditDecision<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore, C: Clock> EditDecision<'_, S, C> {
    pub async fn run(
        &self,
        id: &DecisionId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, EditDecisionError> {
        let now = self.clock.now();
        rewrite(self.store, id.thread(), |current| {
            let known = current
                .decision(id)
                .ok_or_else(|| EditError::UnknownDecision(UnknownDecision(id.clone())))?;
            let latest = known.latest();
            if &latest.by == by && &latest.ruling == ruling {
                return Ok(Rewrite::Unchanged(known.clone()));
            }
            let (edited, decision) = thread::edit(current, id, by, now, ruling.clone())?;
            Ok(Rewrite::thread(edited, decision))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound | Failed::Refused(EditError::UnknownDecision(_)) => {
                EditDecisionError::NotFound
            }
            Failed::Refused(EditError::OnlyProposes(OnlyProposes { by })) => {
                EditDecisionError::OnlyProposes { by }
            }
            Failed::Contended => EditDecisionError::Contended,
            Failed::Unavailable(fault) => EditDecisionError::Unavailable(fault),
        })
    }
}
