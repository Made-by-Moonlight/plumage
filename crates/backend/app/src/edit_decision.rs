use plumage_backend_domain::{EditError, OnlyProposes, UnknownDecision, thread};
use plumage_kernel::{Decision, DecisionId, Fault, PlumeName, Remark, Ruling};

use crate::ports::Recorded as _;
use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{Change, Clock, ItemStore, ItemStoreError, ThreadStore};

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
/// shown with it, so nothing that was decided is rewritten unseen. A new wording is something new
/// to go on, so every rework of the decision that waited for something new is offered again in
/// the same write, its question withdrawn. Sending the very same edit again changes nothing.
pub struct EditDecision<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore + ItemStore, C: Clock> EditDecision<'_, S, C> {
    pub async fn run(
        &self,
        id: &DecisionId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, EditDecisionError> {
        let now = self.clock.now();
        let listed = self.store.list().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => EditDecisionError::Unavailable(fault),
        })?;
        let reworded = Remark::decision_reworded(id);
        let released: Vec<Change> = listed
            .iter()
            .filter(|stored| stored.item.links.decided_in.as_ref() == Some(id))
            .filter_map(|stored| {
                let noted = stored.item.learned(by, now, &reworded)?;
                Some(noted.change(stored.revision))
            })
            .collect();
        rewrite(self.store, id.thread(), |current| {
            let known = current
                .decision(id)
                .ok_or_else(|| EditError::UnknownDecision(UnknownDecision(id.clone())))?;
            let latest = known.latest();
            if &latest.by == by && &latest.ruling == ruling {
                return Ok(Rewrite::Unchanged(known.clone()));
            }
            let (edited, decision) = thread::edit(current, id, by, now, ruling.clone())?;
            Ok(Rewrite::Write {
                thread: Box::new(edited),
                items: released.clone(),
                then: decision,
            })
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
