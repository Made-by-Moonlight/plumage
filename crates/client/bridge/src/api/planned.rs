use plumage_client_app::{
    AimError, IdeaLevelError, LoadPlannedError, Planned, PlannedActions, PlannedFeature,
    PlannedIdea, PlannedStanding, Related,
};
use plumage_kernel::{IdeaLevel, ItemName, ProjectId};

use super::project::{ProjectFailure, ProjectProblem};
use super::{BoardClient, CurateFailure, curate_refused, person, runtime};

pub enum PlannedProblem {
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub struct PlannedFailure {
    pub problem: PlannedProblem,
}

#[derive(Clone, Copy)]
pub enum PlannedStandingDto {
    UnderWay,
    NeedsYou,
    CanStart,
    Waiting,
}

#[derive(Clone, Copy)]
pub enum IdeaLevelDto {
    Keep,
    WorkItOut,
    BuildIt,
}

pub struct RelatedDto {
    pub name: String,
    pub title: String,
    pub project: Option<String>,
    pub standing: PlannedStandingDto,
    pub note: String,
    pub suspended: bool,
}

pub struct PlannedFeatureDto {
    pub name: String,
    pub title: String,
    pub project: Option<String>,
    pub what: String,
    pub standing: PlannedStandingDto,
    pub note: String,
    pub held: bool,
    pub column: u32,
    pub row: u32,
    pub needs: Vec<String>,
    pub first: Vec<RelatedDto>,
    pub frees: Vec<RelatedDto>,
    pub frees_count: u32,
    pub place: Option<u32>,
}

pub struct AloneDto {
    pub name: String,
    pub title: String,
}

pub struct PlannedIdeaDto {
    pub project: String,
    pub project_id: String,
    pub number: u32,
    pub title: String,
    pub level: IdeaLevelDto,
    pub url: String,
    pub source: String,
}

pub struct PlannedDto {
    pub features: Vec<PlannedFeatureDto>,
    pub on_their_own: Vec<AloneDto>,
    pub ideas: Vec<PlannedIdeaDto>,
    pub projects: Vec<String>,
    pub has_suspended: bool,
    pub only: Option<String>,
    pub aiming: Option<String>,
    pub head: String,
    pub rows: u32,
}

fn failed(problem: PlannedProblem) -> PlannedFailure {
    PlannedFailure { problem }
}

fn standing_dto(standing: PlannedStanding) -> PlannedStandingDto {
    match standing {
        PlannedStanding::UnderWay => PlannedStandingDto::UnderWay,
        PlannedStanding::NeedsYou => PlannedStandingDto::NeedsYou,
        PlannedStanding::CanStart => PlannedStandingDto::CanStart,
        PlannedStanding::Waiting => PlannedStandingDto::Waiting,
    }
}

fn level_dto(level: IdeaLevel) -> IdeaLevelDto {
    match level {
        IdeaLevel::Keep => IdeaLevelDto::Keep,
        IdeaLevel::WorkItOut => IdeaLevelDto::WorkItOut,
        IdeaLevel::BuildIt => IdeaLevelDto::BuildIt,
    }
}

fn level_of(level: IdeaLevelDto) -> IdeaLevel {
    match level {
        IdeaLevelDto::Keep => IdeaLevel::Keep,
        IdeaLevelDto::WorkItOut => IdeaLevel::WorkItOut,
        IdeaLevelDto::BuildIt => IdeaLevel::BuildIt,
    }
}

fn related_dto(related: &Related) -> RelatedDto {
    RelatedDto {
        name: related.name.to_string(),
        title: related.title.clone(),
        project: related.project.clone(),
        standing: standing_dto(related.standing),
        note: related.note.clone(),
        suspended: related.suspended,
    }
}

fn feature_dto(feature: &PlannedFeature) -> PlannedFeatureDto {
    PlannedFeatureDto {
        name: feature.name.to_string(),
        title: feature.title.clone(),
        project: feature.project.clone(),
        what: feature.what.clone(),
        standing: standing_dto(feature.standing),
        note: feature.note.clone(),
        held: feature.held,
        column: feature.column,
        row: feature.row,
        needs: feature.needs.iter().map(ToString::to_string).collect(),
        first: feature.first.iter().map(related_dto).collect(),
        frees: feature.frees.iter().map(related_dto).collect(),
        frees_count: feature.frees_count,
        place: feature.place,
    }
}

fn idea_dto(idea: &PlannedIdea) -> PlannedIdeaDto {
    PlannedIdeaDto {
        project: idea.project.clone(),
        project_id: idea.project_id.to_string(),
        number: u32::try_from(idea.number).unwrap_or(u32::MAX),
        title: idea.title.clone(),
        level: level_dto(idea.level),
        url: idea.url.clone(),
        source: idea.source.clone(),
    }
}

pub(crate) fn planned_dto(planned: &Planned) -> PlannedDto {
    PlannedDto {
        features: planned.features.iter().map(feature_dto).collect(),
        on_their_own: planned
            .on_their_own
            .iter()
            .map(|alone| AloneDto {
                name: alone.name.to_string(),
                title: alone.title.clone(),
            })
            .collect(),
        ideas: planned.ideas.iter().map(idea_dto).collect(),
        projects: planned.projects.clone(),
        has_suspended: planned.has_suspended,
        only: planned.only.clone(),
        aiming: planned.aiming.as_ref().map(ToString::to_string),
        head: planned.head.clone(),
        rows: planned.rows,
    }
}

fn load_problem(error: &LoadPlannedError) -> PlannedProblem {
    match error {
        LoadPlannedError::ServerUnreachable(_) => PlannedProblem::ServerUnreachable,
        LoadPlannedError::BoardUnavailable => PlannedProblem::BoardUnavailable,
        LoadPlannedError::ServerMisbehaved(_) => PlannedProblem::ServerMisbehaved,
    }
}

impl BoardClient {
    pub fn planned(
        &self,
        only: Option<String>,
        aim: Option<String>,
    ) -> Result<PlannedDto, PlannedFailure> {
        let runtime =
            runtime().map_err(|_unstartable| failed(PlannedProblem::RuntimeUnavailable))?;
        let aim = match aim.as_deref().map(ItemName::parse) {
            Some(Ok(name)) => Some(name),
            Some(Err(_)) | None => None,
        };
        let actions = PlannedActions {
            board: &self.api,
            projects: &self.api,
        };
        let shown = runtime
            .block_on(actions.load(only.as_deref(), aim.as_ref()))
            .map_err(|error| failed(load_problem(&error)))?;
        Ok(planned_dto(&shown))
    }

    pub fn aim_for(&self, name: &str, on: bool) -> Result<(), CurateFailure> {
        let name = ItemName::parse(name.trim()).map_err(|error| CurateFailure {
            reason: format!("the feature cannot be read: {error}"),
            needed_by: Vec::new(),
        })?;
        let runtime = runtime().map_err(|_unstartable| CurateFailure {
            reason: "the app has no async runtime".to_owned(),
            needed_by: Vec::new(),
        })?;
        let actions = PlannedActions {
            board: &self.api,
            projects: &self.api,
        };
        runtime
            .block_on(actions.aim(&name, on, &person()))
            .map_err(|error| match &error {
                AimError::NotLoaded(_) | AimError::NoSuchFeature | AimError::NotPutFirst(_) => {
                    curate_refused(&error)
                }
            })
    }

    pub fn set_idea_level(
        &self,
        project: &str,
        number: u32,
        level: IdeaLevelDto,
    ) -> Result<(), ProjectFailure> {
        let project = ProjectId::parse(project).map_err(|_bad| ProjectFailure {
            problem: ProjectProblem::BadInput,
        })?;
        let runtime = runtime().map_err(|_unstartable| ProjectFailure {
            problem: ProjectProblem::RuntimeUnavailable,
        })?;
        let actions = PlannedActions {
            board: &self.api,
            projects: &self.api,
        };
        runtime
            .block_on(actions.set_level(&person(), &project, u64::from(number), level_of(level)))
            .map_err(|error| ProjectFailure {
                problem: match error {
                    IdeaLevelError::NoSuchIdea => ProjectProblem::BadInput,
                    IdeaLevelError::NotAPerson => ProjectProblem::NotAPerson,
                    IdeaLevelError::ServerUnreachable(_) => ProjectProblem::ServerUnreachable,
                    IdeaLevelError::ServerMisbehaved(_) => ProjectProblem::ServerMisbehaved,
                },
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_idea_level_converts_both_ways() {
        for level in IdeaLevel::ALL {
            assert_eq!(level_of(level_dto(level)), level);
        }
    }

    #[test]
    fn a_standing_converts() {
        assert!(matches!(
            standing_dto(PlannedStanding::NeedsYou),
            PlannedStandingDto::NeedsYou
        ));
        assert!(matches!(
            standing_dto(PlannedStanding::CanStart),
            PlannedStandingDto::CanStart
        ));
    }

    #[test]
    fn a_load_problem_is_named() {
        assert!(matches!(
            load_problem(&LoadPlannedError::BoardUnavailable),
            PlannedProblem::BoardUnavailable
        ));
    }
}
