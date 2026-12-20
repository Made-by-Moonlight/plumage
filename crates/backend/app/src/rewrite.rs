use plumage_backend_domain::Item;
use plumage_kernel::{Fault, Thread, ThreadId};

use crate::{
    Change, ItemStore, ItemStoreError, MAX_ATTEMPTS, ThreadChange, ThreadStore, UpdateError,
};

pub enum Rewrite<T> {
    /// The thread already says this, as after a lost reply.
    Unchanged(T),
    Write {
        thread: Box<Thread>,
        items: Vec<Change>,
        then: T,
    },
}

impl<T> Rewrite<T> {
    pub fn thread(thread: Thread, then: T) -> Self {
        Self::Write {
            thread: Box::new(thread),
            items: Vec::new(),
            then,
        }
    }
}

pub enum Failed<E> {
    NotFound,
    Refused(E),
    Contended,
    Unavailable(Fault),
}

pub fn unreadable<E>(error: ItemStoreError) -> Failed<E> {
    match error {
        ItemStoreError::Unavailable(fault) => Failed::Unavailable(fault),
    }
}

/// Reads the thread, changes it and writes it back, reading it again after losing a race.
pub async fn rewrite<S, T, E>(
    store: &S,
    id: &ThreadId,
    mut change: impl FnMut(&Thread) -> Result<Rewrite<T>, E>,
) -> Result<T, Failed<E>>
where
    S: ThreadStore,
{
    for _ in 0..MAX_ATTEMPTS {
        let stored = store
            .thread(id)
            .await
            .map_err(unreadable)?
            .ok_or(Failed::NotFound)?;
        let (thread, items, then) = match change(&stored.thread).map_err(Failed::Refused)? {
            Rewrite::Unchanged(then) => return Ok(then),
            Rewrite::Write {
                thread,
                items,
                then,
            } => (thread, items, then),
        };
        let written = ThreadChange {
            thread: *thread,
            expected: Some(stored.revision),
        };
        match store.write_thread(&written, &items).await {
            Ok(()) => return Ok(then),
            Err(UpdateError::Stale) => {}
            Err(UpdateError::Unavailable(fault)) => return Err(Failed::Unavailable(fault)),
        }
    }
    Err(Failed::Contended)
}

const MOST_ORIGINS: usize = 50;

/// The thread an item came from: the one of the decision it carries out, or of the work it
/// verifies or puts right, or else the one opened for questions about one of them.
pub async fn thread_of<S: ItemStore + ThreadStore>(
    store: &S,
    item: &Item,
) -> Result<Option<ThreadId>, ItemStoreError> {
    let mut next = item.clone();
    let mut chain = vec![item.name.clone()];
    for _ in 0..MOST_ORIGINS {
        if let Some(decision) = &next.links.decided_in {
            return Ok(Some(decision.thread().clone()));
        }
        let origin = match &next.task {
            plumage_backend_domain::Task::Verify(work) => Some(work),
            plumage_backend_domain::Task::Work => next.links.reworks.as_ref(),
        };
        let Some(origin) = origin else {
            break;
        };
        let Some(stored) = store.get(origin).await? else {
            break;
        };
        next = stored.item;
        chain.push(next.name.clone());
    }
    let threads = store.threads().await?;
    Ok(threads
        .into_iter()
        .find(|stored| {
            stored
                .thread
                .opened_for
                .as_ref()
                .is_some_and(|opened_for| chain.contains(opened_for))
        })
        .map(|stored| stored.thread.id))
}
