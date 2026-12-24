use std::sync::Arc;

use plumage_backend_app::{
    BrainStore, ChatStore, Clock, ItemStore, ListProjects, OpenWork, ProjectOpen, ProjectView,
    ReadProject, RemoveProject, RemoveWork, SayInProject, StartProject, ThreadStore,
};
use plumage_kernel::{
    ChatMessage, PlumeName, Project, ProjectId, Prose, Title, Work, WorkId, WorkState,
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
}

impl<S, C, B> ProjectHandler<S, C, B> {
    pub fn new(store: Arc<S>, clock: Arc<C>, brain: Arc<B>) -> Self {
        Self {
            store,
            clock,
            brain,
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
        _request: Request<pb::ListProjectsRequest>,
    ) -> Result<Response<pb::ListProjectsResponse>, Status> {
        let listed = ListProjects {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run()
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
        .run(&id, only.as_ref())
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
        let on = reader.one("work", WorkId::parse(&request.work));
        let by = reader.one("by", PlumeName::parse(&request.by));
        let said = reader.one("text", Prose::parse(&request.text));
        let (Some(id), Some(on), Some(by), Some(said)) = (id, on, by, said) else {
            return Err(invalid(&reader));
        };
        let filed = SayInProject {
            store: &*self.store,
            clock: &*self.clock,
        }
        .run(&id, &on, &by, &said)
        .await
        .map_err(|error| status::say_in_project(&error))?;
        Ok(Response::new(pb::SayInProjectResponse {
            message: Some(message(&filed)),
        }))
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
}
