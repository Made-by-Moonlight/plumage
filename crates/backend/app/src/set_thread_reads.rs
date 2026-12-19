use std::collections::BTreeSet;

use plumage_backend_domain::{Closed, thread};
use plumage_kernel::{Fault, PlumeName, RepoName, Thread, ThreadId};

use crate::ThreadStore;
use crate::rewrite::{Failed, Rewrite, rewrite};

#[derive(Debug, thiserror::Error)]
pub enum SetThreadReadsError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Sets the repos that work drafted in a thread reads, in place of those it had. Drafts sent from
/// then on read them, unless a draft names its own; items already on the board keep theirs.
/// Setting what is there already changes nothing.
pub struct SetThreadReads<'a, S> {
    pub store: &'a S,
}

impl<S: ThreadStore> SetThreadReads<'_, S> {
    pub async fn run(
        &self,
        id: &ThreadId,
        reads: &BTreeSet<RepoName>,
    ) -> Result<Thread, SetThreadReadsError> {
        rewrite(self.store, id, |current| {
            if &current.reads == reads {
                return Ok(Rewrite::Unchanged(current.clone()));
            }
            let changed = thread::read(current, reads.clone())?;
            Ok(Rewrite::thread(changed.clone(), changed))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => SetThreadReadsError::NotFound,
            Failed::Refused(Closed { by }) => SetThreadReadsError::Closed { by },
            Failed::Contended => SetThreadReadsError::Contended,
            Failed::Unavailable(fault) => SetThreadReadsError::Unavailable(fault),
        })
    }
}
