use plumage_backend_domain::{Closed, thread};
use plumage_kernel::{Fault, PlumeName, Thread, ThreadFiling, ThreadId};

use crate::ThreadStore;
use crate::rewrite::{Failed, Rewrite, rewrite};

#[derive(Debug, thiserror::Error)]
pub enum FileThreadError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Names and files a thread: its title, tags, repo and the repos work drafted in it reads. A
/// person or its designer may, since none of it reaches the board. Its id stays. Drafts sent from
/// then on read the new repos, unless a draft names its own; items already on the board keep
/// theirs. Filing it as it is changes nothing.
pub struct FileThread<'a, S> {
    pub store: &'a S,
}

impl<S: ThreadStore> FileThread<'_, S> {
    pub async fn run(
        &self,
        id: &ThreadId,
        filing: &ThreadFiling,
    ) -> Result<Thread, FileThreadError> {
        rewrite(self.store, id, |current| {
            let changed = thread::file(current, filing)?;
            if &changed == current {
                return Ok(Rewrite::Unchanged(changed));
            }
            Ok(Rewrite::thread(changed.clone(), changed))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => FileThreadError::NotFound,
            Failed::Refused(Closed { by }) => FileThreadError::Closed { by },
            Failed::Contended => FileThreadError::Contended,
            Failed::Unavailable(fault) => FileThreadError::Unavailable(fault),
        })
    }
}
