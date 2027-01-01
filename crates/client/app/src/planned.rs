use std::collections::BTreeMap;

use plumage_client_domain::{
    Card, Home, ItemDetail, Planned, PlannedIdea, PlannedInput, features_under_way,
};
use plumage_kernel::{
    Fault, IdeaHost, IdeaLevel, ItemName, PlumeName, ProjectId, WorkRef, WorkWait,
};

use crate::atlas::{Trouble, board_trouble};
use crate::{
    BoardActions, BoardApi, BoardApiError, EditItemError, ItemChanges, ProjectApi, ProjectApiError,
};

/// Loading the Planned view failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadPlannedError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Aiming for a feature, or stopping, failed.
#[derive(Debug, thiserror::Error)]
pub enum AimError {
    #[error("the planned work could not be read")]
    NotLoaded(#[source] LoadPlannedError),
    #[error("there is no planned feature of that name")]
    NoSuchFeature,
    #[error("the work could not be put first: {0}")]
    NotPutFirst(#[source] EditItemError),
}

/// Setting how far an idea goes failed.
#[derive(Debug, thiserror::Error)]
pub enum IdeaLevelError {
    #[error("the project has no such idea")]
    NoSuchIdea,
    #[error("only a person sets how far an idea goes")]
    NotAPerson,
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// The Work screen's Planned view: features laid out by what has to happen first, what each
/// waits on and frees, the work aimed at, small fixes, and ideas with their level.
pub struct PlannedActions<'a, B, P> {
    pub board: &'a B,
    pub projects: &'a P,
}

impl<B: BoardApi, P: ProjectApi> PlannedActions<'_, B, P> {
    /// Everything planned, kept to `only` (a project's title) and what it waits on in others, or
    /// to the work leading to `aim`.
    pub async fn load(
        &self,
        only: Option<&str>,
        aim: Option<&ItemName>,
    ) -> Result<Planned, LoadPlannedError> {
        let snapshot = self.board.snapshot().await.map_err(failed)?;
        let outcomes = self.outcomes(&snapshot.cards).await?;
        let listed = match self.projects.list_projects(true).await {
            Ok(listed) => listed.projects,
            Err(_unlisted) => Vec::new(),
        };
        let mut homes: BTreeMap<ProjectId, Home> = BTreeMap::new();
        let mut threads: Vec<WorkRef> = Vec::new();
        let mut ideas: Vec<PlannedIdea> = Vec::new();
        for open in &listed {
            let title = open.project.title.as_str().to_owned();
            homes.insert(
                open.project.id.clone(),
                Home {
                    id: open.project.id.clone(),
                    title: title.clone(),
                    suspended_at: open.project.suspended.as_ref().map(|held| held.at),
                },
            );
            threads.extend(
                open.open
                    .iter()
                    .map(|work| WorkRef::new(&open.project.id, &work.work.id)),
            );
            ideas.extend(self.ideas(&open.project.id, &title).await);
        }
        let work_waits = self.work_waits(&threads).await;
        Ok(Planned::of(&PlannedInput {
            cards: &snapshot.cards,
            outcomes: &outcomes,
            homes: &homes,
            work_waits: &work_waits,
            ideas,
            only,
            aim,
        }))
    }

    /// Puts the work leading to the feature, and the feature, before other work, or takes it
    /// back. Work already under way is left as it is.
    pub async fn aim(&self, feature: &ItemName, on: bool, by: &PlumeName) -> Result<(), AimError> {
        let planned = self.load(None, None).await.map_err(AimError::NotLoaded)?;
        if !planned
            .features
            .iter()
            .any(|planned| &planned.name == feature)
        {
            return Err(AimError::NoSuchFeature);
        }
        let changes = ItemChanges {
            priority: Some(on),
            ..ItemChanges::default()
        };
        for name in planned.to_start_for(feature) {
            BoardActions { api: self.board }
                .edit(&name, by, &changes)
                .await
                .map_err(AimError::NotPutFirst)?;
        }
        Ok(())
    }

    /// Sets how far an idea goes, for a person.
    pub async fn set_level(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        number: u64,
        level: IdeaLevel,
    ) -> Result<(), IdeaLevelError> {
        self.projects
            .set_idea_level(by, project, number, level)
            .await
            .map_err(|error| match error {
                ProjectApiError::NotAPerson { .. } => IdeaLevelError::NotAPerson,
                ProjectApiError::InvalidFields(_) | ProjectApiError::UnknownProject => {
                    IdeaLevelError::NoSuchIdea
                }
                ProjectApiError::Unreachable(fault) => IdeaLevelError::ServerUnreachable(fault),
                ProjectApiError::BadResponse(fault) => {
                    IdeaLevelError::ServerMisbehaved(Some(fault))
                }
                ProjectApiError::UnknownWork
                | ProjectApiError::ProposalNotFound
                | ProjectApiError::ProposalHandled { .. }
                | ProjectApiError::ProposalRefused(_)
                | ProjectApiError::AerieTurnedOff { .. }
                | ProjectApiError::WorkWaitLoop(_)
                | ProjectApiError::NotSettled(_)
                | ProjectApiError::Contended
                | ProjectApiError::NotHeld { .. }
                | ProjectApiError::BrainRefused
                | ProjectApiError::BoardUnavailable
                | ProjectApiError::Unimplemented => IdeaLevelError::ServerMisbehaved(None),
            })
    }

    async fn outcomes(
        &self,
        cards: &[Card],
    ) -> Result<BTreeMap<ItemName, String>, LoadPlannedError> {
        let mut outcomes = BTreeMap::new();
        for name in features_under_way(cards) {
            match self.board.detail(name).await {
                Ok(detail) => {
                    if let Some(outcome) = what_it_is(&detail) {
                        outcomes.insert(name.clone(), outcome);
                    }
                }
                Err(BoardApiError::NotFound) => {}
                Err(error) => return Err(failed(error)),
            }
        }
        Ok(outcomes)
    }

    async fn ideas(&self, project: &ProjectId, title: &str) -> Vec<PlannedIdea> {
        let Ok(read) = self.projects.read_ideas(project).await else {
            return Vec::new();
        };
        let Some(source) = read.source else {
            return Vec::new();
        };
        read.ideas
            .into_iter()
            .filter(|idea| !idea.held && !idea.title.is_empty())
            .map(|idea| PlannedIdea {
                project: title.to_owned(),
                project_id: project.clone(),
                number: idea.number,
                title: idea.title,
                level: idea.level,
                url: idea.url,
                source: match source.host {
                    IdeaHost::GitHub => {
                        format!("GitHub {}/{} #{}", source.owner, source.repo, idea.number)
                    }
                    IdeaHost::GitLab => {
                        format!("GitLab {}/{} #{}", source.owner, source.repo, idea.number)
                    }
                    IdeaHost::Linear => format!(
                        "Linear {}-{}",
                        source.owner.as_str().to_ascii_uppercase(),
                        idea.number
                    ),
                },
            })
            .collect()
    }

    async fn work_waits(&self, threads: &[WorkRef]) -> Vec<WorkWait> {
        let mut waits = Vec::new();
        for feature in threads {
            if let Ok(read) = self.projects.read_work_waits(feature).await {
                waits.extend(read.needs.into_iter().map(|needed| WorkWait {
                    work: feature.clone(),
                    needs: needed.work,
                }));
            }
        }
        waits
    }
}

fn what_it_is(detail: &ItemDetail) -> Option<String> {
    detail
        .brief
        .outcome
        .as_ref()
        .map(|outcome| outcome.as_str().to_owned())
}

fn failed(error: BoardApiError) -> LoadPlannedError {
    match board_trouble(error) {
        Trouble::Unreachable(fault) => LoadPlannedError::ServerUnreachable(fault),
        Trouble::Unavailable => LoadPlannedError::BoardUnavailable,
        Trouble::Misbehaved(fault) => LoadPlannedError::ServerMisbehaved(fault),
    }
}
