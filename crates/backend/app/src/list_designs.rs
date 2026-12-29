use plumage_kernel::{DesignVersion, Fault, ProjectId};

use crate::{ChatStore, ItemStoreError};

#[derive(Debug, thiserror::Error)]
pub enum ListDesignsError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the designs are unavailable")]
    Unavailable(#[source] Fault),
}

/// Lists every version of every design of a project, by name and then version.
pub struct ListDesigns<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> ListDesigns<'_, S> {
    pub async fn run(&self, project: &ProjectId) -> Result<Vec<DesignVersion>, ListDesignsError> {
        let projects = self.store.projects().await.map_err(unavailable)?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(ListDesignsError::UnknownProject);
        }
        self.store.designs(project).await.map_err(unavailable)
    }
}

fn unavailable(error: ItemStoreError) -> ListDesignsError {
    match error {
        ItemStoreError::Unavailable(fault) => ListDesignsError::Unavailable(fault),
    }
}
