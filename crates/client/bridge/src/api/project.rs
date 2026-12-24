use plumage_client_app::{
    BrainAuthor, Keeping, OpenWork, ProjectApi, ProjectApiError, ProjectView, age_label,
};
use plumage_kernel::{
    ChatMessage, CommitId, ItemName, Line, PlumeName, ProjectId, Prose, RepoName, WorkId, WorkState,
};

use super::{BoardClient, runtime};

pub enum ProjectProblem {
    RuntimeUnavailable,
    BadInput,
    UnknownProject,
    UnknownWork,
    BrainRefused,
    ServerUnreachable,
    BoardUnavailable,
    ServerMisbehaved,
}

pub struct ProjectFailure {
    pub problem: ProjectProblem,
}

fn failed(problem: ProjectProblem) -> ProjectFailure {
    ProjectFailure { problem }
}

fn api_failure(error: &ProjectApiError) -> ProjectFailure {
    failed(match error {
        ProjectApiError::UnknownProject => ProjectProblem::UnknownProject,
        ProjectApiError::UnknownWork => ProjectProblem::UnknownWork,
        ProjectApiError::InvalidFields(_) => ProjectProblem::BadInput,
        ProjectApiError::BrainRefused => ProjectProblem::BrainRefused,
        ProjectApiError::BoardUnavailable => ProjectProblem::BoardUnavailable,
        ProjectApiError::Unreachable(_) => ProjectProblem::ServerUnreachable,
        ProjectApiError::Unimplemented | ProjectApiError::BadResponse(_) => {
            ProjectProblem::ServerMisbehaved
        }
    })
}

pub struct WorkDto {
    pub id: String,
    pub label: String,
    pub waiting_question: Option<String>,
    pub waiting_about: Option<String>,
}

pub struct ChatMessageDto {
    pub work: String,
    pub by: String,
    pub ago: String,
    pub text: String,
}

pub struct ProjectDto {
    pub id: String,
    pub title: String,
    pub open: Vec<WorkDto>,
    pub messages: Vec<ChatMessageDto>,
}

pub struct KeepingDto {
    pub repo: String,
    pub commit: String,
    pub plume: String,
    pub item: String,
    pub model: String,
}

fn work_dto(open: &OpenWork) -> WorkDto {
    WorkDto {
        id: open.work.id.to_string(),
        label: open.work.label.as_str().to_owned(),
        waiting_question: open
            .asked
            .as_ref()
            .map(|asked| asked.question.id.to_string()),
        waiting_about: open
            .asked
            .as_ref()
            .map(|asked| asked.title.as_str().to_owned()),
    }
}

fn message_dto(message: &ChatMessage, view: &ProjectView) -> ChatMessageDto {
    ChatMessageDto {
        work: message.work.to_string(),
        by: message.by.to_string(),
        ago: age_label(view.now, message.at),
        text: message.text.to_string(),
    }
}

fn project_dto(view: &ProjectView) -> ProjectDto {
    ProjectDto {
        id: view.project.id.to_string(),
        title: view.project.title.as_str().to_owned(),
        open: view
            .open
            .iter()
            .filter(|open| open.work.state == WorkState::Open)
            .map(work_dto)
            .collect(),
        messages: view
            .messages
            .iter()
            .map(|message| message_dto(message, view))
            .collect(),
    }
}

fn project_id(raw: &str) -> Result<ProjectId, ProjectFailure> {
    ProjectId::parse(raw).map_err(|_bad| failed(ProjectProblem::BadInput))
}

fn work_id(raw: &str) -> Result<WorkId, ProjectFailure> {
    WorkId::parse(raw).map_err(|_bad| failed(ProjectProblem::BadInput))
}

fn bad<E>(_error: E) -> ProjectFailure {
    failed(ProjectProblem::BadInput)
}

fn keeping(raw: &KeepingDto) -> Result<Keeping, ProjectFailure> {
    Ok(Keeping {
        repo: RepoName::parse(&raw.repo).map_err(bad)?,
        commit: CommitId::parse(&raw.commit).map_err(bad)?,
        author: BrainAuthor {
            plume: PlumeName::parse(&raw.plume).map_err(bad)?,
            item: ItemName::parse(&raw.item).map_err(bad)?,
            model: Line::parse(&raw.model).map_err(bad)?,
        },
    })
}

impl BoardClient {
    pub fn read_project(
        &self,
        project: &str,
        only: Option<String>,
    ) -> Result<ProjectDto, ProjectFailure> {
        let project = project_id(project)?;
        let only = only.as_deref().map(work_id).transpose()?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let view = runtime
            .block_on(self.api.read_project(&project, only.as_ref()))
            .map_err(|error| api_failure(&error))?;
        Ok(project_dto(&view))
    }

    pub fn say_in_project(
        &self,
        project: &str,
        work: &str,
        by: &str,
        text: &str,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let work = work_id(work)?;
        let by = PlumeName::parse(by).map_err(|_bad| failed(ProjectProblem::BadInput))?;
        let text = Prose::parse(text).map_err(|_bad| failed(ProjectProblem::BadInput))?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.say_in_project(&project, &work, &by, &text))
            .map(|_said| ())
            .map_err(|error| api_failure(&error))
    }

    pub fn remove_work(
        &self,
        project: &str,
        work: &str,
        keeping_: &KeepingDto,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let work = work_id(work)?;
        let kept = keeping(keeping_)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.remove_work(&project, &work, &kept))
            .map_err(|error| api_failure(&error))
    }

    pub fn remove_project(
        &self,
        project: &str,
        keeping_: &KeepingDto,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let kept = keeping(keeping_)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.remove_project(&project, &kept))
            .map_err(|error| api_failure(&error))
    }
}
