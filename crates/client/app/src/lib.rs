//! What a person or plume can do with the board, whatever screen or command line drives it, and
//! what running an agent needs from its harness and its workspace.

mod agent;
mod atlas;
mod board;
mod brain;
mod check;
mod design;
mod forge;
mod harness;
mod machine;
mod port;
mod reason;
mod roost;
mod top_bar;
mod workspace;

pub use agent::{
    AgentAnswer, AgentCall, AgentSession, AskPersonError, Assignment, Beginning, DesignJob,
    FilesKept, Finished, GiveBackError, Handoff, Inquiry, Job, OpenSessionError, Parent,
    ReadCheckout, ReadRepoError, RecordAnswerError, SaveHandoffError, Seat, Standing,
    SubmitWorkError, Whoami, WhoamiError, WithdrawError, WorkspaceProblem, WriteReplyError,
};
pub use atlas::{
    AreaFocus, AtlasActions, Clusters, LoadClustersError, LoadFocusError, LoadLineageError,
};
pub use board::{
    ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
    AssignItemError, BoardActions, ClaimItemError, DeleteItemsError, EditItemError, JudgeItemError,
    ListPlumesError, ListQuestionsError, LoadBoardError, OfferAgainError, ReportChecksError,
    RequestContextError, SaveProgressError, ShowItemError, SubmitItemError, WithdrawItemError,
    WithdrawQuestionError,
};
pub use brain::{
    BrainActions, BrainApi, BrainApiError, LoadBrainError, MOST_FOUND, SearchEntriesError,
};
pub use check::{CheckEnd, CheckOrder, CheckOutcome, CheckRunner, RunCheckError};
pub use design::{
    AddProposedReposError, CloseThreadError, DecideQuestionError, DesignActions, DiscardDraftError,
    DraftWorkError, EditDecisionError, LoadThreadsError, ProposalActionError, RecordDecisionError,
    SayInThreadError, SendDraftsError, StartThreadError, SwitchDesignAgentError,
    add_proposed_repos,
};
pub use forge::{CiState, Forge, MergeError, OpenPullRequestError, PullRequest, ReadCiError};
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
    Area, AreaGraph, AreaLink, AskedQuestion, BoardView, BrainEntry, BrainView, Brief, BrokenPage,
    Card, CardState, CheckRun, Checked, ClusterBy, Column, ColumnKind, DEFAULT_HOPS,
    DESIGNER_AROUND, DecisionNode, DesignView, Designing, EntryKind, FOCUS_REACH,
    Filter as BrainFilter, Focus, Found as BrainFound, Freshness as BrainFreshness, GaveUp,
    Graph as BrainGraph, How as BrainHow, ItemDetail, Layout as BrainLayout, LineageGraph, Links,
    MOST_HOPS, Neighbour, PLUME_PRESENT, Pausing, ProgressEntry, QuestionNode, QuestionsView,
    ROOST_SILENT, RepoWanted, ReworkLink, Row as BrainRow, Scope as BrainScope, ThreadView,
    VerificationNode, WorkNode, WorkResult, age_label, build_graph,
};
pub use port::{
    AcceptedProposal, Asking, Assignee, BoardApi, BoardApiError, CheckReport, ClaimAction,
    DecidedQuestion, DesignApi, DesignApiError, Draft, Edited, ItemChanges, Judgement, NewThread,
    ProgressNote, ProposalAcceptance, Questions, ReplacedDraft, Replies, Reply, SentDrafts,
    Snapshot, Submission, Threads, replaced_words,
};
pub use reason::full_reason;
pub use roost::{
    AdmitError, Admittance, AgentDoor, ChosenIdentity, Clock, Conversation, Doing, Duty,
    GitIdentity, IdentityError, IdentitySource, Keeper, LoadRecordError, NO_IDENTITY, Offered,
    OfferedFolder, Pace, PlumeRecord, PlumeRecords, PlumeSetup, PlumeStatus, Removal, Removed,
    Role, Roost, RoostControl, RoostControlError, RoostPorts, RoostStatus, SHIM_FOLDERS,
    SaveRecordError, ShimFolder, Tally, Toolchain, ToolchainError, ToolchainVariable, shim_folders,
};
pub use top_bar::{Choice, Entry, Face, Look, Next, Panel, TopBar, Window};
pub use workspace::{
    CheckoutError, CheckoutOrder, DeleteBranchError, DiscardError, Leftovers, Needed, Opening,
    Place, PrepareError, Prepared, PublishError, Published, ReadOrder, ReadingOrder, RemoteAddress,
    RepoSource, ResumeError, Resumed, Review, ReviewError, ReviewOrder, SaveError, Saved,
    SavedKind, SavedWork, SharedCopy, StartFrom, Submitted, UnsavedWork, WorkOrder, Workspaces,
};
