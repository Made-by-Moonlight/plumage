use std::future::Future;

use plumage_client_domain::AskedQuestion;
use plumage_kernel::{
    ChatMessage, Fault, PlumeName, Project, ProjectId, Prose, Title, UnixMillis, Work, WorkId,
};

/// A piece of work that is not done, with the question of a plume that waits on a person for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWork {
    pub work: Work,
    pub asked: Option<AskedQuestion>,
}

/// What a person sees of a project: its open work with the questions waiting, and its chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectView {
    pub now: UnixMillis,
    pub project: Project,
    /// In the order the work was added.
    pub open: Vec<OpenWork>,
    /// Oldest first; of one piece of work when the view was filtered by it.
    pub messages: Vec<ChatMessage>,
}

/// A project with the work of it that is not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectOpen {
    pub project: Project,
    /// In the order the work was added.
    pub open: Vec<OpenWork>,
}

/// Every project with its open work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectList {
    pub now: UnixMillis,
    /// Ordered by id.
    pub projects: Vec<ProjectOpen>,
}

/// What archiving did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Archival {
    /// All of the work was put away.
    Done,
    /// A plume waits on a person for each of these, so nothing was put away. Archive again, saying
    /// so is meant, to archive them anyway.
    Waiting(Vec<WorkId>),
}

/// Every answer the project part of the server can give, named by its `ErrorReason`.
#[derive(Debug, thiserror::Error)]
pub enum ProjectApiError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error(
        "the brain refused what the removal keeps, or has no repo with merged work to keep it under; nothing was removed"
    )]
    BrainRefused,
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server is older than the project service")]
    Unimplemented,
    #[error("could not reach the server")]
    Unreachable(#[source] Fault),
    #[error("the server answered in a way this client does not understand")]
    BadResponse(#[source] Fault),
}

/// The project service on the server: one chat for each project, every message filed under a piece
/// of its work. Implemented over gRPC in `client/adapters/api`.
pub trait ProjectApi: Send + Sync {
    /// The project's open work with the questions waiting, and its chat, whole or of one piece of
    /// work. Archived work and its messages are left out unless `archived` asks for them.
    fn read_project(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
        archived: bool,
    ) -> impl Future<Output = Result<ProjectView, ProjectApiError>> + Send;

    fn say_in_project(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        text: &Prose,
    ) -> impl Future<Output = Result<ChatMessage, ProjectApiError>> + Send;

    /// Every project with its open work and the questions waiting on a person for it. Archived work
    /// is left out unless `archived` asks for it.
    fn list_projects(
        &self,
        archived: bool,
    ) -> impl Future<Output = Result<ProjectList, ProjectApiError>> + Send;

    /// Puts work away, all or none, keeping its messages and decisions. Work a plume waits on a
    /// person for is named and nothing is put away, unless `anyway` is set.
    fn archive_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        anyway: bool,
    ) -> impl Future<Output = Result<Archival, ProjectApiError>> + Send;

    /// Brings archived work back, all or none, as it was.
    fn restore_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Starts a project; its id is made from the title.
    fn start_project(
        &self,
        title: &Title,
    ) -> impl Future<Output = Result<Project, ProjectApiError>> + Send;

    /// Removes the work with its messages once a summary of it is in the brain. The server chooses
    /// where and as whom that is written.
    fn remove_work(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Removes the project once its decisions and a summary of it are in the brain.
    fn remove_project(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;
}
