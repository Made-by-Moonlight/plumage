use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use plumage_backend_domain::{Item, thread};
use plumage_kernel::{DesignerSeen, Fault, ItemName, Thread, UnixMillis};

use crate::list_questions::asked_about;
use crate::read_project::archived_threads;
use crate::{AskedQuestion, ChatStore, Clock, ItemStore, ItemStoreError, ThreadStore};

/// A thread with the questions plumes asked about the items that came from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadView {
    pub thread: Thread,
    /// Oldest first.
    pub questions: Vec<AskedQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Threads {
    pub now: UnixMillis,
    /// Open threads first, then closed ones, each with the one active last first.
    pub threads: Vec<ThreadView>,
    /// The designer plumes that asked for replies to write, ordered by name.
    pub designers: Vec<DesignerSeen>,
}

#[derive(Debug, thiserror::Error)]
pub enum ListThreadsError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Every design thread, with what plumes asked about its items. Threads of archived work show no
/// questions, so they are not counted.
pub struct ListThreads<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + ThreadStore + ChatStore, C: Clock> ListThreads<'_, S, C> {
    pub async fn run(&self) -> Result<Threads, ListThreadsError> {
        let now = self.clock.now();
        let threads = self.store.threads().await.map_err(unavailable)?;
        let listed = self.store.list().await.map_err(unavailable)?;
        let all: Vec<&Item> = listed.iter().map(|stored| &stored.item).collect();
        let items: BTreeMap<&ItemName, &Item> =
            all.iter().map(|item| (&item.name, *item)).collect();
        let archived = archived_threads(self.store).await.map_err(unavailable)?;
        let mut views = Vec::new();
        for stored in threads {
            let mut questions = Vec::new();
            let asked_items = if archived.contains(&stored.thread.id) {
                BTreeSet::new()
            } else {
                thread::items_from(&stored.thread, &all)
            };
            for name in asked_items {
                let detail = self.store.detail(name).await.map_err(unavailable)?;
                let asked = detail.into_iter().flat_map(|detail| detail.questions);
                questions.extend(asked.filter_map(|question| asked_about(question, &items, now)));
            }
            questions.sort_by(|a, b| {
                let key =
                    |asked: &AskedQuestion| (asked.question.opening.at, asked.question.id.clone());
                key(a).cmp(&key(b))
            });
            views.push(ThreadView {
                thread: stored.thread,
                questions,
            });
        }
        views.sort_by_key(|view| {
            (
                view.thread.closed.is_some(),
                Reverse(view.thread.last_active()),
            )
        });
        let designers = self.store.designers().await.map_err(unavailable)?;
        Ok(Threads {
            now,
            threads: views,
            designers,
        })
    }
}

fn unavailable(error: ItemStoreError) -> ListThreadsError {
    match error {
        ItemStoreError::Unavailable(fault) => ListThreadsError::Unavailable(fault),
    }
}
