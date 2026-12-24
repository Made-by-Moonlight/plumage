use std::future::Future;

use plumage_client_domain::AskedQuestion;
use plumage_kernel::{
    ChatMessage, CommitId, Fault, PlumeName, Project, ProjectId, Prose, RepoName, UnixMillis, Work,
    WorkId,
};

use crate::BrainAuthor;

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

/// Where and as whom what a removal keeps is written to the brain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keeping {
    pub repo: RepoName,
    pub commit: CommitId,
    pub author: BrainAuthor,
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
    #[error("the brain refused what the removal keeps; nothing was removed")]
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
    /// work.
    fn read_project(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
    ) -> impl Future<Output = Result<ProjectView, ProjectApiError>> + Send;

    fn say_in_project(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        text: &Prose,
    ) -> impl Future<Output = Result<ChatMessage, ProjectApiError>> + Send;

    /// Removes the work with its messages once a summary of it is in the brain.
    fn remove_work(
        &self,
        project: &ProjectId,
        work: &WorkId,
        keeping: &Keeping,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Removes the project once its decisions and a summary of it are in the brain.
    fn remove_project(
        &self,
        project: &ProjectId,
        keeping: &Keeping,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;
}
