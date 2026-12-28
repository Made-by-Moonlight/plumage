use plumage_kernel::{DesignPreview, Fault, Line, Previewed, ProjectId};

use crate::{ChatStore, ChatWriteError, ItemStoreError};

#[derive(Debug, thiserror::Error)]
pub enum KeepPreviewError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no design with this name and version")]
    UnknownDesign,
    #[error("the designs are unavailable")]
    Unavailable(#[source] Fault),
}

/// Keeps what a roost made of one version of a design: its picture, or why there is none. Keeping
/// another for the same version replaces it.
pub struct KeepPreview<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> KeepPreview<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        preview: &DesignPreview,
    ) -> Result<(), KeepPreviewError> {
        let projects = self
            .store
            .projects()
            .await
            .map_err(|error| KeepPreviewError::Unavailable(fault_of(error)))?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(KeepPreviewError::UnknownProject);
        }
        let versions = self
            .store
            .designs(project)
            .await
            .map_err(|error| KeepPreviewError::Unavailable(fault_of(error)))?;
        let exists = versions
            .iter()
            .any(|kept| kept.name == preview.name && kept.version == preview.version);
        if !exists {
            return Err(KeepPreviewError::UnknownDesign);
        }
        self.store
            .keep_preview(project, preview)
            .await
            .map_err(|error| match error {
                ChatWriteError::UnknownProject => KeepPreviewError::UnknownProject,
                ChatWriteError::AlreadyExists
                | ChatWriteError::UnknownWork
                | ChatWriteError::Changed => KeepPreviewError::UnknownDesign,
                ChatWriteError::Unavailable(fault) => KeepPreviewError::Unavailable(fault),
            })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ListPreviewedError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the designs are unavailable")]
    Unavailable(#[source] Fault),
}

/// Lists the versions of a project's designs that have a preview.
pub struct ListPreviewed<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> ListPreviewed<'_, S> {
    pub async fn run(&self, project: &ProjectId) -> Result<Vec<Previewed>, ListPreviewedError> {
        let projects = self
            .store
            .projects()
            .await
            .map_err(|error| ListPreviewedError::Unavailable(fault_of(error)))?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(ListPreviewedError::UnknownProject);
        }
        self.store
            .previewed(project)
            .await
            .map_err(|error| ListPreviewedError::Unavailable(fault_of(error)))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReadPreviewError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("this version of the design has no preview yet")]
    NoPreview,
    #[error("the designs are unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads the preview of one version of a project's design.
pub struct ReadPreview<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> ReadPreview<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> Result<DesignPreview, ReadPreviewError> {
        let projects = self
            .store
            .projects()
            .await
            .map_err(|error| ReadPreviewError::Unavailable(fault_of(error)))?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(ReadPreviewError::UnknownProject);
        }
        self.store
            .preview(project, name, version)
            .await
            .map_err(|error| ReadPreviewError::Unavailable(fault_of(error)))?
            .ok_or(ReadPreviewError::NoPreview)
    }
}

fn fault_of(error: ItemStoreError) -> Fault {
    match error {
        ItemStoreError::Unavailable(fault) => fault,
    }
}
