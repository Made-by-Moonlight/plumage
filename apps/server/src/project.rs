use std::sync::Arc;

use plumage_backend_app::{
    Author, BrainStore, ChatStore, Clock, ItemStore, Keeping, OpenWork, ProjectView, ReadProject,
    RemoveProject, RemoveWork, SayInProject, ThreadStore,
};
use plumage_kernel::{
    ChatMessage, CommitId, ItemName, Line, PlumeName, Project, ProjectId, Prose, RepoName, Work,
    WorkId, WorkState,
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

fn keeping(reader: &mut Reader, raw: Option<&pb::Keeping>) -> Option<Keeping> {
    let missing = pb::Keeping::default();
    let raw = raw.unwrap_or(&missing);
    let repo = reader.one("keeping.repo", RepoName::parse(&raw.repo));
    let commit = reader.one("keeping.commit", CommitId::parse(&raw.commit));
    let plume = reader.one("keeping.plume", PlumeName::parse(&raw.plume));
    let item = reader.one("keeping.item", ItemName::parse(&raw.item));
    let model = reader.one("keeping.model", Line::parse(&raw.model));
    Some(Keeping {
        repo: repo?,
        commit: commit?,
        author: Author {
            plume: plume?,
            item: item?,
            model: model?,
        },
    })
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
        let keeping = keeping(&mut reader, request.keeping.as_ref());
        let (Some(id), Some(on), Some(keeping)) = (id, on, keeping) else {
            return Err(invalid(&reader));
        };
        RemoveWork {
            store: &*self.store,
            brain: &*self.brain,
            clock: &*self.clock,
        }
        .run(&id, &on, &keeping)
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
        let keeping = keeping(&mut reader, request.keeping.as_ref());
        let (Some(id), Some(keeping)) = (id, keeping) else {
            return Err(invalid(&reader));
        };
        RemoveProject {
            store: &*self.store,
            brain: &*self.brain,
            clock: &*self.clock,
        }
        .run(&id, &keeping)
        .await
        .map_err(|error| status::remove_project(&error))?;
        Ok(Response::new(pb::RemoveProjectResponse {}))
    }
}
