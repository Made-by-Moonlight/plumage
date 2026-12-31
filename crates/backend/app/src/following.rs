use plumage_backend_domain::{Item, lapsed_wait, waiting_of};
use std::collections::BTreeSet;

use plumage_kernel::{
    DesignWait, GateKind, ItemName, ProjectId, StepKind, UnixMillis, awaiting_sign_off,
};

use crate::{
    Change, ChatStore, ItemStore, ItemStoreError, UsageStore, signed_designs::signed_off_designs,
};

/// Keeps the steps of an item in line with a change that was just stored: the wait it was in
/// ends, and the wait it is in now begins. A merge that was waiting for a person and is not any
/// more is recorded as merged. An item that was just added has no `before`.
pub(crate) async fn follow<S: UsageStore + ChatStore>(
    store: &S,
    at: UnixMillis,
    before: Option<&Item>,
    after: &Item,
) -> Result<(), ItemStoreError> {
    let at = if before.is_none() { after.added_at } else { at };
    let signed = signed_off_designs(store, before.into_iter().chain([after])).await?;
    if let Some((kind, since)) = before.and_then(|item| lapsed_wait(item, &signed, at)) {
        store.begin_step(&after.name, kind, since).await?;
    }
    let was = before.and_then(|item| waiting_of(item, &signed, at));
    let is = waiting_of(after, &signed, at);
    if was != is {
        if let Some(kind) = was {
            store.end_steps(&after.name, kind, at).await?;
        }
        if let Some(kind) = is {
            store.begin_step(&after.name, kind, at).await?;
        }
    }
    let merge_settled = before.is_some_and(|item| item.merge_wait.is_some());
    if merge_settled && after.merge_wait.is_none() && after.withdrawn.is_none() {
        merged(store, &after.name, at).await?;
    }
    Ok(())
}

/// Ends the waiting for a person of every item that waited for this design, now that a version of
/// it is signed off.
pub(crate) async fn design_signed<S: ItemStore + UsageStore + ChatStore>(
    store: &S,
    at: UnixMillis,
    design: &DesignWait,
) -> Result<(), ItemStoreError> {
    let unsigned = BTreeSet::new();
    let signed = BTreeSet::from([design.clone()]);
    for stored in store.list().await? {
        let item = &stored.item;
        if item.links.design.as_ref() != Some(design) {
            continue;
        }
        let was = waiting_of(item, &unsigned, at);
        let is = waiting_of(item, &signed, at);
        if was != is {
            if let Some(kind) = was {
                store.end_steps(&item.name, kind, at).await?;
            }
            if let Some(kind) = is {
                store.begin_step(&item.name, kind, at).await?;
            }
        }
    }
    Ok(())
}

/// The designs of a project whose latest version no person has signed off since it was drawn.
pub(crate) async fn designs_awaiting<S: ChatStore>(
    store: &S,
    project: &ProjectId,
) -> Result<BTreeSet<DesignWait>, ItemStoreError> {
    let sign_offs = store.sign_offs(project).await?;
    let versions = store.designs(project).await?;
    Ok(awaiting_sign_off(&versions, &sign_offs)
        .into_iter()
        .map(|newest| DesignWait {
            project: project.clone(),
            name: newest.name,
        })
        .collect())
}

/// Puts the untaken items that waited only for the plume's work, because a person had signed off
/// their design, back to waiting for a person, now that the design was drawn again. `before` is
/// what `designs_awaiting` gave before it was drawn.
pub(crate) async fn design_drawn<S: ItemStore + UsageStore + ChatStore>(
    store: &S,
    at: UnixMillis,
    project: &ProjectId,
    before: &BTreeSet<DesignWait>,
) -> Result<(), ItemStoreError> {
    let gate_removed = store
        .merge_gates(project)
        .await?
        .is_some_and(|gates| !gates.has(GateKind::DesignSignOff));
    if gate_removed {
        return Ok(());
    }
    let signed_once: BTreeSet<_> = store
        .sign_offs(project)
        .await?
        .into_iter()
        .map(|sign_off| sign_off.name)
        .collect();
    let unsigned = BTreeSet::new();
    for design in designs_awaiting(store, project).await? {
        if before.contains(&design) || !signed_once.contains(&design.name) {
            continue;
        }
        let signed = BTreeSet::from([design.clone()]);
        for stored in store.list().await? {
            let item = &stored.item;
            if item.links.design.as_ref() != Some(&design) {
                continue;
            }
            let was = waiting_of(item, &signed, at);
            let is = waiting_of(item, &unsigned, at);
            if was != is {
                if let Some(kind) = was {
                    store.end_steps(&item.name, kind, at).await?;
                }
                if let Some(kind) = is {
                    store.begin_step(&item.name, kind, at).await?;
                }
            }
        }
    }
    Ok(())
}

/// Records that the work of an item reached the default branch, once.
pub(crate) async fn merged<S: UsageStore>(
    store: &S,
    item: &ItemName,
    at: UnixMillis,
) -> Result<(), ItemStoreError> {
    let kept = store.marked_steps(item).await?;
    if kept.iter().any(|step| step.kind == StepKind::Merged) {
        return Ok(());
    }
    store.begin_step(item, StepKind::Merged, at).await?;
    store.end_steps(item, StepKind::Merged, at).await
}

/// The items as they are stored now, for the names that `changes` write to.
pub(crate) async fn held<S: ItemStore>(
    store: &S,
    changes: &[Change],
) -> Result<Vec<Option<Item>>, ItemStoreError> {
    let mut kept = Vec::with_capacity(changes.len());
    for change in changes {
        let stored = store.get(&change.item.name).await?;
        kept.push(stored.map(|stored| stored.item));
    }
    Ok(kept)
}

/// [`follow`] for each of `changes` that was just stored, given what [`held`] saw before.
pub(crate) async fn follow_changes<S: UsageStore + ChatStore>(
    store: &S,
    at: UnixMillis,
    before: &[Option<Item>],
    changes: &[Change],
) -> Result<(), ItemStoreError> {
    for (earlier, change) in before.iter().zip(changes) {
        follow(store, at, earlier.as_ref(), &change.item).await?;
    }
    Ok(())
}
