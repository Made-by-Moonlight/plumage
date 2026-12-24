use plumage_client_app::{
    Archival, OpenWork, OtherWork, ProjectApi, ProjectApiError, ProjectList, ProjectOpen,
    ProjectView, WorkBrief,
};
use plumage_kernel::{
    ChatFiling, ChatMessage, Fault, FeatureItem, PlumeName, Project, ProjectId, Prose, Title,
    UnixMillis, Work, WorkId, WorkState,
};
use plumage_protocol::brain::v1::FeatureItem as BrainFeatureItem;
use plumage_protocol::project::v1 as pb;

use crate::GrpcBoardApi;
use crate::brain::parse_feature_item_state;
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
        archived: sent.archived,
        awaited: None,
    })
}

fn other_work(sent: &pb::OtherWork) -> Result<OtherWork, WireError> {
    Ok(OtherWork {
        id: work_id("others.id", &sent.id)?,
        label: Title::parse(&sent.label).map_err(WireError::BadTitle)?,
    })
}

fn feature_item(sent: &BrainFeatureItem) -> Result<FeatureItem, WireError> {
    Ok(FeatureItem {
        name: wire::name("items.name", &sent.name)?,
        title: Title::parse(&sent.title).map_err(WireError::BadTitle)?,
        state: parse_feature_item_state(sent.state)?,
    })
}

fn brief(sent: &pb::WorkBrief) -> Result<WorkBrief, WireError> {
    Ok(WorkBrief {
        project: project(sent.project.as_ref().ok_or(WireError::MissingProject)?)?,
        work: work(sent.work.as_ref().ok_or(WireError::MissingWork)?)?,
        decisions: sent
            .decisions
            .iter()
            .map(wire::decision)
            .collect::<Result<_, _>>()?,
        messages: sent
            .messages
            .iter()
            .map(message)
            .collect::<Result<_, _>>()?,
        items: sent
            .items
            .iter()
            .map(feature_item)
            .collect::<Result<_, _>>()?,
        questions: sent
            .questions
            .iter()
            .map(|question| wire::required_question(Some(question)))
            .collect::<Result<_, _>>()?,
        others: sent
            .others
            .iter()
            .map(other_work)
            .collect::<Result<_, _>>()?,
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

fn project_open(sent: &pb::ProjectOpen) -> Result<ProjectOpen, WireError> {
    Ok(ProjectOpen {
        project: project(sent.project.as_ref().ok_or(WireError::MissingProject)?)?,
        open: sent.open.iter().map(open_work).collect::<Result<_, _>>()?,
    })
}

fn list(sent: &pb::ListProjectsResponse) -> Result<ProjectList, WireError> {
    Ok(ProjectList {
        now: UnixMillis::new(sent.now_ms),
        projects: sent
            .projects
            .iter()
            .map(project_open)
            .collect::<Result<_, _>>()?,
    })
}

impl ProjectApi for GrpcBoardApi {
    async fn read_project(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
        archived: bool,
    ) -> Result<ProjectView, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_project(pb::ReadProjectRequest {
                project: project.to_string(),
                work: only.map(ToString::to_string),
                archived,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        view(&response).map_err(unreadable)
    }

    async fn say_in_project(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        said: &Prose,
    ) -> Result<ChatMessage, ProjectApiError> {
        let response = self
            .project
            .clone()
            .say_in_project(pb::SayInProjectRequest {
                project: project.to_string(),
                work: work.map_or_else(Default::default, ToString::to_string),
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

    async fn list_projects(&self, archived: bool) -> Result<ProjectList, ProjectApiError> {
        let response = self
            .project
            .clone()
            .list_projects(pb::ListProjectsRequest { archived })
            .await
            .map_err(into_project_error)?
            .into_inner();
        list(&response).map_err(unreadable)
    }

    async fn start_project(&self, title: &Title) -> Result<Project, ProjectApiError> {
        let response = self
            .project
            .clone()
            .start_project(pb::StartProjectRequest {
                title: title.as_str().to_owned(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .project
            .as_ref()
            .ok_or(WireError::MissingProject)
            .and_then(project)
            .map_err(unreadable)
    }

    async fn archive_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        anyway: bool,
    ) -> Result<Archival, ProjectApiError> {
        let response = self
            .project
            .clone()
            .archive_work(pb::ArchiveWorkRequest {
                project: project.to_string(),
                work: work.iter().map(ToString::to_string).collect(),
                anyway,
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        if response.waiting.is_empty() {
            return Ok(Archival::Done);
        }
        response
            .waiting
            .iter()
            .map(|raw| work_id("waiting", raw))
            .collect::<Result<_, _>>()
            .map(Archival::Waiting)
            .map_err(unreadable)
    }

    async fn restore_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .restore_work(pb::RestoreWorkRequest {
                project: project.to_string(),
                work: work.iter().map(ToString::to_string).collect(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn remove_work(&self, project: &ProjectId, work: &WorkId) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .remove_work(pb::RemoveWorkRequest {
                project: project.to_string(),
                work: work.to_string(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn remove_project(&self, project: &ProjectId) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .remove_project(pb::RemoveProjectRequest {
                project: project.to_string(),
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn take_chat_reply(
        &self,
        plume: &PlumeName,
    ) -> Result<Option<WorkBrief>, ProjectApiError> {
        let response = self
            .project
            .clone()
            .take_chat_reply(pb::TakeChatReplyRequest {
                plume: plume.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .brief
            .as_ref()
            .map(brief)
            .transpose()
            .map_err(unreadable)
    }

    async fn keep_chat_reply(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        let_go: bool,
    ) -> Result<(), ProjectApiError> {
        self.project
            .clone()
            .keep_chat_reply(pb::KeepChatReplyRequest {
                project: project.to_string(),
                work: work.to_string(),
                plume: plume.to_string(),
                let_go,
            })
            .await
            .map_err(into_project_error)?;
        Ok(())
    }

    async fn answer_chat_reply(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        text: &Prose,
        filing: Option<&ChatFiling>,
    ) -> Result<ChatMessage, ProjectApiError> {
        let file_under = filing.map(|filing| match filing {
            ChatFiling::Into(work) => {
                pb::answer_chat_reply_request::FileUnder::Into(work.to_string())
            }
            ChatFiling::New(label) => {
                pb::answer_chat_reply_request::FileUnder::NewWork(label.as_str().to_owned())
            }
        });
        let response = self
            .project
            .clone()
            .answer_chat_reply(pb::AnswerChatReplyRequest {
                project: project.to_string(),
                work: work.to_string(),
                plume: plume.to_string(),
                text: text.to_string(),
                file_under,
                ruling: None,
                drafts: Vec::new(),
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

    async fn read_work_brief(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> Result<WorkBrief, ProjectApiError> {
        let response = self
            .project
            .clone()
            .read_work_brief(pb::ReadWorkBriefRequest {
                project: project.to_string(),
                work: work.to_string(),
            })
            .await
            .map_err(into_project_error)?
            .into_inner();
        response
            .brief
            .as_ref()
            .ok_or(WireError::MissingBrief)
            .and_then(brief)
            .map_err(unreadable)
    }
}
