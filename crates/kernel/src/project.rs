use crate::{Awaited, PlumeName, ProjectId, Prose, QuestionId, Title, UnixMillis, WorkId};

/// What a person is building, with one chat for all of it. It does not fix which repos the work
/// uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: ProjectId,
    pub title: Title,
    pub created_at: UnixMillis,
}

/// How far a piece of work has come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WorkState {
    #[default]
    Open,
    Done,
}

/// A piece of work of a project. Every message of the chat is filed under one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Work {
    pub id: WorkId,
    pub project: ProjectId,
    /// What the chat shows beside its messages; choosing it shows only that work.
    pub label: Title,
    pub state: WorkState,
    /// The question of a plume that waits for a person's answer, if one does.
    pub waiting: Option<QuestionId>,
    /// Put away: left out of the chat, the work list and the designer's brief until a person asks
    /// for archived work. It keeps its state, question and messages, and can be brought back.
    pub archived: bool,
    /// Set while a person waits for the designer to answer in this work. Saying more moves its
    /// time on; the designer's answer clears it.
    pub awaited: Option<Awaited>,
}

/// Something said in a project's chat, filed under the piece of work it is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub work: WorkId,
    pub by: PlumeName,
    pub at: UnixMillis,
    pub text: Prose,
}

/// Where the designer files a message that a person wrote without naming work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatFiling {
    /// Under open work of the project that it is about.
    Into(WorkId),
    /// Under new work with this label, named from it.
    New(Title),
}
