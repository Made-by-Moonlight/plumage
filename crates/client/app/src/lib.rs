//! What a person or plume can do with the board, whatever screen or command line drives it, and
//! what running an agent needs from its harness and its workspace.

mod agent;
mod board;
mod harness;
mod port;
mod workspace;

pub use agent::{
    AgentAnswer, AgentCall, AgentSession, Assignment, Beginning, FilesKept, Finished,
    GiveBackError, Handoff, Job, OpenSessionError, Parent, SaveHandoffError, Seat, Standing,
    SubmitWorkError, Whoami, WhoamiError, WorkspaceProblem,
};
pub use board::{
    ActOnClaimError, AddItemError, AssignItemError, BoardActions, ClaimItemError, LoadBoardError,
    SaveProgressError, ShowItemError, SubmitItemError,
};
pub use harness::{
    EnvVar, HarnessDefinition, HarnessEvent, HarnessSession, Harnesses, InstructionChannel,
    McpServer, McpToolMark, PermissionPolicy, PromptError, SessionId, SessionLaunch,
    StartSessionError, StopSessionError, ToolCall, ToolKind, ToolStatus, TurnEnd,
};
pub use plumage_client_domain::{
    BoardView, Brief, Card, CardState, Column, ColumnKind, ItemDetail, Links, ProgressEntry,
    WorkResult, age_label,
};
pub use port::{
    Assignee, BoardApi, BoardApiError, ClaimAction, Draft, ProgressNote, Snapshot, Submission,
};
pub use workspace::{
    DeleteBranchError, Leftovers, Opening, Place, PrepareError, Prepared, PublishError, Published,
    RemoteAddress, RepoSource, ResumeError, Resumed, Review, ReviewError, ReviewOrder, SaveError,
    Saved, SavedKind, SavedWork, StartFrom, WorkOrder, Workspaces,
};
