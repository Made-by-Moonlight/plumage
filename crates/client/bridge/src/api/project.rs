use plumage_client_app::{
    Archival, OpenWork, ProjectApi, ProjectApiError, ProjectList, ProjectOpen, ProjectView,
};
use plumage_kernel::{ChatMessage, ProjectId, Prose, Title, WorkId};

use super::{BoardClient, StatementDto, ago, person, runtime, statement_dto};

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
        ProjectApiError::Contended
        | ProjectApiError::NotHeld { .. }
        | ProjectApiError::ProposalNotFound
        | ProjectApiError::ProposalHandled { .. }
        | ProjectApiError::ProposalRefused(_)
        | ProjectApiError::Unimplemented
        | ProjectApiError::BadResponse(_) => ProjectProblem::ServerMisbehaved,
    })
}

pub struct WorkDto {
    pub id: String,
    pub label: String,
    pub archived: bool,
    pub waiting: Option<WaitingDto>,
}

pub struct WaitingDto {
    pub question_id: String,
    pub statement: StatementDto,
}

pub struct ChatMessageDto {
    pub work: String,
    pub by: String,
    pub is_me: bool,
    pub ago: String,
    pub text: String,
}

pub struct ProjectDto {
    pub id: String,
    pub title: String,
    pub open: Vec<WorkDto>,
    pub messages: Vec<ChatMessageDto>,
}

pub struct ProjectSummaryDto {
    pub id: String,
    pub title: String,
    pub open: Vec<WorkDto>,
}

fn work_dto(open: &OpenWork) -> WorkDto {
    WorkDto {
        id: open.work.id.to_string(),
        label: open.work.label.as_str().to_owned(),
        archived: open.work.archived,
        waiting: open.asked.as_ref().map(|asked| WaitingDto {
            question_id: asked.question.id.to_string(),
            statement: statement_dto(asked.question.statement()),
        }),
    }
}

fn message_dto(message: &ChatMessage, view: &ProjectView) -> ChatMessageDto {
    ChatMessageDto {
        work: message.work.to_string(),
        by: message.by.to_string(),
        is_me: message.by == person(),
        ago: ago(view.now, message.at),
        text: message.text.to_string(),
    }
}

fn project_dto(view: &ProjectView) -> ProjectDto {
    ProjectDto {
        id: view.project.id.to_string(),
        title: view.project.title.as_str().to_owned(),
        open: view.open.iter().map(work_dto).collect(),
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

fn summary_dto(listed: &ProjectOpen) -> ProjectSummaryDto {
    ProjectSummaryDto {
        id: listed.project.id.to_string(),
        title: listed.project.title.as_str().to_owned(),
        open: listed.open.iter().map(work_dto).collect(),
    }
}

fn summaries(list: &ProjectList) -> Vec<ProjectSummaryDto> {
    list.projects.iter().map(summary_dto).collect()
}

impl BoardClient {
    pub fn list_projects(&self, archived: bool) -> Result<Vec<ProjectSummaryDto>, ProjectFailure> {
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let list = runtime
            .block_on(self.api.list_projects(archived))
            .map_err(|error| api_failure(&error))?;
        Ok(summaries(&list))
    }

    pub fn start_project(&self, title: &str) -> Result<ProjectSummaryDto, ProjectFailure> {
        let title = Title::parse(title).map_err(|_bad| failed(ProjectProblem::BadInput))?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let started = runtime
            .block_on(self.api.start_project(&title))
            .map_err(|error| api_failure(&error))?;
        Ok(ProjectSummaryDto {
            id: started.id.to_string(),
            title: started.title.as_str().to_owned(),
            open: Vec::new(),
        })
    }

    pub fn read_project(
        &self,
        project: &str,
        only: Option<String>,
        archived: bool,
    ) -> Result<ProjectDto, ProjectFailure> {
        let project = project_id(project)?;
        let only = only.as_deref().map(work_id).transpose()?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let view = runtime
            .block_on(self.api.read_project(&project, only.as_ref(), archived))
            .map_err(|error| api_failure(&error))?;
        Ok(project_dto(&view))
    }

    pub fn say_in_project(
        &self,
        project: &str,
        work: Option<String>,
        text: &str,
    ) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let work = work.as_deref().map(work_id).transpose()?;
        let text = Prose::parse(text).map_err(|_bad| failed(ProjectProblem::BadInput))?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(
                self.api
                    .say_in_project(&project, work.as_ref(), &person(), &text),
            )
            .map(|_said| ())
            .map_err(|error| api_failure(&error))
    }

    pub fn archive_work(
        &self,
        project: &str,
        work: Vec<String>,
        anyway: bool,
    ) -> Result<Vec<String>, ProjectFailure> {
        let project = project_id(project)?;
        let work = work
            .iter()
            .map(|raw| work_id(raw))
            .collect::<Result<Vec<_>, _>>()?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        let archival = runtime
            .block_on(self.api.archive_work(&project, &work, anyway))
            .map_err(|error| api_failure(&error))?;
        Ok(match archival {
            Archival::Done => Vec::new(),
            Archival::Waiting(waiting) => waiting.iter().map(ToString::to_string).collect(),
        })
    }

    pub fn restore_work(&self, project: &str, work: Vec<String>) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let work = work
            .iter()
            .map(|raw| work_id(raw))
            .collect::<Result<Vec<_>, _>>()?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.restore_work(&project, &work))
            .map_err(|error| api_failure(&error))
    }

    pub fn remove_work(&self, project: &str, work: &str) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let work = work_id(work)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.remove_work(&project, &work))
            .map_err(|error| api_failure(&error))
    }

    pub fn remove_project(&self, project: &str) -> Result<(), ProjectFailure> {
        let project = project_id(project)?;
        let runtime =
            runtime().map_err(|_unstartable| failed(ProjectProblem::RuntimeUnavailable))?;
        runtime
            .block_on(self.api.remove_project(&project))
            .map_err(|error| api_failure(&error))
    }
}
