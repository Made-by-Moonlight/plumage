use std::collections::BTreeSet;

use plumage_kernel::{ItemName, ProjectId, WorkId, WorkIdeas};

use crate::{ChatStore, ItemStore, ItemStoreError};

/// The decisions, proposals and sent items of one piece of work, none if it has none yet.
pub async fn work_ideas<S: ChatStore>(
    store: &S,
    project: &ProjectId,
    work: &WorkId,
) -> Result<WorkIdeas, ItemStoreError> {
    let all = store.work_ideas(project).await?;
    Ok(all
        .into_iter()
        .find(|ideas| &ideas.work == work)
        .unwrap_or_else(|| WorkIdeas::none(work)))
}

/// The names of every item on the board, which a draft's name must not take.
pub(crate) async fn on_board<S: ItemStore>(
    store: &S,
) -> Result<BTreeSet<ItemName>, ItemStoreError> {
    let listed = store.list().await?;
    Ok(listed.into_iter().map(|stored| stored.item.name).collect())
}
