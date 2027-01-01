use std::collections::BTreeSet;

use plumage_backend_domain::{
    CurateError, DeleteError, Item, ItemChanges, Listing, TakenError, family_of, removal,
};
use plumage_kernel::ItemEdit;
use plumage_kernel::{Fault, ItemName, PlumeName, ProjectId, QuestionId, Remark, UnixMillis};

use crate::following::follow;
use crate::small_differences::settle_follow_ups;
use crate::{
    Change, ChatStore, Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, Revision, Stored,
    UpdateError, UsageStore,
};

/// An item was not withdrawn.
#[derive(Debug, thiserror::Error)]
pub enum WithdrawItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("{by} holds this item; withdraw it once nobody does")]
    HeldBy { by: PlumeName },
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("this item is done and merged")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// An item was not changed.
#[derive(Debug, thiserror::Error)]
pub enum EditItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("{by} holds this item; change it once nobody does")]
    HeldBy { by: PlumeName },
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("this item is done")]
    AlreadyDone,
    #[error("{by} withdrew this item")]
    Withdrawn { by: PlumeName },
    #[error("an item cannot need itself")]
    NeedsItself,
    #[error("there is no item named {0} to need")]
    UnknownLinkedItem(ItemName),
    #[error("there is no project {0}")]
    UnknownProject(ProjectId),
    #[error("a verification is finished by its verdict and has no checks")]
    ChecksOnVerification,
    #[error("a verification is judged against the outcome of its work and has none of its own")]
    OutcomeOnVerification,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// No item was deleted.
#[derive(Debug, thiserror::Error)]
pub enum DeleteItemsError {
    #[error("there is no item named {0}")]
    NotFound(ItemName),
    #[error("{item} was claimed before, so what was done on it would be lost; withdraw it instead")]
    HasHistory { item: ItemName },
    #[error("other items need {item}; delete them with it, or withdraw it instead")]
    NeededBy { item: ItemName, by: Vec<ItemName> },
    #[error("other plumes kept changing these items; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person takes an item that nobody holds off the board, with a reason. It stays to be read,
/// and whatever needs it waits. Work that is done can be withdrawn while it waits to be merged,
/// but not once it is merged. Withdrawing it again changes nothing.
pub struct WithdrawItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> WithdrawItem<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        by: &PlumeName,
        reason: &Remark,
    ) -> Result<Item, WithdrawItemError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => WithdrawItemError::Unavailable(fault),
        };
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(unavailable)?
                .ok_or(WithdrawItemError::NotFound)?;
            let now = self.clock.now();
            let withdrawn = stored
                .item
                .withdraw_item(by, now, reason)
                .map_err(|refusal| match refusal {
                    TakenError::HeldBy { by } => WithdrawItemError::HeldBy { by },
                    TakenError::AwaitsAnswer { question } => {
                        WithdrawItemError::AwaitsAnswer { question }
                    }
                    TakenError::AlreadyDone => WithdrawItemError::AlreadyDone,
                })?;
            if withdrawn == stored.item {
                return Ok(withdrawn);
            }
            match self.store.update(&withdrawn, stored.revision).await {
                Ok(()) => {
                    follow(self.store, now, Some(&stored.item), &withdrawn)
                        .await
                        .map_err(unavailable)?;
                    settle_follow_ups(self.store, by, now)
                        .await
                        .map_err(unavailable)?;
                    return Ok(withdrawn);
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(WithdrawItemError::Unavailable(fault));
                }
            }
        }
        Err(WithdrawItemError::Contended)
    }
}

/// A person changes what an item that nobody holds asks for. The change and its record on the
/// item are one write. Sending the same change again changes nothing. An edit is something new to
/// go on, so plumes that gave the item back are offered it again, and a rework that waited for
/// something new is offered again, its question withdrawn.
///
/// Changing only the project changes nothing that is asked for, so it is taken whoever holds the
/// item and even once it is done. Whatever checks, reworks or splits it moves with it, in the same
/// write.
pub struct EditItem<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + UsageStore + ChatStore, C: Clock> EditItem<'_, S, C> {
    pub async fn run(
        &self,
        name: &ItemName,
        by: &PlumeName,
        changes: &ItemChanges,
    ) -> Result<(Item, Option<ItemEdit>), EditItemError> {
        let unavailable = |error| match error {
            ItemStoreError::Unavailable(fault) => EditItemError::Unavailable(fault),
        };
        for need in changes.needs.iter().flatten().filter(|need| *need != name) {
            if self.store.get(need).await.map_err(unavailable)?.is_none() {
                return Err(EditItemError::UnknownLinkedItem(need.clone()));
            }
        }
        if let Some(project) = &changes.project {
            let projects = self.store.projects().await.map_err(unavailable)?;
            if projects.iter().all(|known| &known.id != project) {
                return Err(EditItemError::UnknownProject(project.clone()));
            }
        }
        for _ in 0..MAX_ATTEMPTS {
            let stored = self
                .store
                .get(name)
                .await
                .map_err(unavailable)?
                .ok_or(EditItemError::NotFound)?;
            let now = self.clock.now();
            let released = if changes.only_moves_it() || changes.only_holds_it() {
                None
            } else {
                stored.item.learned(by, now, &Remark::edited_instead())
            };
            let base = released.as_ref().map_or(&stored.item, |noted| &noted.item);
            let (edited, edit) = base
                .edit(by, now, changes)
                .map_err(|refusal| match refusal {
                    CurateError::Taken(TakenError::HeldBy { by }) => EditItemError::HeldBy { by },
                    CurateError::Taken(TakenError::AwaitsAnswer { question }) => {
                        EditItemError::AwaitsAnswer { question }
                    }
                    CurateError::Taken(TakenError::AlreadyDone) => EditItemError::AlreadyDone,
                    CurateError::Withdrawn { by } => EditItemError::Withdrawn { by },
                    CurateError::NeedsItself => EditItemError::NeedsItself,
                    CurateError::ChecksOnVerification => EditItemError::ChecksOnVerification,
                    CurateError::OutcomeOnVerification => EditItemError::OutcomeOnVerification,
                })?;
            let Some(edit) = edit else {
                return Ok((stored.item, None));
            };
            let change = Change {
                edit: Some(edit.clone()),
                progress: released.as_ref().map(|noted| noted.entry.clone()),
                question: released.map(|noted| noted.question),
                ..Change::to(edited.clone(), Some(stored.revision))
            };
            let mut writes = vec![change];
            if let Some(project) = &changes.project {
                writes.extend(self.moved_along(name, by, now, project).await?);
            }
            match self.store.apply(&writes).await {
                Ok(()) => {
                    follow(self.store, now, Some(&stored.item), &edited)
                        .await
                        .map_err(unavailable)?;
                    return Ok((edited, Some(edit)));
                }
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(EditItemError::Unavailable(fault));
                }
            }
        }
        Err(EditItemError::Contended)
    }

    async fn moved_along(
        &self,
        name: &ItemName,
        by: &PlumeName,
        now: UnixMillis,
        project: &ProjectId,
    ) -> Result<Vec<Change>, EditItemError> {
        let board = self.store.list().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => EditItemError::Unavailable(fault),
        })?;
        let family = family_of(name, board.iter().map(|stored| &stored.item));
        let bound = board
            .iter()
            .filter(|stored| &stored.item.name != name && family.contains(&stored.item.name));
        Ok(bound
            .filter_map(|stored| {
                let (item, edit) = stored.item.moved_to(by, now, project)?;
                Some(Change {
                    edit: Some(edit),
                    ..Change::to(item, Some(stored.revision))
                })
            })
            .collect())
    }
}

/// A person deletes items that no plume ever claimed, such as ones sent by mistake. A withdrawn
/// item that a plume once claimed leaves the board for good, and its history, questions and costs
/// are kept. Items that others need go only with those others. All of them go, or none.
pub struct DeleteItems<'a, S> {
    pub store: &'a S,
}

impl<S: ItemStore> DeleteItems<'_, S> {
    pub async fn run(&self, names: &BTreeSet<ItemName>) -> Result<(), DeleteItemsError> {
        for _ in 0..MAX_ATTEMPTS {
            let board = self.store.list().await.map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => DeleteItemsError::Unavailable(fault),
            })?;
            let mut doomed = Vec::new();
            for name in names {
                let found = board.iter().find(|stored| &stored.item.name == name);
                let stored = found.ok_or_else(|| DeleteItemsError::NotFound(name.clone()))?;
                if stored.item.listing == Listing::Listed {
                    doomed.push(stored);
                }
            }
            let items: Vec<&Item> = doomed.iter().map(|stored| &stored.item).collect();
            let going =
                removal(&items, board.iter().map(|stored| &stored.item)).map_err(|refusal| {
                    match refusal {
                        DeleteError::HasHistory { item } => DeleteItemsError::HasHistory { item },
                        DeleteError::NeededBy { item, by } => {
                            DeleteItemsError::NeededBy { item, by }
                        }
                    }
                })?;
            let (kept, deleted): (Vec<&Stored>, Vec<&Stored>) = board
                .iter()
                .filter(|stored| going.contains(&stored.item.name))
                .partition(|stored| stored.item.has_history());
            let removals: Vec<Change> = kept
                .iter()
                .map(|stored| Change::to(stored.item.removed_from_board(), Some(stored.revision)))
                .collect();
            let at: Vec<(ItemName, Revision)> = deleted
                .iter()
                .map(|stored| (stored.item.name.clone(), stored.revision))
                .collect();
            let written = self.store.delete(&removals, &at).await;
            match written {
                Ok(()) => return Ok(()),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(DeleteItemsError::Unavailable(fault));
                }
            }
        }
        Err(DeleteItemsError::Contended)
    }
}
