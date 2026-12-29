use plumage_backend_domain::sign_off_words;
use plumage_kernel::{DesignWait, Fault, Line, PlumeName, ProjectId, SignOff};

use crate::following::design_signed;
use crate::{
    ChatStore, ChatWriteError, Clock, ItemStore, ItemStoreError, PresenceStore, UsageStore,
};

#[derive(Debug, thiserror::Error)]
pub enum SignOffDesignError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no design with this name and version")]
    UnknownDesign,
    #[error("{by} is a designer or a plume; only a person signs off a design")]
    NotAPerson { by: PlumeName },
    #[error("the designs are unavailable")]
    Unavailable(#[source] Fault),
}

/// A person signs off one version of a design, or picks it from several, which takes the place of
/// the version signed off before. Without a version, it is the latest one. Plumes and designers
/// are refused: only a person decides.
pub struct SignOffDesign<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore + PresenceStore + ItemStore + UsageStore, C: Clock> SignOffDesign<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
        by: &PlumeName,
    ) -> Result<SignOff, SignOffDesignError> {
        self.refuse_plumes(by).await?;
        let projects = self.store.projects().await.map_err(unavailable)?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(SignOffDesignError::UnknownProject);
        }
        let kept = self
            .store
            .design(project, name, version)
            .await
            .map_err(unavailable)?
            .ok_or(SignOffDesignError::UnknownDesign)?;
        let sign_off = SignOff {
            name: kept.version.name,
            version: kept.version.version,
            by: by.clone(),
            at: self.clock.now(),
        };
        self.store
            .sign_off(project, &sign_off)
            .await
            .map_err(|error| match error {
                ChatWriteError::UnknownProject => SignOffDesignError::UnknownProject,
                ChatWriteError::AlreadyExists
                | ChatWriteError::UnknownWork
                | ChatWriteError::Changed => SignOffDesignError::UnknownDesign,
                ChatWriteError::Unavailable(fault) => SignOffDesignError::Unavailable(fault),
            })?;
        let signed = DesignWait {
            project: project.clone(),
            name: sign_off.name.clone(),
        };
        design_signed(self.store, sign_off.at, &signed)
            .await
            .map_err(unavailable)?;
        Ok(sign_off)
    }

    /// Signs off what a person's chat message says to, if it says to sign off or pick a design the
    /// project has. None for any other message.
    pub async fn run_words(
        &self,
        project: &ProjectId,
        by: &PlumeName,
        text: &str,
    ) -> Result<Option<SignOff>, SignOffDesignError> {
        let Some(words) = sign_off_words(text) else {
            return Ok(None);
        };
        match self.run(project, &words.name, words.version, by).await {
            Ok(sign_off) => Ok(Some(sign_off)),
            Err(SignOffDesignError::UnknownDesign) => Ok(None),
            Err(refused) => Err(refused),
        }
    }

    async fn refuse_plumes(&self, by: &PlumeName) -> Result<(), SignOffDesignError> {
        let plumes = self.store.plumes().await.map_err(unavailable)?;
        if by.is_acting_for() || plumes.iter().any(|known| &known.plume == by) {
            return Err(SignOffDesignError::NotAPerson { by: by.clone() });
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ListSignOffsError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the designs are unavailable")]
    Unavailable(#[source] Fault),
}

/// Lists the sign-off of each design of a project that has one.
pub struct ListSignOffs<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> ListSignOffs<'_, S> {
    pub async fn run(&self, project: &ProjectId) -> Result<Vec<SignOff>, ListSignOffsError> {
        let projects = self.store.projects().await.map_err(|error| match error {
            ItemStoreError::Unavailable(fault) => ListSignOffsError::Unavailable(fault),
        })?;
        if projects.iter().all(|known| &known.id != project) {
            return Err(ListSignOffsError::UnknownProject);
        }
        self.store
            .sign_offs(project)
            .await
            .map_err(|error| match error {
                ItemStoreError::Unavailable(fault) => ListSignOffsError::Unavailable(fault),
            })
    }
}

fn unavailable(error: ItemStoreError) -> SignOffDesignError {
    match error {
        ItemStoreError::Unavailable(fault) => SignOffDesignError::Unavailable(fault),
    }
}
