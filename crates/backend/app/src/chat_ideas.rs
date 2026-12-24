use plumage_kernel::{ProjectId, WorkId, WorkIdeas};

use crate::{ChatStore, ItemStoreError};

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
