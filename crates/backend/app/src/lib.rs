//! Board use cases and the ports they drive.

mod accept_chat_proposal;
mod act_on_claim;
mod add_item;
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
mod close_thread;
mod curate_item;
mod decide_question;
mod discard_draft;
mod draft_work;
mod edit_decision;
mod file_thread;
mod get_item;
mod keep_chat_reply;
mod linked_issues;
mod list_board;
mod list_plumes;
mod list_projects;
mod list_questions;
mod list_threads;
mod offer_again;
mod on_question;
mod open_big_picture;
mod open_rework;
mod plume_costs;
mod ports;
mod prices;
mod proposals;
mod question_threads;
mod read_project;
mod record_decision;
mod remove_project;
mod replies;
mod report_checks;
mod report_status;
mod report_usage;
mod request_context;
mod rewrite;
mod save_progress;
mod say_in_project;
mod say_in_thread;
mod search_brain;
mod send_drafts;
mod split_item;
mod start_project;
mod start_thread;
mod submit_item;
mod suggest_item;
mod take_work;
mod verify_again;
mod withdraw_question;

pub use accept_chat_proposal::{
    AcceptChatProposal, AcceptChatProposalError, AcceptedChatProposal, DiscardChatProposal,
    DiscardChatProposalError,
};
pub use act_on_claim::{ActOnClaim, ActOnClaimError, ClaimAction};
pub use add_item::{AddItem, AddItemError, NewItem};
pub use allow_item::{AllowItem, AllowItemError};
pub use answer_in_chat::{AnswerInChat, AnswerInChatError};
pub use answer_question::{AnswerQuestion, AnswerQuestionError};
pub use archive_work::{ArchiveWork, ArchiveWorkError, Archived, RestoreWork, RestoreWorkError};
pub use ask_question::{AskQuestion, AskQuestionError};
pub use assign_item::{AssignItem, AssignItemError};
pub use brain_brief::{
    BriefBrain, BriefBrainError, DesignerBrain, DesignerBrainError, DesignerContext, MatchedBrain,
    MatchedEntry, WriteBrain, WriteBrainError, WriteOutcome,
};
pub use brain_store::{
    Author, Brain, BrainStore, BrainStoreError, Edit, Freshness, Kept, Overlap, Written,
};
pub use chat_ideas::work_ideas;
pub use claim_item::{ClaimItem, ClaimItemError};
pub use close_thread::{CloseThread, CloseThreadError};
pub use curate_item::{
    DeleteItems, DeleteItemsError, EditItem, EditItemError, WithdrawItem, WithdrawItemError,
};
pub use decide_question::{DecideQuestion, DecideQuestionError, Decided};
pub use discard_draft::{DiscardDraft, DiscardDraftError};
pub use draft_work::{DraftWork, DraftWorkError};
pub use edit_decision::{EditDecision, EditDecisionError};
pub use file_thread::{FileThread, FileThreadError};
pub use get_item::{
    GetItem, GetItemError, ItemView, PricedDesign, PricedSession, RepoWanted, SharedDesign,
};
pub use keep_chat_reply::{KeepChatReply, KeepChatReplyError};
pub use linked_issues::{LinkedIssue, ReadLinkedIssues, ReadLinkedIssuesError};
pub use list_board::{Board, ListBoard, ListBoardError};
pub use list_plumes::{ListPlumes, ListPlumesError};
pub use list_projects::{ListProjects, ListProjectsError, ProjectList, ProjectOpen};
pub use list_questions::{AskedQuestion, ListQuestions, ListQuestionsError, Questions};
pub use list_threads::{ListThreads, ListThreadsError, ThreadView, Threads};
pub use offer_again::{OfferAgain, OfferAgainError};
pub use open_big_picture::{OpenBigPicture, OpenBigPictureError};
pub use open_rework::{OpenRework, OpenReworkError};
pub use plume_costs::{ListPlumeCosts, ListPlumeCostsError};
pub use ports::{
    Change, ChatStore, ChatWriteError, Clock, Detail, IdeasWrite, InsertError, ItemStore,
    ItemStoreError, PresenceStore, Revision, Stored, StoredThread, TakeError, ThreadChange,
    ThreadStore, TrackedIssue, Tracker, TrackerError, UpdateError, UsageStore, WorkAsked,
};
pub use prices::{ListPrices, ListPricesError, NewPrice, SetPrice, SetPriceError};
pub use proposals::{
    AcceptProposal, AcceptProposalError, AcceptedProposal, Accepting, DiscardProposal,
    DiscardProposalError,
};
pub use question_threads::{OpenQuestionThreads, OpenQuestionThreadsError};
pub use read_project::{OpenWork, ProjectView, ReadProject, ReadProjectError};
pub use record_decision::{RecordDecision, RecordDecisionError};
pub use remove_project::{RemoveProject, RemoveProjectError, RemoveWork};
pub use replies::{
    KeepReply, KeepReplyError, ReplyInThread, ReplyInThreadError, SwitchDesignAgent,
    SwitchDesignAgentError, TakeReply, TakeReplyError,
};
pub use report_checks::{CheckReport, ReportChecks, ReportChecksError};
pub use report_status::{ReportStatus, ReportStatusError};
pub use report_usage::{ReportDesignUsage, ReportDesignUsageError, ReportUsage, ReportUsageError};
pub use request_context::{RequestContext, RequestContextError};
pub use save_progress::{SaveProgress, SaveProgressError};
pub use say_in_project::{SayInProject, SayInProjectError};
pub use say_in_thread::{SayInThread, SayInThreadError};
pub use search_brain::{
    Cached, Embedder, EmbedderError, Found, FoundEntries, FoundEntry, Ranking, SearchBrain,
    SearchBrainError, VectorCache, VectorCacheError,
};
pub use send_drafts::{SendDrafts, SendDraftsError, SentDrafts};
pub use split_item::{Split, SplitItem, SplitItemError};
pub use start_project::{StartProject, StartProjectError};
pub use start_thread::{NewThread, StartThread, StartThreadError};
pub use submit_item::{Submission, SubmitItem, SubmitItemError};
pub use suggest_item::SuggestItem;
pub use take_work::{
    OtherWork, ReadWorkBrief, ReadWorkBriefError, TakeWork, TakeWorkError, WorkBrief,
};
pub use verify_again::{VerifyAgain, VerifyAgainError};
pub use withdraw_question::{WithdrawQuestion, WithdrawQuestionError};

/// How many times a use case rereads an item after losing a race to update it.
pub const MAX_ATTEMPTS: usize = 3;
