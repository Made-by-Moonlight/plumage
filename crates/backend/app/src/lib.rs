//! Board use cases and the ports they drive.

mod accept_chat_proposal;
mod act_on_claim;
mod add_item;
mod aerie;
mod allow_item;
mod answer_in_chat;
mod answer_question;
mod archive_work;
mod ask_question;
mod assign_item;
mod brain_brief;
mod brain_store;
mod chat_ideas;
mod claim_item;
mod curate_item;
mod design_previews;
mod following;
mod get_item;
mod ideas;
mod join_work;
mod keep_chat_reply;
mod linked_issues;
mod list_board;
mod list_designs;
mod list_plumes;
mod list_projects;
mod list_questions;
mod merge_gates;
mod offer_again;
mod on_question;
mod open_rework;
mod plume_costs;
mod ports;
mod prices;
mod read_design;
mod read_project;
mod remove_project;
mod report_checks;
mod report_merge;
mod report_status;
mod report_usage;
mod request_context;
mod save_progress;
mod say_in_project;
mod search_brain;
mod settle_in_chat;
mod sign_off_design;
mod signed_designs;
mod small_differences;
mod spec;
mod split_item;
mod start_project;
mod submit_item;
mod suggest_item;
mod suspend_project;
mod take_work;
mod verify_again;
mod waiting_questions;
mod wake_aerie;
mod withdraw_question;
mod work_waits;

pub use accept_chat_proposal::{
    AcceptChatProposal, AcceptChatProposalError, AcceptedChatProposal, DiscardChatProposal,
    DiscardChatProposalError,
};
pub use act_on_claim::{ActOnClaim, ActOnClaimError, ClaimAction};
pub use add_item::{AddItem, AddItemError, NewItem};
pub use aerie::{
    AerieLook, ReadAerie, ReadAerieError, RecordAerieAct, RecordAerieActError, SetAerieAllowed,
    SetAerieAllowedError, SetAerieLimit, SetAerieLimitError,
};
pub use allow_item::{AllowItem, AllowItemError};
pub use answer_in_chat::{AnswerInChat, AnswerInChatError, Answered, Reply};
pub use answer_question::{AnswerQuestion, AnswerQuestionError};
pub use archive_work::{ArchiveWork, ArchiveWorkError, Archived, RestoreWork, RestoreWorkError};
pub use ask_question::{AskQuestion, AskQuestionError};
pub use assign_item::{AssignItem, AssignItemError};
pub use brain_brief::{
    BriefBrain, BriefBrainError, MatchedBrain, MatchedEntry, WriteBrain, WriteBrainError,
    WriteOutcome,
};
pub use brain_store::{
    Author, Brain, BrainStore, BrainStoreError, Edit, Freshness, Kept, Overlap, Written,
};
pub use chat_ideas::work_ideas;
pub use claim_item::{ClaimItem, ClaimItemError};
pub use curate_item::{
    DeleteItems, DeleteItemsError, EditItem, EditItemError, WithdrawItem, WithdrawItemError,
};
pub use design_previews::{
    KeepPreview, KeepPreviewError, ListPreviewed, ListPreviewedError, ReadPreview, ReadPreviewError,
};
pub use get_item::{
    GetItem, GetItemError, ItemView, PricedDesign, PricedSession, RepoWanted, SharedDesign,
};
pub use ideas::{
    ConnectIdeas, ConnectIdeasError, DisconnectIdeas, DisconnectIdeasError, MOST_WORKED_OUT_AHEAD,
    ReadIdeas, ReadIdeasError, SetIdeaLevel, SetIdeaLevelError, SyncIdeas, SyncIdeasError,
};
pub use join_work::{JoinWork, JoinWorkError};
pub use keep_chat_reply::{KeepChatReply, KeepChatReplyError};
pub use linked_issues::{LinkedIssue, ReadLinkedIssues, ReadLinkedIssuesError};
pub use list_board::{Board, ListBoard, ListBoardError};
pub use list_designs::{ListDesigns, ListDesignsError};
pub use list_plumes::{ListPlumes, ListPlumesError};
pub use list_projects::{ListProjects, ListProjectsError, ProjectList, ProjectOpen};
pub use list_questions::{AskedQuestion, ListQuestions, ListQuestionsError, Questions};
pub use merge_gates::{
    ChangeMergeGates, ChangeMergeGatesError, ItemMergeGates, ProjectGates, ReadMergeGates,
    ReadMergeGatesError,
};
pub use offer_again::{OfferAgain, OfferAgainError};
pub use open_rework::{OpenRework, OpenReworkError};
pub use plume_costs::{ListPlumeCosts, ListPlumeCostsError};
pub use ports::{
    AerieStore, Change, ChatStore, ChatWriteError, Clock, Detail, IdeaStore, IdeasWrite,
    InsertError, ItemStore, ItemStoreError, PresenceStore, Revision, SeenIdeas, SpecStore, Stored,
    SuspensionWrite, TakeError, TrackedIssue, Tracker, TrackerError, UpdateError, UsageStore,
    WorkAsked, WorkWaitStore,
};
pub use prices::{ListPrices, ListPricesError, NewPrice, SetPrice, SetPriceError};
pub use read_design::{ReadDesign, ReadDesignError};
pub use read_project::{OpenWork, ProjectView, ReadProject, ReadProjectError};
pub use remove_project::{RemoveProject, RemoveProjectError, RemoveWork};
pub use report_checks::{CheckReport, ReportChecks, ReportChecksError};
pub use report_merge::{ReportMerge, ReportMergeError};
pub use report_status::{ReportStatus, ReportStatusError};
pub use report_usage::{ReportDesignUsage, ReportDesignUsageError, ReportUsage, ReportUsageError};
pub use request_context::{RequestContext, RequestContextError};
pub use save_progress::{SaveProgress, SaveProgressError};
pub use say_in_project::{SayInProject, SayInProjectError};
pub use search_brain::{
    Cached, Embedder, EmbedderError, Found, FoundEntries, FoundEntry, Ranking, SearchBrain,
    SearchBrainError, VectorCache, VectorCacheError,
};
pub use settle_in_chat::{SettleInChat, SettleInChatError};
pub use sign_off_design::{ListSignOffs, ListSignOffsError, SignOffDesign, SignOffDesignError};
pub use spec::{
    ReadSpec, ReadSpecError, ReportBuiltDifferently, ReportBuiltDifferentlyError, RewriteSpecLine,
    RewriteSpecLineError, SpecCauseError, WriteSpecLine, WriteSpecLineError,
};
pub use split_item::{Split, SplitItem, SplitItemError};
pub use start_project::{StartProject, StartProjectError};
pub use submit_item::{Submission, SubmitItem, SubmitItemError};
pub use suggest_item::SuggestItem;
pub use suspend_project::{
    SuspendProject, SuspendProjectError, Suspended, UnsuspendProject, UnsuspendProjectError,
};
pub use take_work::{
    OtherWork, ReadWorkBrief, ReadWorkBriefError, TakeWork, TakeWorkError, WorkBrief,
};
pub use verify_again::{VerifyAgain, VerifyAgainError};
pub use wake_aerie::{WakeAerie, WakeAerieError, Woke};
pub use withdraw_question::{WithdrawQuestion, WithdrawQuestionError};

/// How many times a use case rereads an item after losing a race to update it.
pub const MAX_ATTEMPTS: usize = 3;
pub use work_waits::{
    AddWorkWait, AddWorkWaitError, ReadWorkWaits, ReadWorkWaitsError, RemoveWorkWait,
    RemoveWorkWaitError,
};
