use plumage_backend_domain::{Backlog, Item, Task};
use plumage_kernel::{Decision, Fault, ItemName, RepoName, UnixMillis};

use crate::{Clock, Detail, ItemStore, ItemStoreError, ThreadStore};

/// Everything known about one item, with its state as of `now`: a lapsed claim reads as open, and
/// only the plumes it is still not offered to as having given it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemView {
    pub now: UnixMillis,
    pub detail: Detail,
    /// The decision the item carries out, as it is worded now, if it came from a design thread.
    pub decision: Option<Decision>,
    /// The items it needs that were withdrawn, so that it waits for good.
    pub waits_on_withdrawn: Vec<ItemName>,
    /// Every repo a roost needs to take the item: its own, or that of the work it verifies, and
    /// those it reads.
    pub repos: Vec<RepoWanted>,
}

/// A repo an item needs, and when some roost last asked for work in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoWanted {
    pub repo: RepoName,
    /// `None` if no roost ever did.
    pub asked_at: Option<UnixMillis>,
}

#[derive(Debug, thiserror::Error)]
pub enum GetItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads one item in full, so a plume can pick it up cold.
pub struct GetItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + ThreadStore, C: Clock> GetItem<'_, S, C> {
    pub async fn run(&self, name: &ItemName) -> Result<ItemView, GetItemError> {
        let now = self.clock.now();
        let detail = self
            .store
            .detail(name)
            .await
            .map_err(unavailable)?
            .ok_or(GetItemError::NotFound)?;
        let decision = match &detail.item.links.decided_in {
            Some(id) => self
                .store
                .thread(id.thread())
                .await
                .map_err(unavailable)?
                .and_then(|stored| stored.thread.decision(id).cloned()),
            None => None,
        };
        let mut waits_on_withdrawn = Vec::new();
        for need in &detail.item.links.needs {
            let found = self.store.get(need).await.map_err(unavailable)?;
            if found.is_some_and(|stored| stored.item.withdrawn.is_some()) {
                waits_on_withdrawn.push(need.clone());
            }
        }
        let own = match (&detail.item.brief.repo, &detail.item.task) {
            (Some(repo), _) => Some(repo.clone()),
            (None, Task::Work) => None,
            (None, Task::Verify(work)) => self
                .store
                .get(work)
                .await
                .map_err(unavailable)?
                .and_then(|stored| stored.item.brief.repo),
        };
        let asked = self.store.work_asked().await.map_err(unavailable)?;
        let reads = detail.item.brief.reads.iter();
        let read_only = reads.filter(|read| own.as_ref() != Some(*read)).cloned();
        let repos = own
            .clone()
            .into_iter()
            .chain(read_only)
            .map(|repo| RepoWanted {
                asked_at: asked
                    .iter()
                    .find(|seen| seen.repo == repo)
                    .map(|seen| seen.at),
                repo,
            })
            .collect();
        let listed = self.store.list().await.map_err(unavailable)?;
        let backlog = Backlog::new(listed.iter().map(|stored| &stored.item), now);
        let skipping = backlog.as_skipping(&detail.item);
        Ok(ItemView {
            now,
            decision,
            waits_on_withdrawn,
            repos,
            detail: Detail {
                item: Item {
                    state: detail.item.state_at(now),
                    ..skipping
                },
                ..detail
            },
        })
    }
}

fn unavailable(error: ItemStoreError) -> GetItemError {
    match error {
        ItemStoreError::Unavailable(fault) => GetItemError::Unavailable(fault),
    }
}
