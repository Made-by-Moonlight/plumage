use plumage_backend_domain::{
    Filed, ItemState, Task, follow_ups_without_their_work, small_differences_filed,
};
use plumage_kernel::{ItemName, PlumeName, StepKind, UnixMillis, Verdict};

use crate::following::follow;
use crate::{
    ChatStore, InsertError, ItemStore, ItemStoreError, MAX_ATTEMPTS, UpdateError, UsageStore,
};

async fn landed<S: UsageStore>(store: &S, work: &ItemName) -> Result<bool, ItemStoreError> {
    Ok(store
        .marked_steps(work)
        .await?
        .iter()
        .any(|step| step.kind == StepKind::Merged))
}

/// When work reaches the default branch, files the small differences of its passing verdict, once:
/// work already recorded as merged is left alone.
pub(crate) async fn file_on_merge<S: ItemStore + UsageStore + ChatStore>(
    store: &S,
    work: &ItemName,
    at: UnixMillis,
) -> Result<(), ItemStoreError> {
    if landed(store, work).await? {
        return Ok(());
    }
    file_small_differences(store, work, at).await
}

/// When a passing verdict is given on work that already reached the default branch, files its
/// small differences. A verdict on work not merged yet is left to the merge.
pub(crate) async fn file_on_verdict<S: ItemStore + UsageStore + ChatStore>(
    store: &S,
    work: &ItemName,
    at: UnixMillis,
) -> Result<(), ItemStoreError> {
    if !landed(store, work).await? {
        return Ok(());
    }
    file_small_differences(store, work, at).await
}

/// Gathers the small visual differences the latest passing verdict of the work kept into one
/// follow-up item for each screen: an open follow-up for the screen takes them in, and otherwise a
/// new one is opened.
async fn file_small_differences<S: ItemStore + UsageStore + ChatStore>(
    store: &S,
    work: &ItemName,
    at: UnixMillis,
) -> Result<(), ItemStoreError> {
    for _ in 0..MAX_ATTEMPTS {
        let all = store.list().await?;
        let Some(built) = all.iter().find(|stored| &stored.item.name == work) else {
            return Ok(());
        };
        if !matches!(built.item.task, Task::Work) {
            return Ok(());
        }
        let passed = all
            .iter()
            .filter(|stored| {
                matches!(&stored.item.task, Task::Verify(verified) if verified == work)
                    && matches!(
                        &stored.item.state,
                        ItemState::Done(done) if done.verdict == Some(Verdict::Pass)
                    )
            })
            .max_by_key(|stored| stored.item.added_at);
        let Some(passed) = passed else {
            return Ok(());
        };
        let Some(detail) = store.detail(&passed.item.name).await? else {
            return Ok(());
        };
        let small = detail
            .result
            .iter()
            .flat_map(|result| result.results.iter())
            .flat_map(plumage_kernel::Results::small)
            .cloned()
            .collect::<Vec<_>>();
        let filed = small_differences_filed(
            &built.item,
            &small,
            all.iter().map(|stored| &stored.item),
            at,
        );
        let mut stale = false;
        for one in &filed {
            match one {
                Filed::Opened(item) => match store.insert(item).await {
                    Ok(()) => follow(store, item.added_at, None, item).await?,
                    Err(InsertError::AlreadyExists) => stale = true,
                    Err(InsertError::Unavailable(fault)) => {
                        return Err(ItemStoreError::Unavailable(fault));
                    }
                },
                Filed::Joined(item) => {
                    let Some(kept) = all.iter().find(|stored| stored.item.name == item.name) else {
                        continue;
                    };
                    match store.update(item, kept.revision).await {
                        Ok(()) => {}
                        Err(UpdateError::Stale) => stale = true,
                        Err(UpdateError::Unavailable(fault)) => {
                            return Err(ItemStoreError::Unavailable(fault));
                        }
                    }
                }
            }
        }
        if !stale {
            return Ok(());
        }
    }
    Ok(())
}

/// After work was withdrawn, takes the follow-ups that waited for it, and for nothing else, off the
/// board, and lets the ones that wait for other work too stop waiting for it.
pub(crate) async fn settle_follow_ups<S: ItemStore + UsageStore + ChatStore>(
    store: &S,
    by: &PlumeName,
    at: UnixMillis,
) -> Result<(), ItemStoreError> {
    for _ in 0..MAX_ATTEMPTS {
        let all = store.list().await?;
        let changed = follow_ups_without_their_work(all.iter().map(|stored| &stored.item), by, at);
        let mut stale = false;
        for item in &changed {
            let Some(kept) = all.iter().find(|stored| stored.item.name == item.name) else {
                continue;
            };
            match store.update(item, kept.revision).await {
                Ok(()) => follow(store, at, Some(&kept.item), item).await?,
                Err(UpdateError::Stale) => stale = true,
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(ItemStoreError::Unavailable(fault));
                }
            }
        }
        if !stale {
            return Ok(());
        }
    }
    Ok(())
}
