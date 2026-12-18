//! What a person or plume can do with the board, whatever screen or command line drives it, and
//! what running an agent needs from its harness and its workspace.

mod agent;
mod board;
mod check;
mod design;
mod harness;
mod machine;
mod port;
mod reason;
mod roost;
mod top_bar;
mod workspace;

pub use agent::{
    AgentAnswer, AgentCall, AgentSession, AskPersonError, Assignment, Beginning, FilesKept,
    Finished, GiveBackError, Handoff, Inquiry, Job, OpenSessionError, Parent, SaveHandoffError,
    Seat, Standing, SubmitWorkError, Whoami, WhoamiError, WithdrawError, WorkspaceProblem,
};
pub use board::{
    ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
    AssignItemError, BoardActions, ClaimItemError, JudgeItemError, ListQuestionsError,
    LoadBoardError, ReportChecksError, RequestContextError, SaveProgressError, ShowItemError,
    SubmitItemError, WithdrawQuestionError,
};
pub use check::{CheckEnd, CheckOrder, CheckOutcome, CheckRunner, RunCheckError};
pub use design::{
    CloseThreadError, DecideQuestionError, DesignActions, DiscardDraftError, DraftWorkError,
    EditDecisionError, LoadThreadsError, RecordDecisionError, SayInThreadError, SendDraftsError,
    StartThreadError,
};
pub use harness::{
    EnvVar, HarnessDefinition, HarnessEvent, HarnessMissing, HarnessSession, Harnesses,
    InstructionChannel, KnownProcess, LoginNeeded, McpServer, McpToolMark, PermissionPolicy,
    PromptError, SessionId, SessionLaunch, SessionMarker, SessionTrace, SessionWitness,
    StartSessionError, StopSessionError, ToolCall, ToolKind, ToolStatus, TurnEnd,
};
pub use machine::{
    LocalServices, Machine, Program, QuitPlumageError, ServiceError, ServiceManager, ServiceState,
    StartPlumageError,
};
pub use plumage_client_domain::{
    AskedQuestion, BoardView, Brief, Card, CardState, CheckRun, Checked, Column, ColumnKind,
    DesignView, ItemDetail, Links, Pausing, ProgressEntry, QuestionsView, ThreadView, WorkResult,
    age_label,
};
pub use port::{
    Asking, Assignee, BoardApi, BoardApiError, CheckReport, ClaimAction, DecidedQuestion,
    DesignApi, DesignApiError, Draft, Judgement, NewThread, ProgressNote, Questions, SentDrafts,
    Snapshot, Submission, Threads,
};
pub use reason::full_reason;
pub use roost::{
    AdmitError, Admittance, AgentDoor, Clock, Conversation, Doing, Duty, Keeper, LoadRecordError,
    Offered, Pace, PlumeRecord, PlumeRecords, PlumeSetup, PlumeStatus, Removal, Removed, Roost,
    RoostControl, RoostControlError, RoostPorts, RoostStatus, SaveRecordError, Tally,
};
pub use top_bar::{Choice, Entry, Face, Look, Next, Panel, TopBar, Window};
pub use workspace::{
    CheckoutError, CheckoutOrder, DeleteBranchError, DiscardError, Leftovers, Opening, Place,
    PrepareError, Prepared, PublishError, Published, RemoteAddress, RepoSource, ResumeError,
    Resumed, Review, ReviewError, ReviewOrder, SaveError, Saved, SavedKind, SavedWork, SharedCopy,
    StartFrom, UnsavedWork, WorkOrder, Workspaces,
};
