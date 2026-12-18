use plumage_backend_domain::{DiscardError, thread};
use plumage_kernel::{Fault, ItemName, PlumeName, Thread, ThreadId};

use crate::ThreadStore;
use crate::rewrite::{Failed, Rewrite, rewrite};

#[derive(Debug, thiserror::Error)]
pub enum DiscardDraftError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("{0} is on the board already, and its draft cannot change")]
    AlreadySent(ItemName),
    #[error("this thread has no draft named {0}")]
    NoSuchDraft(ItemName),
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Takes a draft out of a thread before it is sent.
pub struct DiscardDraft<'a, S> {
    pub store: &'a S,
}

impl<S: ThreadStore> DiscardDraft<'_, S> {
    pub async fn run(&self, id: &ThreadId, name: &ItemName) -> Result<Thread, DiscardDraftError> {
        rewrite(self.store, id, |current| {
            let discarded = thread::discard(current, name)?;
            Ok(Rewrite::thread(discarded.clone(), discarded))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => DiscardDraftError::NotFound,
            Failed::Refused(refusal) => match refusal {
                DiscardError::Closed(closed) => DiscardDraftError::Closed { by: closed.by },
                DiscardError::AlreadySent(name) => DiscardDraftError::AlreadySent(name),
                DiscardError::NoSuchDraft(name) => DiscardDraftError::NoSuchDraft(name),
            },
            Failed::Contended => DiscardDraftError::Contended,
            Failed::Unavailable(fault) => DiscardDraftError::Unavailable(fault),
        })
    }
}
