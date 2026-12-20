use std::collections::BTreeSet;

use plumage_backend_domain::{DraftError, UnknownDecision, thread};
use plumage_kernel::{DecisionId, DraftItem, Fault, ItemName, PlumeName, Thread, ThreadId};

use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{ItemStore, ItemStoreError, ThreadStore};

#[derive(Debug, thiserror::Error)]
pub enum DraftWorkError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("this thread has no decision {0}")]
    UnknownDecision(DecisionId),
    #[error("{0} is on the board already, and its draft cannot change")]
    AlreadySent(ItemName),
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor drafted in this thread")]
    UnknownNeed(ItemName),
    #[error(
        "the big-picture thread drafts no work; start a feature thread that follows its decisions"
    )]
    BigPicture,
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Drafts a work item in a thread, or puts a new draft in the place of the one with its name. It
/// carries out one of the thread's decisions, and may need items on the board or other drafts.
pub struct DraftWork<'a, S> {
    pub store: &'a S,
}

impl<S: ItemStore + ThreadStore> DraftWork<'_, S> {
    pub async fn run(&self, id: &ThreadId, draft: &DraftItem) -> Result<Thread, DraftWorkError> {
        let on_board = on_board(self.store).await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => DraftWorkError::Unavailable(fault),
        })?;
        rewrite(self.store, id, |current| {
            if current.drafts.contains(draft) {
                return Ok(Rewrite::Unchanged(current.clone()));
            }
            let drafted = thread::draft(current, draft.clone(), &on_board)?;
            Ok(Rewrite::thread(drafted.clone(), drafted))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => DraftWorkError::NotFound,
            Failed::Refused(refusal) => match refusal {
                DraftError::Closed(closed) => DraftWorkError::Closed { by: closed.by },
                DraftError::UnknownDecision(UnknownDecision(decision)) => {
                    DraftWorkError::UnknownDecision(decision)
                }
                DraftError::AlreadySent(name) => DraftWorkError::AlreadySent(name),
                DraftError::NameTaken(name) => DraftWorkError::NameTaken(name),
                DraftError::UnknownNeed(name) => DraftWorkError::UnknownNeed(name),
                DraftError::BigPicture(_) => DraftWorkError::BigPicture,
            },
            Failed::Contended => DraftWorkError::Contended,
            Failed::Unavailable(fault) => DraftWorkError::Unavailable(fault),
        })
    }
}

pub async fn on_board<S: ItemStore>(store: &S) -> Result<BTreeSet<ItemName>, ItemStoreError> {
    let listed = store.list().await?;
    Ok(listed.into_iter().map(|stored| stored.item.name).collect())
}
