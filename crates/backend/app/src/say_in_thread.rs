use plumage_backend_domain::{Closed, thread};
use plumage_kernel::{Fault, PlumeName, Prose, Thread, ThreadId};

use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{Clock, ThreadStore};

#[derive(Debug, thiserror::Error)]
pub enum SayInThreadError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Somebody writes in an open thread.
pub struct SayInThread<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore, C: Clock> SayInThread<'_, S, C> {
    pub async fn run(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        text: &Prose,
    ) -> Result<Thread, SayInThreadError> {
        let now = self.clock.now();
        rewrite(self.store, id, |current| {
            let said = thread::say(current, by, now, text.clone())?;
            Ok(Rewrite::thread(said.clone(), said))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => SayInThreadError::NotFound,
            Failed::Refused(Closed { by }) => SayInThreadError::Closed { by },
            Failed::Contended => SayInThreadError::Contended,
            Failed::Unavailable(fault) => SayInThreadError::Unavailable(fault),
        })
    }
}
