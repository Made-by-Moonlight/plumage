use plumage_kernel::{Fault, KeptDesign, Line, ProjectId};

use crate::{ChatStore, ItemStoreError};

#[derive(Debug, thiserror::Error)]
pub enum ReadDesignError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no design with this name and version")]
    UnknownDesign,
    #[error("the designs are unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads one version of a project's design exactly as it was kept, or its latest if no version is
/// asked for. Earlier versions stay readable after later ones are made.
pub struct ReadDesign<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> ReadDesign<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
    ) -> Result<KeptDesign, ReadDesignError> {
        let projects = self.store.projects().await.map_err(unavailable)?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(ReadDesignError::UnknownProject);
        }
        self.store
            .design(project, name, version)
            .await
            .map_err(unavailable)?
            .ok_or(ReadDesignError::UnknownDesign)
    }
}

fn unavailable(error: ItemStoreError) -> ReadDesignError {
    match error {
        ItemStoreError::Unavailable(fault) => ReadDesignError::Unavailable(fault),
    }
}
