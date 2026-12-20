use plumage_backend_domain::{Item, Stage, thread};
use plumage_kernel::{Fault, PlumeName, ThreadId, UnixMillis};

use crate::rewrite::thread_of;
use crate::{
    Change, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, ThreadChange, ThreadStore, UpdateError,
};

const MOST_NAMES: u32 = 100;

/// Opens a thread for questions about an item that came from no thread, named after the item, and
/// makes the changes to items with it. A name another thread has is numbered; once every number is
/// taken it is as stale as a lost race.
pub(crate) async fn open_thread_for<S: ThreadStore>(
    store: &S,
    item: &Item,
    by: &PlumeName,
    now: UnixMillis,
    items: &[Change],
) -> Result<Result<ThreadId, UpdateError>, ItemStoreError> {
    for number in 1..=MOST_NAMES {
        let id = ThreadId::from_title(item.title.as_str(), number);
        if store.thread(&id).await?.is_some() {
            continue;
        }
        let opened = ThreadChange {
            thread: thread::opened_for(id.clone(), item, by, now),
            expected: None,
        };
        return Ok(store.write_thread(&opened, items).await.map(|()| id));
    }
    Ok(Err(UpdateError::Stale))
}

#[derive(Debug, thiserror::Error)]
pub enum OpenQuestionThreadsError {
    #[error("other threads kept taking the names these could have; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Gives every open question a thread to be answered in, as questions asked before every question
/// had one: each item that came from no thread gets one, named after it. Run again, it opens
/// nothing more.
pub struct OpenQuestionThreads<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + ThreadStore, C: Clock> OpenQuestionThreads<'_, S, C> {
    /// The threads it opened.
    pub async fn run(&self) -> Result<Vec<ThreadId>, OpenQuestionThreadsError> {
        let questions = self.store.questions(0).await.map_err(unavailable)?;
        let mut opened = Vec::new();
        for question in questions {
            if let Stage::Settled(_) = question.stage() {
                continue;
            }
            if let Some(id) = self.open_one(&question.item, question.asked_by()).await? {
                opened.push(id);
            }
        }
        Ok(opened)
    }

    async fn open_one(
        &self,
        name: &plumage_kernel::ItemName,
        by: &PlumeName,
    ) -> Result<Option<ThreadId>, OpenQuestionThreadsError> {
        for _ in 0..MAX_ATTEMPTS {
            let Some(stored) = self.store.get(name).await.map_err(unavailable)? else {
                return Ok(None);
            };
            if thread_of(self.store, &stored.item)
                .await
                .map_err(unavailable)?
                .is_some()
            {
                return Ok(None);
            }
            let now = self.clock.now();
            let written = open_thread_for(self.store, &stored.item, by, now, &[])
                .await
                .map_err(unavailable)?;
            match written {
                Ok(id) => return Ok(Some(id)),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(OpenQuestionThreadsError::Unavailable(fault));
                }
            }
        }
        Err(OpenQuestionThreadsError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> OpenQuestionThreadsError {
    match error {
        ItemStoreError::Unavailable(fault) => OpenQuestionThreadsError::Unavailable(fault),
    }
}
