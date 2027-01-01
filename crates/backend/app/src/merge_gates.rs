use plumage_kernel::{
    Fault, GateChange, GateError, GateRecord, ItemName, MergeGates, PlumeName, ProjectId,
};

use crate::{ChatStore, ChatWriteError, Clock, ItemStore, ItemStoreError, PresenceStore};

/// A project's gates and every change made to them, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectGates {
    pub gates: MergeGates,
    pub changes: Vec<GateRecord>,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadMergeGatesError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the gates are unavailable")]
    Unavailable(#[source] Fault),
}

/// Reads the ordered merge gates of a project with the changes made to them. A project that never
/// changed them has the standard five.
pub struct ReadMergeGates<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore> ReadMergeGates<'_, S> {
    pub async fn run(&self, project: &ProjectId) -> Result<ProjectGates, ReadMergeGatesError> {
        let gates = self
            .store
            .merge_gates(project)
            .await
            .map_err(read_unavailable)?
            .ok_or(ReadMergeGatesError::UnknownProject)?;
        let changes = self
            .store
            .merge_gate_changes(project)
            .await
            .map_err(read_unavailable)?;
        Ok(ProjectGates { gates, changes })
    }
}

fn read_unavailable(error: ItemStoreError) -> ReadMergeGatesError {
    match error {
        ItemStoreError::Unavailable(fault) => ReadMergeGatesError::Unavailable(fault),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ChangeMergeGatesError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("{by} is a plume; only a person or the designer changes the gates")]
    NotAPersonOrDesigner { by: PlumeName },
    #[error("the gates cannot be changed so: {0}")]
    Refused(#[source] GateError),
    #[error("the gates changed while this change was made; look at them and try again")]
    Contended,
    #[error("the gates are unavailable")]
    Unavailable(#[source] Fault),
}

/// Adds, removes or moves one gate of a project, and keeps who did it and when. The first three
/// gates stay as they are. A plume is refused: only a person, or the designer for one, decides
/// what must hold before work merges.
pub struct ChangeMergeGates<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore + PresenceStore, C: Clock> ChangeMergeGates<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        change: GateChange,
        by: &PlumeName,
    ) -> Result<ProjectGates, ChangeMergeGatesError> {
        let plumes = self.store.plumes().await.map_err(change_unavailable)?;
        if !by.is_acting_for() && plumes.iter().any(|known| &known.plume == by) {
            return Err(ChangeMergeGatesError::NotAPersonOrDesigner { by: by.clone() });
        }
        let before = self
            .store
            .merge_gates(project)
            .await
            .map_err(change_unavailable)?
            .ok_or(ChangeMergeGatesError::UnknownProject)?;
        let after = before
            .changed(change.clone())
            .map_err(ChangeMergeGatesError::Refused)?;
        let record = GateRecord::of(&change, by.clone(), self.clock.now());
        self.store
            .change_merge_gates(project, &before, &after, &record)
            .await
            .map_err(|error| match error {
                ChatWriteError::UnknownProject => ChangeMergeGatesError::UnknownProject,
                ChatWriteError::Changed
                | ChatWriteError::AlreadyExists
                | ChatWriteError::UnknownWork => ChangeMergeGatesError::Contended,
                ChatWriteError::Unavailable(fault) => ChangeMergeGatesError::Unavailable(fault),
            })?;
        let changes = self
            .store
            .merge_gate_changes(project)
            .await
            .map_err(change_unavailable)?;
        Ok(ProjectGates {
            gates: after,
            changes,
        })
    }
}

fn change_unavailable(error: ItemStoreError) -> ChangeMergeGatesError {
    match error {
        ItemStoreError::Unavailable(fault) => ChangeMergeGatesError::Unavailable(fault),
    }
}

/// The gates an item must pass: those of the project it belongs to, or the standard five for an
/// item of no project. An item held for a person's approval has Your approval hold everything,
/// put last if its project has removed it.
pub struct ItemMergeGates<'a, S> {
    pub store: &'a S,
}

impl<S: ChatStore + ItemStore> ItemMergeGates<'_, S> {
    pub async fn run(&self, item: &ItemName) -> Result<MergeGates, ReadMergeGatesError> {
        let stored = self.store.get(item).await.map_err(read_unavailable)?;
        let Some(stored) = stored else {
            return Ok(MergeGates::standard());
        };
        let held = stored.item.brief.hold_for_approval;
        let gates = match stored.item.links.project {
            Some(project) => self
                .store
                .merge_gates(&project)
                .await
                .map_err(read_unavailable)?
                .unwrap_or_default(),
            None => MergeGates::standard(),
        };
        Ok(if held {
            gates.holding_everything()
        } else {
            gates
        })
    }
}
