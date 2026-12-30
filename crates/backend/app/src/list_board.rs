use plumage_backend_domain::{Backlog, Item, ItemState, Listing, RepoGap};
use std::collections::{BTreeMap, BTreeSet};

use plumage_kernel::{Fault, ItemName, ProjectId, Remark, RepoName, UnixMillis};

use crate::signed_designs::signed_off_designs;
use crate::{ChatStore, Clock, ItemStore, ItemStoreError, PresenceStore};

/// Every item on the board, each with its state as of `now`: lapsed claims read as open, and only
/// the plumes it is still not offered to as having given it up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub now: UnixMillis,
    pub items: Vec<Item>,
    /// For each item that needs work that was withdrawn, or whose rework was, those withdrawn items.
    /// Such an item waits until a person decides what to do.
    pub waits_on_withdrawn: BTreeMap<ItemName, Vec<ItemName>>,
    /// For each item of a project that goes on, the work it needs that will not start because its
    /// project is suspended, with that project.
    pub waits_on_suspended: BTreeMap<ItemName, Vec<(ItemName, ProjectId)>>,
    /// Every work item with a passing verification.
    pub verified: BTreeSet<ItemName>,
    /// For each open item no plume can be offered for want of a repo, what is missing: it names no
    /// repo, no machine has a repo it needs, or the machines that have them are all busy.
    pub repo_gaps: BTreeMap<ItemName, RepoGap>,
    /// The items that wait for a design none of whose versions is signed off yet. Nobody is
    /// offered them until one is.
    pub awaiting_design: BTreeSet<ItemName>,
    /// The work being done now, which held-back items wait to end.
    pub in_progress: Vec<ItemName>,
    /// Finished work taken off the board after it was withdrawn because its pull request was
    /// closed. Its pull request may be reopened, which puts it back, so a roost keeps looking.
    pub removed_after_closed_pull: Vec<ItemName>,
}

#[derive(Debug, thiserror::Error)]
pub enum ListBoardError {
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

pub struct ListBoard<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + ChatStore + PresenceStore, C: Clock> ListBoard<'_, S, C> {
    pub async fn run(&self) -> Result<Board, ListBoardError> {
        let now = self.clock.now();
        let stored = self.store.list().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => ListBoardError::Unavailable(fault),
        })?;
        let asked: BTreeMap<RepoName, UnixMillis> = self
            .store
            .work_asked()
            .await
            .map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => ListBoardError::Unavailable(fault),
            })?
            .into_iter()
            .map(|seen| (seen.repo, seen.at))
            .collect();
        let signed_off = signed_off_designs(self.store, stored.iter().map(|stored| &stored.item))
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| ListBoardError::Unavailable(fault))?;
        let backlog =
            Backlog::new(stored.iter().map(|stored| &stored.item), now).with_signed_off(signed_off);
        let items = stored
            .iter()
            .map(|stored| {
                let state: ItemState = stored.item.state_at(now);
                Item {
                    state,
                    ..backlog.as_skipping(&stored.item)
                }
            })
            .collect::<Vec<Item>>();
        let waits_on_withdrawn = items
            .iter()
            .filter_map(|item| {
                let mut gone: Vec<ItemName> = item
                    .links
                    .needs
                    .iter()
                    .flat_map(|need| backlog.withdrawn_behind(need))
                    .cloned()
                    .collect();
                gone.sort();
                gone.dedup();
                (!gone.is_empty()).then(|| (item.name.clone(), gone))
            })
            .collect();
        let waits_on_suspended = items
            .iter()
            .filter_map(|item| {
                let behind = suspended_behind(&backlog, item);
                (!behind.is_empty()).then(|| (item.name.clone(), behind))
            })
            .collect();
        let verified: BTreeSet<ItemName> = items
            .iter()
            .filter(|item| backlog.has_passed_verification(&item.name))
            .map(|item| item.name.clone())
            .collect();
        let plumes = self.store.plumes().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => ListBoardError::Unavailable(fault),
        })?;
        let busy = backlog.busy_repos(&plumes);
        let free = backlog.free_repos(&plumes);
        let repo_gaps = items
            .iter()
            .filter_map(|item| {
                Some((
                    item.name.clone(),
                    backlog.repo_gap(item, &asked, &busy, &free)?,
                ))
            })
            .collect();
        let awaiting_design = items
            .iter()
            .filter(|item| backlog.awaits_design(item))
            .map(|item| item.name.clone())
            .collect();
        let removed_after_closed_pull = removed_after_closed_pull(&items);
        let items = items
            .into_iter()
            .filter(|item| item.listing == Listing::Listed)
            .collect();
        Ok(Board {
            now,
            awaiting_design,
            items,
            waits_on_withdrawn,
            waits_on_suspended,
            verified,
            repo_gaps,
            in_progress: backlog.in_progress(),
            removed_after_closed_pull,
        })
    }
}

fn removed_after_closed_pull(items: &[Item]) -> Vec<ItemName> {
    let closed = Remark::pull_request_closed();
    items
        .iter()
        .filter(|item| {
            item.listing == Listing::Removed
                && matches!(item.state, ItemState::Done(_))
                && item
                    .withdrawn
                    .as_ref()
                    .is_some_and(|withdrawal| withdrawal.reason == closed)
        })
        .map(|item| item.name.clone())
        .collect()
}

pub(crate) fn suspended_behind(backlog: &Backlog<'_>, item: &Item) -> Vec<(ItemName, ProjectId)> {
    backlog
        .suspended_behind(item)
        .into_iter()
        .map(|(name, project)| (name.clone(), project.clone()))
        .collect()
}
