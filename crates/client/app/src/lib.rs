//! What a person or plume can do with the board, whatever screen or command line drives it, and
//! what running an agent needs from its harness.

mod board;
mod harness;
mod port;

pub use board::{
    ActOnClaimError, AddItemError, AssignItemError, BoardActions, ClaimItemError, LoadBoardError,
    ShowItemError,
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
pub use port::{Assignee, BoardApi, BoardApiError, ClaimAction, Draft, Snapshot};
