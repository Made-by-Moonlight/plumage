//! What a person or plume can do with the board, whatever screen or command line drives it, and
//! what running an agent needs from its harness and its workspace.

mod agent;
mod atlas;
mod board;
mod brain;
mod check;
mod crossing;
mod designer_context;
mod designs_shown;
mod feature_page;
mod folds;
mod forge;
mod harness;
mod host_tokens;
mod keyring;
mod machine;
mod pictures;
mod pieces;
mod planned;
mod plumes;
mod port;
mod project;
mod reason;
mod repo_check;
mod roost;
mod sandbox;
mod top_bar;
mod under_way;
mod update;
mod watched;
mod workspace;

pub use agent::{
    AgentAnswer, AgentCall, AgentSession, AskPersonError, Assignment, Beginning, BrainCallError,
    BrainLearn, ChatJob, Division, FilesKept, Finished, GiveBackError, Handoff, Inquiry, Job,
    OpenSessionError, Parent, PointAnswer, ReadCheckout, ReadRepoError, SaveHandoffError,
    SayStatusError, Seat, SignedDesign, SplitWorkError, Standing, SubmitWorkError,
    SuggestWorkError, Whoami, WhoamiError, WithdrawError, WorkspaceProblem, WriteReplyError,
};
pub use atlas::{
    AreaFocus, AtlasActions, Clusters, LoadClustersError, LoadFocusError, LoadLineageError,
};
pub use board::{
    ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
    AssignItemError, BoardActions, ClaimItemError, DeleteItemsError, EditItemError, JudgeItemError,
    ListPlumesError, ListPricesError, ListQuestionsError, LoadBoardError, Loaded, OfferAgainError,
    OpenReworkError, ReportChecksError, ReportMergeError, ReportStatusError, RequestContextError,
    SaveProgressError, SetPriceError, ShowItemError, SplitItemError, SubmitItemError,
    VerifyAgainError, WithdrawItemError, WithdrawQuestionError,
};
pub use brain::{
    BrainActions, BrainApi, BrainApiError, BrainAuthor, BrainBriefQuery, BrainSearch,
    BrainSearchHit, BrainWriteOutcome, BriefBrain, LoadBrainError, MOST_FOUND, MatchedBrainEntry,
    SearchEntriesError,
};
pub use check::{CheckEnd, CheckOrder, CheckOutcome, CheckRunner, ProgramFinder, RunCheckError};
pub use crossing::{Crossing, crossings};
pub use designer_context::{DesignerContext, DesignerKnows};
pub use designs_shown::{ShownDesign, show_designs};
pub use feature_page::{FeaturePageActions, LoadFeatureError};
pub use folds::{ThreadFolds, ThreadFoldsError};
pub use forge::{
    Allowance, CiState, FailedCheck, Forge, HostLogin, MOST_PULLS_PER_LOOK, MergeError,
    MergeMethod, OpenPullRequestError, PullLook, PullLooks, PullRequest, PullState, ReadCiError,
    ReleaseRun, ReleaseState, RepoLookup, SettledPull,
};
pub use harness::{
    ASKED_BY_VARIABLE, CommandAccess, DESIGNER_VARIABLE, EnvVar, HOME_VARIABLE, HarnessDefinition,
    HarnessEvent, HarnessMissing, HarnessSession, Harnesses, InstructionChannel, KnownProcess,
    LoginNeeded, McpServer, McpToolMark, PermissionPolicy, PlumageCommand, PromptError,
    RELAY_SOCKET_VARIABLE, SERVER_VARIABLE, SessionId, SessionLaunch, SessionMarker, SessionTrace,
    SessionWitness, StartSessionError, StopSessionError, ToolCall, ToolKind, ToolStatus, TurnEnd,
};
pub use host_tokens::tokens_withheld_from;
pub use keyring::{Keyring, KeyringEntry, KeyringError, KeyringLogin};
pub use machine::{
    LocalServices, Machine, Program, QuitPlumageError, ServiceError, ServiceManager, ServiceState,
    StartPlumageError,
};
pub use pictures::{DesignPictures, DrawError};
pub use pieces::PieceActions;
pub use planned::{AimError, IdeaLevelError, LoadPlannedError, PlannedActions};
pub use plumage_client_domain::{
    AerieRow, AerieSwitch, AerieView, Alone, Area, AreaGraph, AreaLink, Asked, AskedKind,
    AskedQuestion, Attention, AwaitedDesign, BoardView, BrainEntry, BrainView, Brief, BrokenPage,
    CONTEXT_LIMIT, Card, CardLinks, CardState, CheckRun, Checked, ClusterBy, Column, ColumnKind,
    DEFAULT_HOPS, DecisionGroup, DecisionNode, EntryKind, EventKind, FOCUS_REACH, Feature,
    FeatureEvent, FeatureLine, FeaturePage, FeaturePieces, FeatureTalk, FeatureThread,
    Filter as BrainFilter, Focus, Footprint, Found as BrainFound, Freshness as BrainFreshness,
    GateStop, GaveUp, Graph as BrainGraph, Happened, HeldBack, Home, How as BrainHow, IssueReading,
    IssueText, ItemDetail, Layout as BrainLayout, LeftOut, LineageGraph, LinkedIssue, Links,
    MOST_HOPS, MoneyError, Neighbour, Overlap, PLUME_PRESENT, Pausing, Piece, PieceLog, PieceRow,
    PieceSaid, PieceSpan, PieceStep, PieceTick, Pieces, Pin as TalkPin, Planned, PlannedFeature,
    PlannedIdea, PlannedStanding, ProgressEntry, ProjectFeatures, QuestionNode, QuestionsView,
    ROOST_SILENT, Related, RepoWanted, ReworkLink, Row as BrainRow, RunCost, Said,
    Scope as BrainScope, Searchable, SessionRef, SharedDesign, ShownStatus, Speaker as TalkSpeaker,
    Split, StatusRow, Taking, TalkLine, TimeShare, UnderWay, UnreadIssue, VerificationNode,
    WaitingOnPerson, Weight, WorkNode, WorkResult, age_label, build_graph, date_label, dollars,
    find_lines, overlap, parse_dollars, price_dollars, read_in_full_hint, span_label, tokens_label,
    total_text,
};
pub use plumes::{PlumeActivity, PlumeRow, PlumesActions, PlumesView};
pub use port::{
    Asking, Assigned, Assignee, BoardApi, BoardApiError, BoardChanges, CheckReport, ClaimAction,
    Draft, Edited, ItemChanges, Judgement, ModelPrice, PriceChange, PriceTextError, ProgressNote,
    Questions, Reply, RunReport, Snapshot, SplitMade, Splitting, StatusSaid, Submission,
};
pub use project::{
    Accepted, Archival, OpenWork, OtherWork, ProjectAerie, ProjectApi, ProjectApiError,
    ProjectGates, ProjectList, ProjectOpen, ProjectView, Proposing, Suspended, WorkBrief,
};
pub use project::{IdeaSourceView, IdeaView, ProjectIdeas};
pub use reason::full_reason;
pub use repo_check::{HostUnfit, InspectError, RepoProblem};
pub use roost::{
    AdmitError, Admittance, AgentDoor, Awaited, ChosenIdentity, Clock, Conversation, DiskPlan,
    DiskUse, Doing, Duty, Enforcement, GitIdentity, Heard, IdentityError, IdentitySource, Keeper,
    LoadRecordError, MachineSize, Moment, NO_IDENTITY, Offered, OfferedFolder, Pace, PlumeRecord,
    PlumeRecords, PlumeSetup, PlumeStatus, REMOTE_CUT_OFF, Removal, Removed, ResourceChoice,
    ResourceGovernor, ResourceLimit, Role, Roost, RoostControl, RoostControlError, RoostPorts,
    RoostStatus, SHIM_FOLDERS, SaveRecordError, ShimFolder, Stage, Tally, Toolchain,
    ToolchainError, ToolchainVariable, Transcript, Waiting, WaitingWork, Watcher, chat_notice,
    plumes_words, shim_folders, waiting_work,
};
pub use sandbox::{Limit, OwnCopy, Sandbox, SandboxError, SandboxPolicy, Wrapped};
pub use top_bar::{Choice, Entry, Face, Look, Next, Panel, TopBar, Window};
pub use under_way::{LoadUnderWayError, UnderWayActions};
pub use update::{
    Backup, BoardBackup, BoardBackupError, COMING_UP, FAILED_LOOKS_BEFORE_SAYING,
    InstallUpdateError, Installed, LookForMissedError, LookForUpdateError, MissedRelease,
    NewestRelease, NewestReleaseError, Packages, PackagesError, REACH_GRACE, REACH_LOOK, Release,
    Releases, UpdateNotes, UpdateNotesError, UpdateOutcome, UpdateWatch, Updater, UpdatesView,
    look_for_missed, missed_release,
};
pub use watched::{
    Outcome, Presence, Pulse, SessionRead, WatchActions, WatchEntry, Watched, WatchedCommand,
    WatchedLine, WatchedPlume, WatchedWhat, WatchedWork, took_words,
};
pub use workspace::{
    Changes, CheckoutError, CheckoutOrder, CleanError, DeleteBranchError, DesignOrder,
    DiscardError, DiskSpace, Freshness, Leftovers, Mergeability, MergeabilityError, Needed,
    Opening, PICTURES_FOLDER, Picture, Place, PrepareError, Prepared, PublishError, Published,
    Reach, ReachError, ReadOrder, Reading, ReadingOrder, RemoteAddress, ReplayError, ReplayOrder,
    Replayed, RepoSource, ResumeError, Resumed, Review, ReviewError, ReviewOrder, SaveError, Saved,
    SavedKind, SavedWork, SharedCopy, StartFrom, Stranger, Submitted, Trimmed, UnsavedWork,
    WorkOrder, Workspaces,
};
