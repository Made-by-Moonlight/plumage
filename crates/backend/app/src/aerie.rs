use plumage_kernel::{
    AerieAct, AerieKind, AerieSwitches, Fault, MOST_AERIE_ACTS, PlumeName, ProjectId,
};

use crate::{AerieStore, ChatStore, ItemStoreError, PresenceStore};

/// What Aerie did by itself in a project, newest first, and what a person turned off for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AerieLook {
    pub switches: AerieSwitches,
    pub acts: Vec<AerieAct>,
}

fn unavailable(error: ItemStoreError) -> Fault {
    match error {
        ItemStoreError::Unavailable(fault) => fault,
    }
}

async fn known<S: ChatStore>(store: &S, project: &ProjectId) -> Result<bool, Fault> {
    let projects = store.projects().await.map_err(unavailable)?;
    Ok(projects.iter().any(|one| &one.id == project))
}

#[derive(Debug, thiserror::Error)]
pub enum ReadAerieError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("what Aerie did is unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads what Aerie did by itself in a project, with the kinds turned off. The newest
/// `MOST_AERIE_ACTS` are given.
pub struct ReadAerie<'a, S> {
    pub store: &'a S,
}

impl<S: AerieStore + ChatStore> ReadAerie<'_, S> {
    pub async fn run(&self, project: &ProjectId) -> Result<AerieLook, ReadAerieError> {
        if !known(self.store, project)
            .await
            .map_err(ReadAerieError::Unavailable)?
        {
            return Err(ReadAerieError::UnknownProject);
        }
        let switches = self
            .store
            .aerie_switches(project)
            .await
            .map_err(|error| ReadAerieError::Unavailable(unavailable(error)))?;
        let acts = self
            .store
            .aerie_acts(project, MOST_AERIE_ACTS)
            .await
            .map_err(|error| ReadAerieError::Unavailable(unavailable(error)))?;
        Ok(AerieLook { switches, acts })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SetAerieAllowedError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("{by} is a plume or the designer; only a person decides what Aerie may do by itself")]
    NotAPerson { by: PlumeName },
    #[error("the switches are unavailable")]
    Unavailable(#[source] Fault),
}

/// Turns one kind of what Aerie does by itself off for a project, or allows it again. Only a
/// person does: a plume, or the designer acting for one, is refused, so Aerie cannot loosen what
/// it is held to.
pub struct SetAerieAllowed<'a, S> {
    pub store: &'a S,
}

impl<S: AerieStore + ChatStore + PresenceStore> SetAerieAllowed<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        kind: AerieKind,
        allowed: bool,
        by: &PlumeName,
    ) -> Result<AerieSwitches, SetAerieAllowedError> {
        let plumes = self
            .store
            .plumes()
            .await
            .map_err(|error| SetAerieAllowedError::Unavailable(unavailable(error)))?;
        if by.is_acting_for() || plumes.iter().any(|known| &known.plume == by) {
            return Err(SetAerieAllowedError::NotAPerson { by: by.clone() });
        }
        if !known(self.store, project)
            .await
            .map_err(SetAerieAllowedError::Unavailable)?
        {
            return Err(SetAerieAllowedError::UnknownProject);
        }
        self.store
            .set_aerie_allowed(project, kind, allowed)
            .await
            .map_err(|error| SetAerieAllowedError::Unavailable(unavailable(error)))?;
        self.store
            .aerie_switches(project)
            .await
            .map_err(|error| SetAerieAllowedError::Unavailable(unavailable(error)))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SetAerieLimitError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("{by} is a plume or the designer; only a person decides how often Aerie is woken")]
    NotAPerson { by: PlumeName },
    #[error("the limit is unavailable")]
    Unavailable(#[source] Fault),
}

/// Sets how many sessions of Aerie a project allows in a day. Only a person does: a plume, or the
/// designer acting for one, is refused, so Aerie cannot raise its own limit.
pub struct SetAerieLimit<'a, S> {
    pub store: &'a S,
}

impl<S: AerieStore + ChatStore + PresenceStore> SetAerieLimit<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        wakes_a_day: u32,
        by: &PlumeName,
    ) -> Result<u32, SetAerieLimitError> {
        let plumes = self
            .store
            .plumes()
            .await
            .map_err(|error| SetAerieLimitError::Unavailable(unavailable(error)))?;
        if by.is_acting_for() || plumes.iter().any(|known| &known.plume == by) {
            return Err(SetAerieLimitError::NotAPerson { by: by.clone() });
        }
        if !known(self.store, project)
            .await
            .map_err(SetAerieLimitError::Unavailable)?
        {
            return Err(SetAerieLimitError::UnknownProject);
        }
        self.store
            .set_aerie_limit(project, wakes_a_day)
            .await
            .map_err(|error| SetAerieLimitError::Unavailable(unavailable(error)))?;
        self.store
            .aerie_limit(project)
            .await
            .map_err(|error| SetAerieLimitError::Unavailable(unavailable(error)))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RecordAerieActError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("a person turned off {} for this project, so Aerie may not do it by itself", .0.title())]
    TurnedOff(AerieKind),
    #[error("what Aerie did cannot be kept")]
    Unavailable(#[source] Fault),
}

/// Keeps what Aerie did by itself, with what woke it and why. It is refused when the kind is
/// turned off for the project, so nothing Aerie does alone goes unseen or against a switch.
pub struct RecordAerieAct<'a, S> {
    pub store: &'a S,
}

impl<S: AerieStore + ChatStore> RecordAerieAct<'_, S> {
    pub async fn run(
        &self,
        project: &ProjectId,
        act: &AerieAct,
    ) -> Result<(), RecordAerieActError> {
        if !known(self.store, project)
            .await
            .map_err(RecordAerieActError::Unavailable)?
        {
            return Err(RecordAerieActError::UnknownProject);
        }
        let kept = self
            .store
            .record_aerie_act(project, act)
            .await
            .map_err(|error| RecordAerieActError::Unavailable(unavailable(error)))?;
        if kept {
            Ok(())
        } else {
            Err(RecordAerieActError::TurnedOff(act.kind))
        }
    }
}
