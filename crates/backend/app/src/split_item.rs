use std::collections::BTreeSet;

use plumage_backend_domain::{
    DefaultChecks, HoldError, Item, LinkError, NewItemError, ProgressNote, Task, check_links,
    flag_splits,
};
use plumage_kernel::{Fault, ItemName, PlumeName, ReleaseReason};

use crate::following::{follow_changes, held};
use crate::{
    Change, ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, NewItem, UpdateError,
    UsageStore,
};

#[derive(Debug, thiserror::Error)]
pub enum SplitItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("a split makes at least one item")]
    NothingToSplitInto,
    #[error("{0} is named twice in this split")]
    DuplicateName(ItemName),
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is not work; a split makes work items")]
    NotWork(ItemName),
    #[error("{0} needs an outcome: one sentence saying what is true once it is done")]
    MissingOutcome(ItemName),
    #[error("{0} names no checks, and its repo has no default checks")]
    MissingChecks(ItemName),
    #[error("there is no item named {0} to link to")]
    UnknownLinkedItem(ItemName),
    #[error("{0}")]
    Links(LinkError),
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// What a split did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Split {
    pub parent: Item,
    /// In the order they were given. Those over the split limits wait for a person to allow them.
    pub parts: Vec<Item>,
}

/// A plume breaks the item it holds into smaller items, saves its progress note and gives the item
/// back to wait for them, all in one write: either every part is on the board, the note is in the
/// log and the claim is released, or nothing changed.
///
/// Every part is work with an outcome and checks, its own or its repo's default ones. A part that
/// names no repo is about the item's own, and every part is as urgent as the item and belongs to
/// its project. Each is linked to the item it was split from, and may need the other parts or anything on the board. The
/// item needs every part, so it is offered again only once they are all finished.
pub struct SplitItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub default_checks: &'a DefaultChecks,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> SplitItem<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        parts: Vec<NewItem>,
        note: &ProgressNote,
    ) -> Result<Split, SplitItemError> {
        if parts.is_empty() {
            return Err(SplitItemError::NothingToSplitInto);
        }
        let mut names = BTreeSet::new();
        for part in &parts {
            if !names.insert(part.name.clone()) {
                return Err(SplitItemError::DuplicateName(part.name.clone()));
            }
        }
        for _ in 0..MAX_ATTEMPTS {
            let board = self.store.list().await.map_err(unavailable)?;
            let stored = board
                .iter()
                .find(|stored| &stored.item.name == name)
                .ok_or(SplitItemError::NotFound)?;
            let now = self.clock.now();
            let (logged, entry) = stored
                .item
                .log(plume, now, note.clone())
                .map_err(not_held)?;
            let mut parent = logged
                .release(plume, now, ReleaseReason::Split)
                .map_err(not_held)?;
            let mut made = Vec::with_capacity(parts.len());
            for part in &parts {
                if board.iter().any(|stored| stored.item.name == part.name) {
                    return Err(SplitItemError::NameTaken(part.name.clone()));
                }
                made.push(self.part(&stored.item, part.clone(), &names, &board)?);
            }
            let existing = board.iter().map(|stored| &stored.item);
            let made = flag_splits(made, existing.clone());
            parent
                .links
                .needs
                .extend(made.iter().map(|part| part.name.clone()));
            let touched: Vec<&Item> = made.iter().chain([&parent]).collect();
            check_links(&touched, existing).map_err(SplitItemError::Links)?;
            let mut changes = vec![Change {
                progress: Some(entry.clone()),
                ..Change::to(parent.clone(), Some(stored.revision))
            }];
            changes.extend(made.iter().cloned().map(|item| Change::to(item, None)));
            let before = held(self.store, &changes).await.map_err(unavailable)?;
            match self.store.apply(&changes).await {
                Ok(()) => {
                    follow_changes(self.store, now, &before, &changes)
                        .await
                        .map_err(unavailable)?;
                    return Ok(Split {
                        parent,
                        parts: made,
                    });
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(SplitItemError::Unavailable(fault));
                }
            }
        }
        Err(SplitItemError::Contended)
    }

    fn part(
        &self,
        parent: &Item,
        mut new: NewItem,
        siblings: &BTreeSet<ItemName>,
        board: &[crate::Stored],
    ) -> Result<Item, SplitItemError> {
        let name = new.name.clone();
        if !matches!(new.task, Task::Work) {
            return Err(SplitItemError::NotWork(name));
        }
        if new.brief.repo.is_none() {
            new.brief.repo.clone_from(&parent.brief.repo);
        }
        new.brief = self.default_checks.fill(new.brief);
        if new.brief.checks.is_empty() {
            return Err(SplitItemError::MissingChecks(name));
        }
        new.links.parent = Some(parent.name.clone());
        new.links.project.clone_from(&parent.links.project);
        for linked in new.links.items() {
            let known =
                siblings.contains(linked) || board.iter().any(|stored| &stored.item.name == linked);
            if !known {
                return Err(SplitItemError::UnknownLinkedItem(linked.clone()));
            }
        }
        let made = Item::new(
            new.name,
            new.title,
            new.task,
            new.tags,
            new.brief,
            new.links,
            self.clock.now(),
        )
        .map_err(|refusal| match refusal {
            NewItemError::MissingOutcome => SplitItemError::MissingOutcome(name),
        })?;
        Ok(Item {
            priority: parent.priority,
            ..made
        })
    }
}

fn unavailable(error: ItemStoreError) -> SplitItemError {
    match error {
        ItemStoreError::Unavailable(fault) => SplitItemError::Unavailable(fault),
    }
}

fn not_held(refusal: HoldError) -> SplitItemError {
    match refusal {
        HoldError::NotClaimed => SplitItemError::NotClaimed,
        HoldError::ClaimedByOther { by } => SplitItemError::ClaimedByOther { by },
        HoldError::LeaseExpired => SplitItemError::LeaseExpired,
        HoldError::AlreadyDone => SplitItemError::AlreadyDone,
    }
}
