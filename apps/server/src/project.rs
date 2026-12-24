use std::sync::Arc;

use plumage_backend_app::{
    AnswerInChat, ArchiveWork, Archived, BrainStore, ChatStore, Clock, ItemStore, KeepChatReply,
    ListProjects, OpenWork, OtherWork, ProjectOpen, ProjectView, ReadProject, ReadWorkBrief,
    RemoveProject, RemoveWork, RestoreWork, SayInProject, StartProject, TakeWork, ThreadStore,
    WorkBrief,
};
use plumage_backend_domain::Lease;
use plumage_kernel::{
    ChatFiling, ChatMessage, PlumeName, Project, ProjectId, Prose, Title, Work, WorkId, WorkState,
};
use plumage_protocol::project::v1 as pb;
use plumage_protocol::project::v1::project_service_server::ProjectService;
use tonic::{Request, Response, Status};

use crate::status;
use crate::wire::{self, Reader};

pub struct ProjectHandler<S, C, B> {
    store: Arc<S>,
    clock: Arc<C>,
    brain: Arc<B>,
    lease: Lease,
}

impl<S, C, B> ProjectHandler<S, C, B> {
    pub fn new(store: Arc<S>, clock: Arc<C>, brain: Arc<B>, lease: Lease) -> Self {
        Self {
            store,
            clock,
            brain,
            lease,
        }
    }
}

fn project(project: &Project) -> pb::Project {
    pb::Project {
        id: project.id.to_string(),
        title: project.title.as_str().to_owned(),
        created_at_ms: project.created_at.get(),
    }
}

fn work(work: &Work) -> pb::Work {
    pb::Work {
        id: work.id.to_string(),
        project: work.project.to_string(),
        label: work.label.as_str().to_owned(),
        state: match work.state {
            WorkState::Open => pb::WorkState::Open,
            WorkState::Done => pb::WorkState::Done,
        }
        .into(),
        waiting: wire::text(work.waiting.as_ref()),
        archived: work.archived,
    }
}

fn message(message: &ChatMessage) -> pb::ChatMessage {
    pb::ChatMessage {
        work: message.work.to_string(),
        by: message.by.to_string(),
        at_ms: message.at.get(),
        text: message.text.to_string(),
    }
}

fn open_work(open: &OpenWork) -> pb::OpenWork {
    pb::OpenWork {
        work: Some(work(&open.work)),
        asked: open.asked.as_ref().map(wire::asked),
    }
}

fn view(view: &ProjectView) -> pb::ReadProjectResponse {
    pb::ReadProjectResponse {
        now_ms: view.now.get(),
        project: Some(project(&view.project)),
        open: view.open.iter().map(open_work).collect(),
        messages: view.messages.iter().map(message).collect(),
    }
}

fn project_open(listed: &ProjectOpen) -> pb::ProjectOpen {
    pb::ProjectOpen {
        project: Some(project(&listed.project)),
        open: listed.open.iter().map(open_work).collect(),
    }
}

fn other_work(other: &OtherWork) -> pb::OtherWork {
    pb::OtherWork {
        id: other.id.to_string(),
        label: other.label.as_str().to_owned(),
    }
}

fn brief(brief: &WorkBrief) -> pb::WorkBrief {
    pb::WorkBrief {
        project: Some(project(&brief.project)),
        work: Some(work(&brief.work)),
        decisions: brief.decisions.iter().map(wire::decision).collect(),
        messages: brief.messages.iter().map(message).collect(),
        items: brief.items.iter().map(crate::brain::feature_item).collect(),
        questions: brief.questions.iter().map(wire::question).collect(),
        others: brief.others.iter().map(other_work).collect(),
    }
}

fn invalid(reader: &Reader) -> Status {
    status::invalid(&reader.violations)
}

#[tonic::async_trait]
impl<S, C, B> ProjectService for ProjectHandler<S, C, B>
where
    S: ChatStore + ItemStore + ThreadStore + 'static,
    C: Clock + 'static,
    B: BrainStore + 'static,
{
    async fn list_projects(
        &self,
        request: Request<pb::ListProjectsRequest>,
    ) -> Result<Response<pb::ListProjectsResponse>, Status> {
        let listed = ListProjects {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(request.get_ref().archived)
        .await
        .map_err(|error| status::list_projects(&error))?;
        Ok(Response::new(pb::ListProjectsResponse {
            now_ms: listed.now.get(),
            projects: listed.projects.iter().map(project_open).collect(),
        }))
    }

    async fn start_project(
        &self,
        request: Request<pb::StartProjectRequest>,
    ) -> Result<Response<pb::StartProjectResponse>, Status> {
        let mut reader = Reader::default();
        let title = reader.one("title", Title::parse(&request.get_ref().title));
        let Some(title) = title else {
            return Err(invalid(&reader));
        };
        let started = StartProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&title)
        .await
        .map_err(|error| status::start_project(&error))?;
        Ok(Response::new(pb::StartProjectResponse {
            project: Some(project(&started)),
        }))
    }

    async fn read_project(
        &self,
        request: Request<pb::ReadProjectRequest>,
    ) -> Result<Response<pb::ReadProjectResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let only = request
            .work
            .as_deref()
            .and_then(|raw| reader.one("work", WorkId::parse(raw)));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let read = ReadProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, only.as_ref(), request.archived)
        .await
        .map_err(|error| status::read_project(&error))?;
        Ok(Response::new(view(&read)))
    }

    async fn say_in_project(
        &self,
        request: Request<pb::SayInProjectRequest>,
    ) -> Result<Response<pb::SayInProjectResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.optional("work", &request.work, WorkId::parse);
        let by = reader.one("by", PlumeName::parse(&request.by));
        let said = reader.one("text", Prose::parse(&request.text));
        let (Some(id), Some(by), Some(said)) = (id, by, said) else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let filed = SayInProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, on.as_ref(), &by, &said)
        .await
        .map_err(|error| status::say_in_project(&error))?;
        Ok(Response::new(pb::SayInProjectResponse {
            message: Some(message(&filed)),
        }))
    }

    async fn archive_work(
        &self,
        request: Request<pb::ArchiveWorkRequest>,
    ) -> Result<Response<pb::ArchiveWorkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let work: Vec<WorkId> = request
            .work
            .iter()
            .filter_map(|raw| reader.one("work", WorkId::parse(raw)))
            .collect();
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let archived = ArchiveWork {
            store: &*self.store,
        }
        .run(&id, &work, request.anyway)
        .await
        .map_err(|error| status::archive_work(&error))?;
        let waiting = match archived {
            Archived::Done => Vec::new(),
            Archived::Waiting(waiting) => waiting.iter().map(ToString::to_string).collect(),
        };
        Ok(Response::new(pb::ArchiveWorkResponse { waiting }))
    }

    async fn restore_work(
        &self,
        request: Request<pb::RestoreWorkRequest>,
    ) -> Result<Response<pb::RestoreWorkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let work: Vec<WorkId> = request
            .work
            .iter()
            .filter_map(|raw| reader.one("work", WorkId::parse(raw)))
            .collect();
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        RestoreWork {
            store: &*self.store,
        }
        .run(&id, &work)
        .await
        .map_err(|error| status::restore_work(&error))?;
        Ok(Response::new(pb::RestoreWorkResponse {}))
    }

    async fn remove_work(
        &self,
        request: Request<pb::RemoveWorkRequest>,
    ) -> Result<Response<pb::RemoveWorkResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.one("work", WorkId::parse(&request.work));
        let (Some(id), Some(on)) = (id, on) else {
            return Err(invalid(&reader));
        };
        RemoveWork {
            store: &*self.store,
            brain: &*self.brain,
            clock: &*self.clock,
        }
        .run(&id, &on)
        .await
        .map_err(|error| status::remove_project(&error))?;
        Ok(Response::new(pb::RemoveWorkResponse {}))
    }

    async fn remove_project(
        &self,
        request: Request<pb::RemoveProjectRequest>,
    ) -> Result<Response<pb::RemoveProjectResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let Some(id) = id else {
            return Err(invalid(&reader));
        };
        RemoveProject {
            store: &*self.store,
            brain: &*self.brain,
            clock: &*self.clock,
        }
        .run(&id)
        .await
        .map_err(|error| status::remove_project(&error))?;
        Ok(Response::new(pb::RemoveProjectResponse {}))
    }

    async fn take_chat_reply(
        &self,
        request: Request<pb::TakeChatReplyRequest>,
    ) -> Result<Response<pb::TakeChatReplyResponse>, Status> {
        let mut reader = Reader::default();
        let plume = reader.one("plume", PlumeName::parse(&request.get_ref().plume));
        let Some(plume) = plume else {
            return Err(invalid(&reader));
        };
        let taken = TakeWork {
            store: &*self.store,
            clock: &*self.clock,
            lease: &self.lease,
        }
        .run(&plume)
        .await
        .map_err(|error| status::take_chat_reply(&error))?;
        Ok(Response::new(pb::TakeChatReplyResponse {
            brief: taken.as_ref().map(brief),
        }))
    }

    async fn keep_chat_reply(
        &self,
        request: Request<pb::KeepChatReplyRequest>,
    ) -> Result<Response<pb::KeepChatReplyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.one("work", WorkId::parse(&request.work));
        let plume = reader.one("plume", PlumeName::parse(&request.plume));
        let (Some(id), Some(on), Some(plume)) = (id, on, plume) else {
            return Err(invalid(&reader));
        };
        KeepChatReply {
            store: &*self.store,
            clock: &*self.clock,
            lease: &self.lease,
        }
        .run(&plume, &id, &on, request.let_go)
        .await
        .map_err(|error| status::keep_chat_reply(&error))?;
        Ok(Response::new(pb::KeepChatReplyResponse {}))
    }

    async fn answer_chat_reply(
        &self,
        request: Request<pb::AnswerChatReplyRequest>,
    ) -> Result<Response<pb::AnswerChatReplyResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.one("work", WorkId::parse(&request.work));
        let plume = reader.one("plume", PlumeName::parse(&request.plume));
        let text = reader.one("text", Prose::parse(&request.text));
        let filing = match &request.file_under {
            Some(pb::answer_chat_reply_request::FileUnder::Into(into)) => reader
                .one("into", WorkId::parse(into))
                .map(ChatFiling::Into),
            Some(pb::answer_chat_reply_request::FileUnder::NewWork(label)) => reader
                .one("new_work", Title::parse(label))
                .map(ChatFiling::New),
            None => None,
        };
        let (Some(id), Some(on), Some(plume), Some(text)) = (id, on, plume, text) else {
            return Err(invalid(&reader));
        };
        if !reader.violations.is_empty() {
            return Err(invalid(&reader));
        }
        let filed = AnswerInChat {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&plume, &id, &on, &text, filing.as_ref())
        .await
        .map_err(|error| status::answer_chat_reply(&error))?;
        Ok(Response::new(pb::AnswerChatReplyResponse {
            message: Some(message(&filed)),
        }))
    }

    async fn read_work_brief(
        &self,
        request: Request<pb::ReadWorkBriefRequest>,
    ) -> Result<Response<pb::ReadWorkBriefResponse>, Status> {
        let request = request.get_ref();
        let mut reader = Reader::default();
        let id = reader.one("project", ProjectId::parse(&request.project));
        let on = reader.one("work", WorkId::parse(&request.work));
        let (Some(id), Some(on)) = (id, on) else {
            return Err(invalid(&reader));
        };
        let read = ReadWorkBrief {
            store: &*self.store,
        }
        .run(&id, &on)
        .await
        .map_err(|error| status::read_work_brief(&error))?;
        Ok(Response::new(pb::ReadWorkBriefResponse {
            brief: Some(brief(&read)),
        }))
    }
}
