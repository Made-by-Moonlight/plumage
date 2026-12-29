use plumage_client_app::{
    Attention, Feature, LoadUnderWayError, ProjectFeatures, UnderWay, UnderWayActions, age_label,
};
use plumage_kernel::StepKind;

use super::{BoardClient, runtime};

pub enum UnderWayProblem {
    RuntimeUnavailable,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub struct UnderWayFailure {
    pub problem: UnderWayProblem,
}

#[derive(Clone, Copy)]
pub enum StepKindDto {
    WorkedOut,
    Waiting,
    Built,
    Checked,
    Fixed,
    WaitingForPerson,
    Merged,
}

#[derive(Clone, Copy)]
pub enum AttentionDto {
    NeedsYou,
    Waiting,
    Moving,
}

pub struct StretchDto {
    pub kind: StepKindDto,
    pub from: u32,
    pub to: u32,
}

pub struct SignOffDto {
    pub project: String,
    pub name: String,
    pub version: u32,
}

pub struct FeatureDto {
    pub name: String,
    pub title: String,
    pub priority: bool,
    pub attention: AttentionDto,
    pub reason: Option<String>,
    pub waited: String,
    pub stretches: Vec<StretchDto>,
    pub sign_off: Option<SignOffDto>,
}

pub struct ProjectFeaturesDto {
    pub id: Option<String>,
    pub title: Option<String>,
    pub features: Vec<FeatureDto>,
    pub needing_you: u32,
    pub waiting: u32,
    pub activity: Vec<u32>,
}

pub struct UnderWayDto {
    pub projects: Vec<ProjectFeaturesDto>,
    pub features: u32,
    pub needing_you: u32,
    pub working_now: u32,
}

fn failed(problem: UnderWayProblem) -> UnderWayFailure {
    UnderWayFailure { problem }
}

fn count(number: usize) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

fn kind_dto(kind: StepKind) -> StepKindDto {
    match kind {
        StepKind::WorkedOut => StepKindDto::WorkedOut,
        StepKind::Waiting => StepKindDto::Waiting,
        StepKind::Built => StepKindDto::Built,
        StepKind::Checked => StepKindDto::Checked,
        StepKind::Fixed => StepKindDto::Fixed,
        StepKind::WaitingForPerson => StepKindDto::WaitingForPerson,
        StepKind::Merged => StepKindDto::Merged,
    }
}

fn feature_dto(feature: &Feature, now: plumage_kernel::UnixMillis) -> FeatureDto {
    let (attention, reason) = match &feature.attention {
        Attention::NeedsYou(reason) => (AttentionDto::NeedsYou, Some(reason.clone())),
        Attention::Waiting => (AttentionDto::Waiting, None),
        Attention::Moving => (AttentionDto::Moving, None),
    };
    FeatureDto {
        name: feature.name.to_string(),
        title: feature.title.as_str().to_owned(),
        priority: feature.priority,
        attention,
        reason,
        waited: age_label(now, feature.since),
        stretches: feature
            .stretches
            .iter()
            .map(|stretch| StretchDto {
                kind: kind_dto(stretch.kind),
                from: stretch.from,
                to: stretch.to,
            })
            .collect(),
        sign_off: feature.sign_off.as_ref().map(|sign_off| SignOffDto {
            project: sign_off.wait.project.to_string(),
            name: sign_off.wait.name.as_str().to_owned(),
            version: sign_off.version,
        }),
    }
}

fn project_dto(project: &ProjectFeatures, now: plumage_kernel::UnixMillis) -> ProjectFeaturesDto {
    ProjectFeaturesDto {
        id: project.home.as_ref().map(|home| home.id.to_string()),
        title: project.home.as_ref().map(|home| home.title.clone()),
        features: project
            .features
            .iter()
            .map(|feature| feature_dto(feature, now))
            .collect(),
        needing_you: count(project.needing_you()),
        waiting: count(project.waiting()),
        activity: project.activity.iter().flatten().copied().collect(),
    }
}

pub(crate) fn under_way_dto(shown: &UnderWay) -> UnderWayDto {
    UnderWayDto {
        projects: shown
            .projects
            .iter()
            .map(|project| project_dto(project, shown.now))
            .collect(),
        features: count(shown.features()),
        needing_you: count(shown.needing_you()),
        working_now: count(shown.working_now),
    }
}

impl BoardClient {
    pub fn under_way(&self) -> Result<UnderWayDto, UnderWayFailure> {
        let runtime =
            runtime().map_err(|_unstartable| failed(UnderWayProblem::RuntimeUnavailable))?;
        let actions = UnderWayActions {
            board: &self.api,
            projects: &self.api,
        };
        let shown = runtime.block_on(actions.load()).map_err(|error| {
            failed(match error {
                LoadUnderWayError::ServerUnreachable(_) => UnderWayProblem::ServerUnreachable,
                LoadUnderWayError::BoardUnavailable => UnderWayProblem::BoardUnavailable,
                LoadUnderWayError::ServerMisbehaved(_) => UnderWayProblem::ServerMisbehaved,
            })
        })?;
        Ok(under_way_dto(&shown))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use plumage_kernel::UnixMillis;

    #[test]
    fn an_empty_screen_has_nothing_under_way() {
        let shown = under_way_dto(&UnderWay {
            now: UnixMillis::new(0),
            projects: Vec::new(),
            working_now: 0,
        });
        assert_eq!(shown.features, 0);
        assert_eq!(shown.needing_you, 0);
    }
}
