//! What a person or plume can do with the board, whatever screen or command line drives it, and
//! what running an agent needs from its harness and its workspace.

mod agent;
mod atlas;
mod board;
mod brain;
mod check;
mod crossing;
mod design;
mod forge;
mod harness;
mod machine;
mod plumes;
mod port;
mod project;
mod reason;
mod roost;
mod sandbox;
mod top_bar;
mod update;
mod workspace;

pub use agent::{
    AgentAnswer, AgentCall, AgentSession, AskPersonError, Assignment, Beginning, BrainCallError,
    BrainLearn, ChatJob, DesignJob, Division, FilesKept, Finished, GiveBackError, Handoff, Inquiry,
    Job, OpenSessionError, Parent, ReadCheckout, ReadRepoError, RecordAnswerError,
    SaveHandoffError, SayStatusError, Seat, SplitWorkError, Standing, SubmitWorkError,
    SuggestWorkError, Whoami, WhoamiError, WithdrawError, WorkspaceProblem, WriteReplyError,
};
pub use atlas::{
    AreaFocus, AtlasActions, Clusters, LoadClustersError, LoadFocusError, LoadLineageError,
};
pub use board::{
    ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
    AssignItemError, BoardActions, ClaimItemError, DeleteItemsError, EditItemError, JudgeItemError,
    ListPlumesError, ListPricesError, ListQuestionsError, LoadBoardError, OfferAgainError,
    ReportChecksError, ReportStatusError, RequestContextError, SaveProgressError, SetPriceError,
    ShowItemError, SplitItemError, SubmitItemError, VerifyAgainError, WithdrawItemError,
    WithdrawQuestionError,
};
pub use brain::{
    BrainActions, BrainApi, BrainApiError, BrainAuthor, BrainBriefQuery, BrainSearch,
    BrainSearchHit, BrainWriteOutcome, BriefBrain, DesignerBrain, LoadBrainError, MOST_FOUND,
    MatchedBrainEntry, SearchEntriesError,
};
pub use check::{CheckEnd, CheckOrder, CheckOutcome, CheckRunner, RunCheckError};
pub use crossing::{Crossing, crossings};
pub use design::{
    AddProposedReposError, CloseThreadError, DecideQuestionError, DesignActions, DiscardDraftError,
    DraftWorkError, EditDecisionError, LoadThreadsError, ProposalActionError, RecordDecisionError,
    SayInThreadError, SendDraftsError, StartThreadError, SwitchDesignAgentError,
    add_proposed_repos,
};
pub use forge::{
    CiState, FailedCheck, Forge, MergeError, MergeMethod, OpenPullRequestError, PullRequest,
    ReadCiError,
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
    Area, AreaGraph, AreaLink, AskedQuestion, BoardView, BrainEntry, BrainView, Brief, BrokenPage,
    Card, CardLinks, CardState, CheckRun, Checked, ClusterBy, Column, ColumnKind, DEFAULT_HOPS,
    DESIGNER_AROUND, DecisionGroup, DecisionNode, DesignView, Designing, EntryKind, FOCUS_REACH,
    Filter as BrainFilter, Focus, Footprint, Found as BrainFound, Freshness as BrainFreshness,
    GaveUp, Graph as BrainGraph, How as BrainHow, ItemDetail, Layout as BrainLayout, LineageGraph,
    Links, MOST_HOPS, MoneyError, Neighbour, Overlap, PLUME_PRESENT, Pausing, ProgressEntry,
    QuestionNode, QuestionsView, ROOST_SILENT, RepoWanted, ReworkLink, Row as BrainRow, RunCost,
    Scope as BrainScope, SharedDesign, ShownStatus, StatusRow, ThreadView, VerificationNode,
    Weight, WorkNode, WorkResult, age_label, build_graph, date_label, dollars, overlap,
    parse_dollars, price_dollars, tokens_label, total_text,
};
pub use plumes::{PlumeActivity, PlumeRow, PlumesActions, PlumesView};
pub use port::{
    AcceptedProposal, Asking, Assignee, BoardApi, BoardApiError, BoardChanges, CheckReport,
    ClaimAction, DecidedQuestion, DesignApi, DesignApiError, Draft, Edited, ItemChanges, Judgement,
    ModelPrice, NewThread, PriceChange, PriceTextError, ProgressNote, ProposalAcceptance,
    Questions, ReplacedDraft, Replies, Reply, RunReport, SentDrafts, Snapshot, SplitMade,
    Splitting, StatusSaid, Submission, Threads, replaced_words,
};
pub use project::{
    Accepted, Archival, OpenWork, OtherWork, ProjectApi, ProjectApiError, ProjectList, ProjectOpen,
    ProjectView, Proposing, WorkBrief,
};
pub use reason::full_reason;
pub use roost::{
    AdmitError, Admittance, AgentDoor, ChosenIdentity, Clock, Conversation, DiskPlan, Doing, Duty,
    GitIdentity, Heard, IdentityError, IdentitySource, Keeper, LoadRecordError, Moment,
    NO_IDENTITY, Offered, OfferedFolder, Pace, PlumeRecord, PlumeRecords, PlumeSetup, PlumeStatus,
    Removal, Removed, Role, Roost, RoostControl, RoostControlError, RoostPorts, RoostStatus,
    SHIM_FOLDERS, SaveRecordError, ShimFolder, Tally, Toolchain, ToolchainError, ToolchainVariable,
    Transcript, shim_folders,
};
pub use sandbox::{Limit, Sandbox, SandboxError, SandboxPolicy};
pub use top_bar::{Choice, Entry, Face, Look, Next, Panel, TopBar, Window};
pub use update::{
    Backup, BoardBackup, BoardBackupError, COMING_UP, InstallUpdateError, LookForUpdateError,
    Packages, PackagesError, Release, UpdateNotes, UpdateNotesError, UpdateOutcome, Updater,
    UpdatesView,
};
pub use workspace::{
    Changes, CheckoutError, CheckoutOrder, CleanError, DeleteBranchError, DiscardError, Leftovers,
    Mergeability, MergeabilityError, Needed, Opening, Place, PrepareError, Prepared, PublishError,
    Published, Reach, ReachError, ReadOrder, ReadingOrder, RemoteAddress, ReplayError, ReplayOrder,
    Replayed, RepoSource, ResumeError, Resumed, Review, ReviewError, ReviewOrder, SaveError, Saved,
    SavedKind, SavedWork, SharedCopy, StartFrom, Submitted, Trimmed, UnsavedWork, WorkOrder,
    Workspaces,
};
