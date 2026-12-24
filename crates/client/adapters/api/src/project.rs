use plumage_client_app::{Keeping, OpenWork, ProjectApi, ProjectApiError, ProjectView};
use plumage_kernel::{
    ChatMessage, Fault, PlumeName, Project, ProjectId, Prose, Title, UnixMillis, Work, WorkId,
    WorkState,
};
use plumage_protocol::project::v1 as pb;

use crate::GrpcBoardApi;
use crate::status::into_project_error;
use crate::wire::{self, WireError, given, plume, prose, question_id};

fn unreadable(error: WireError) -> ProjectApiError {
    ProjectApiError::BadResponse(Fault::new(error))
}

fn project_id(field: &'static str, raw: &str) -> Result<ProjectId, WireError> {
    ProjectId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn work_id(field: &'static str, raw: &str) -> Result<WorkId, WireError> {
    WorkId::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn project(sent: &pb::Project) -> Result<Project, WireError> {
    Ok(Project {
        id: project_id("project.id", &sent.id)?,
        title: Title::parse(&sent.title).map_err(WireError::BadTitle)?,
        created_at: UnixMillis::new(sent.created_at_ms),
    })
}

fn work(sent: &pb::Work) -> Result<Work, WireError> {
    let state = match pb::WorkState::try_from(sent.state) {
        Ok(pb::WorkState::Open | pb::WorkState::Unspecified) => WorkState::Open,
        Ok(pb::WorkState::Done) => WorkState::Done,
        Err(_) => return Err(WireError::UnknownWorkState(sent.state)),
    };
    Ok(Work {
        id: work_id("work.id", &sent.id)?,
        project: project_id("work.project", &sent.project)?,
        label: Title::parse(&sent.label).map_err(WireError::BadTitle)?,
        state,
        waiting: given(&sent.waiting, |raw| question_id("work.waiting", raw))?,
    })
}

fn message(sent: &pb::ChatMessage) -> Result<ChatMessage, WireError> {
    Ok(ChatMessage {
        work: work_id("message.work", &sent.work)?,
        by: plume("message.by", &sent.by)?,
        at: UnixMillis::new(sent.at_ms),
        text: prose("message.text", &sent.text)?,
    })
}

fn open_work(sent: &pb::OpenWork) -> Result<OpenWork, WireError> {
    Ok(OpenWork {
        work: work(sent.work.as_ref().ok_or(WireError::MissingWork)?)?,
        asked: sent.asked.as_ref().map(wire::asked).transpose()?,
    })
}

fn view(sent: &pb::ReadProjectResponse) -> Result<ProjectView, WireError> {
    Ok(ProjectView {
        now: UnixMillis::new(sent.now_ms),
        project: project(sent.project.as_ref().ok_or(WireError::MissingProject)?)?,
        open: sent.open.iter().map(open_work).collect::<Result<_, _>>()?,
        messages: sent
            .messages
            .iter()
            .map(message)
            .collect::<Result<_, _>>()?,
    })
}

fn keeping(keeping: &Keeping) -> pb::Keeping {
    pb::Keeping {
        repo: keeping.repo.to_string(),
        commit: keeping.commit.to_string(),
        plume: keeping.author.plume.to_string(),
        item: keeping.author.item.to_string(),
        model: keeping.author.model.to_string(),
    }
}

impl ProjectApi for GrpcBoardApi {
    async fn read_project(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
    ) -> Result<ProjectView, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_project(pb::ReadProjectRequest {
                project: project.to_string(),
                work: only.map(ToString::to_string),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        view(&response).map_err(unreadable)
    }

    async fn say_in_project(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        said: &Prose,
    ) -> Result<ChatMessage, ProjectApiError> {
        let response = self
            .project
            .clone()
            .say_in_project(pb::SayInProjectRequest {
                project: project.to_string(),
                work: work.to_string(),
                by: by.to_string(),
                text: said.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .message
            .as_ref()
            .ok_or(WireError::MissingMessage)
            .and_then(message)
            .map_err(unreadable)
    }

    async fn remove_work(
        &self,
        project: &ProjectId,
        work: &WorkId,
        kept: &Keeping,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .remove_work(pb::RemoveWorkRequest {
                project: project.to_string(),
                work: work.to_string(),
                keeping: Some(keeping(kept)),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn remove_project(
        &self,
        project: &ProjectId,
        kept: &Keeping,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .remove_project(pb::RemoveProjectRequest {
                project: project.to_string(),
                keeping: Some(keeping(kept)),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }
}
