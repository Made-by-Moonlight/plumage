use std::convert::Infallible;

use plumage_backend_domain::thread;
use plumage_kernel::{Fault, PlumeName, Thread, ThreadId};

use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{Clock, ThreadStore};

#[derive(Debug, thiserror::Error)]
pub enum CloseThreadError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Closes a thread, so nothing more is said or decided in it, or opens it again. Decisions can
/// still be edited, and items from it carry on. Doing it twice is the same as once.
pub struct CloseThread<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore, C: Clock> CloseThread<'_, S, C> {
    pub async fn run(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        close: bool,
    ) -> Result<Thread, CloseThreadError> {
        let now = self.clock.now();
        rewrite(self.store, id, |current| -> Result<_, Infallible> {
            let changed = if close {
                thread::close(current, by, now)
            } else {
                thread::reopen(current)
            };
            Ok(if &changed == current {
                Rewrite::Unchanged(changed)
            } else {
                Rewrite::thread(changed.clone(), changed)
            })
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => CloseThreadError::NotFound,
            Failed::Refused(never) => match never {},
            Failed::Contended => CloseThreadError::Contended,
            Failed::Unavailable(fault) => CloseThreadError::Unavailable(fault),
        })
    }
}
