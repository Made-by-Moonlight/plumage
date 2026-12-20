use plumage_client_domain::DesignView;
use plumage_kernel::{
    AnswerText, Decision, DecisionId, DraftItem, Fault, ItemName, PlumeName, Proposal, ProposalId,
    Prose, QuestionId, RepoName, Ruling, Thread, ThreadFiling, ThreadId,
};

use crate::port::replaced_words;
use crate::{
    AcceptedProposal, DecidedQuestion, DesignApi, DesignApiError, NewThread, ProposalAcceptance,
    RemoteAddress, ReplacedDraft, RepoSource, RoostControl, RoostControlError, SentDrafts,
};

/// Loading the design threads failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadThreadsError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn load_threads_failed(error: DesignApiError) -> LoadThreadsError {
    match error {
        DesignApiError::Unreachable(fault) => LoadThreadsError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => LoadThreadsError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => LoadThreadsError::ServerMisbehaved(Some(fault)),
        DesignApiError::ThreadNotFound
        | DesignApiError::ThreadClosed { .. }
        | DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::QuestionWithdrawn { .. }
        | DesignApiError::Contended
        | DesignApiError::ProposalNotFound
        | DesignApiError::OnlyProposes { .. }
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::InvalidFields(_) => LoadThreadsError::ServerMisbehaved(None),
    }
}

/// Starting a thread failed.
#[derive(Debug, thiserror::Error)]
pub enum StartThreadError {
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("there is no decision {0} to follow")]
    UnknownDecision(DecisionId),
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn start_thread_failed(error: DesignApiError) -> StartThreadError {
    match error {
        DesignApiError::Contended => StartThreadError::Contended,
        DesignApiError::UnknownDecision(decision) => StartThreadError::UnknownDecision(decision),
        DesignApiError::InvalidFields(fields) => StartThreadError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => StartThreadError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => StartThreadError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => StartThreadError::ServerMisbehaved(Some(fault)),
        DesignApiError::ThreadNotFound
        | DesignApiError::ThreadClosed { .. }
        | DesignApiError::DecisionNotFound
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::OnlyProposes { .. }
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::QuestionWithdrawn { .. } => StartThreadError::ServerMisbehaved(None),
    }
}

/// Writing in a thread failed.
#[derive(Debug, thiserror::Error)]
pub enum SayInThreadError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn say_in_thread_failed(error: DesignApiError) -> SayInThreadError {
    match error {
        DesignApiError::ThreadNotFound => SayInThreadError::NotFound,
        DesignApiError::ThreadClosed { by } => SayInThreadError::Closed { by },
        DesignApiError::Contended => SayInThreadError::Contended,
        DesignApiError::InvalidFields(fields) => SayInThreadError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => SayInThreadError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => SayInThreadError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => SayInThreadError::ServerMisbehaved(Some(fault)),
        DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::OnlyProposes { .. }
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::QuestionWithdrawn { .. } => SayInThreadError::ServerMisbehaved(None),
    }
}

/// Closing or reopening a thread failed.
#[derive(Debug, thiserror::Error)]
pub enum CloseThreadError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn close_thread_failed(error: DesignApiError) -> CloseThreadError {
    match error {
        DesignApiError::ThreadNotFound => CloseThreadError::NotFound,
        DesignApiError::Contended => CloseThreadError::Contended,
        DesignApiError::InvalidFields(fields) => CloseThreadError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => CloseThreadError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => CloseThreadError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => CloseThreadError::ServerMisbehaved(Some(fault)),
        DesignApiError::ThreadClosed { .. }
        | DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::OnlyProposes { .. }
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::QuestionWithdrawn { .. } => CloseThreadError::ServerMisbehaved(None),
    }
}

/// Recording a decision failed.
#[derive(Debug, thiserror::Error)]
pub enum RecordDecisionError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn record_decision_failed(error: DesignApiError) -> RecordDecisionError {
    match error {
        DesignApiError::ThreadNotFound => RecordDecisionError::NotFound,
        DesignApiError::ThreadClosed { by } => RecordDecisionError::Closed { by },
        DesignApiError::Contended => RecordDecisionError::Contended,
        DesignApiError::InvalidFields(fields) => RecordDecisionError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => RecordDecisionError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => RecordDecisionError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => RecordDecisionError::ServerMisbehaved(Some(fault)),
        DesignApiError::OnlyProposes { by } => RecordDecisionError::OnlyProposes { by },
        DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::QuestionWithdrawn { .. } => RecordDecisionError::ServerMisbehaved(None),
    }
}

/// Wording a decision anew failed.
#[derive(Debug, thiserror::Error)]
pub enum EditDecisionError {
    #[error("there is no decision with this id")]
    NotFound,
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn edit_decision_failed(error: DesignApiError) -> EditDecisionError {
    match error {
        DesignApiError::DecisionNotFound => EditDecisionError::NotFound,
        DesignApiError::Contended => EditDecisionError::Contended,
        DesignApiError::InvalidFields(fields) => EditDecisionError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => EditDecisionError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => EditDecisionError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => EditDecisionError::ServerMisbehaved(Some(fault)),
        DesignApiError::OnlyProposes { by } => EditDecisionError::OnlyProposes { by },
        DesignApiError::ThreadNotFound
        | DesignApiError::ThreadClosed { .. }
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::QuestionWithdrawn { .. } => EditDecisionError::ServerMisbehaved(None),
    }
}

/// Drafting work in a thread failed.
#[derive(Debug, thiserror::Error)]
pub enum DraftWorkError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("the thread has no decision {0}")]
    UnknownDecision(DecisionId),
    #[error("{0} was sent to the board and cannot change")]
    AlreadySent(ItemName),
    #[error("an item named {0} is on the board")]
    NameTaken(ItemName),
    #[error("there is no item or draft named {0} to finish first")]
    UnknownNeed(ItemName),
    #[error("the big-picture thread drafts no work; start a feature thread from it")]
    BigPicture,
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn draft_work_failed(error: DesignApiError) -> DraftWorkError {
    match error {
        DesignApiError::ThreadNotFound => DraftWorkError::NotFound,
        DesignApiError::ThreadClosed { by } => DraftWorkError::Closed { by },
        DesignApiError::UnknownDecision(decision) => DraftWorkError::UnknownDecision(decision),
        DesignApiError::DraftSent(item) => DraftWorkError::AlreadySent(item),
        DesignApiError::NameTaken(item) => DraftWorkError::NameTaken(item),
        DesignApiError::UnknownNeed(item) => DraftWorkError::UnknownNeed(item),
        DesignApiError::BigPicture => DraftWorkError::BigPicture,
        DesignApiError::Contended => DraftWorkError::Contended,
        DesignApiError::InvalidFields(fields) => DraftWorkError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => DraftWorkError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => DraftWorkError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => DraftWorkError::ServerMisbehaved(Some(fault)),
        DesignApiError::DecisionNotFound
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::OnlyProposes { .. }
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::QuestionWithdrawn { .. }
        | DesignApiError::TooLong { .. }
        | DesignApiError::ReplacesOtherDecision(_) => DraftWorkError::ServerMisbehaved(None),
    }
}

/// Taking a draft out of a thread failed.
#[derive(Debug, thiserror::Error)]
pub enum DiscardDraftError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("{0} was sent to the board and cannot change")]
    AlreadySent(ItemName),
    #[error("the thread has no draft named {0}")]
    NoSuchDraft(ItemName),
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn discard_draft_failed(error: DesignApiError) -> DiscardDraftError {
    match error {
        DesignApiError::ThreadNotFound => DiscardDraftError::NotFound,
        DesignApiError::ThreadClosed { by } => DiscardDraftError::Closed { by },
        DesignApiError::DraftSent(item) => DiscardDraftError::AlreadySent(item),
        DesignApiError::DraftNotFound(item) => DiscardDraftError::NoSuchDraft(item),
        DesignApiError::Contended => DiscardDraftError::Contended,
        DesignApiError::InvalidFields(fields) => DiscardDraftError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => DiscardDraftError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => DiscardDraftError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => DiscardDraftError::ServerMisbehaved(Some(fault)),
        DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::OnlyProposes { .. }
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::QuestionWithdrawn { .. } => DiscardDraftError::ServerMisbehaved(None),
    }
}

/// Sending a thread's drafts to the board failed; none of them is on it.
#[derive(Debug, thiserror::Error)]
pub enum SendDraftsError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("the thread has nothing drafted to send")]
    NothingToSend,
    #[error("an item named {0} is on the board")]
    NameTaken(ItemName),
    #[error("there is no item or draft named {0} to finish first")]
    UnknownNeed(ItemName),
    #[error(
        "{item} names no checks and the server has no default checks for {repo}; name its checks"
    )]
    NoChecks { item: ItemName, repo: RepoName },
    #[error("{0} names no repo; name the one repo it changes")]
    NoRepo(ItemName),
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn send_drafts_failed(error: DesignApiError) -> SendDraftsError {
    match error {
        DesignApiError::ThreadNotFound => SendDraftsError::NotFound,
        DesignApiError::ThreadClosed { by } => SendDraftsError::Closed { by },
        DesignApiError::NothingToSend => SendDraftsError::NothingToSend,
        DesignApiError::NameTaken(item) => SendDraftsError::NameTaken(item),
        DesignApiError::UnknownNeed(item) => SendDraftsError::UnknownNeed(item),
        DesignApiError::Contended => SendDraftsError::Contended,
        DesignApiError::InvalidFields(fields) => SendDraftsError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => SendDraftsError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => SendDraftsError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => SendDraftsError::ServerMisbehaved(Some(fault)),
        DesignApiError::OnlyProposes { by } => SendDraftsError::OnlyProposes { by },
        DesignApiError::NoChecks { item, repo } => SendDraftsError::NoChecks { item, repo },
        DesignApiError::NoRepo(item) => SendDraftsError::NoRepo(item),
        DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NotFromAThread
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::QuestionWithdrawn { .. } => SendDraftsError::ServerMisbehaved(None),
    }
}

/// Answering a question as a decision of its thread failed.
#[derive(Debug, thiserror::Error)]
pub enum DecideQuestionError {
    #[error("there is no question with this id")]
    NotFound,
    #[error("the question is about an item that did not come from a design thread")]
    NotFromAThread,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    Withdrawn { by: PlumeName },
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn decide_question_failed(error: DesignApiError) -> DecideQuestionError {
    match error {
        DesignApiError::QuestionNotFound => DecideQuestionError::NotFound,
        DesignApiError::NotFromAThread => DecideQuestionError::NotFromAThread,
        DesignApiError::AlreadyAnswered { by } => DecideQuestionError::AlreadyAnswered { by },
        DesignApiError::QuestionWithdrawn { by } => DecideQuestionError::Withdrawn { by },
        DesignApiError::ThreadClosed { by } => DecideQuestionError::Closed { by },
        DesignApiError::Contended => DecideQuestionError::Contended,
        DesignApiError::InvalidFields(fields) => DecideQuestionError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => DecideQuestionError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => DecideQuestionError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => DecideQuestionError::ServerMisbehaved(Some(fault)),
        DesignApiError::OnlyProposes { by } => DecideQuestionError::OnlyProposes { by },
        DesignApiError::ThreadNotFound
        | DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NameTaken(_)
        | DesignApiError::ProposalNotFound
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. }
        | DesignApiError::UnknownNeed(_) => DecideQuestionError::ServerMisbehaved(None),
    }
}

/// Turning the design agent on or off failed.
#[derive(Debug, thiserror::Error)]
pub enum SwitchDesignAgentError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn switch_failed(error: DesignApiError) -> SwitchDesignAgentError {
    match error {
        DesignApiError::ThreadNotFound => SwitchDesignAgentError::NotFound,
        DesignApiError::ThreadClosed { by } => SwitchDesignAgentError::Closed { by },
        DesignApiError::Contended => SwitchDesignAgentError::Contended,
        DesignApiError::InvalidFields(fields) => SwitchDesignAgentError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => SwitchDesignAgentError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => SwitchDesignAgentError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => SwitchDesignAgentError::ServerMisbehaved(Some(fault)),
        DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::NameTaken(_)
        | DesignApiError::UnknownNeed(_)
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::QuestionWithdrawn { .. }
        | DesignApiError::ProposalNotFound
        | DesignApiError::ProposalHandled { .. }
        | DesignApiError::OnlyProposes { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::NoChecks { .. }
        | DesignApiError::NoRepo(_)
        | DesignApiError::BigPicture
        | DesignApiError::ReplacesOtherDecision(_)
        | DesignApiError::TooLong { .. } => SwitchDesignAgentError::ServerMisbehaved(None),
    }
}

/// Taking or putting aside what a designer proposed failed.
#[derive(Debug, thiserror::Error)]
pub enum ProposalActionError {
    #[error("there is no such proposal")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("{by} already {} this proposal", if *accepted { "accepted" } else { "put aside" })]
    AlreadyHandled { by: PlumeName, accepted: bool },
    #[error("an item named {0} is on the board; ask the designer to rename it")]
    NameTaken(ItemName),
    #[error("{0} is not on the board and not proposed with it; ask the designer to revise it")]
    UnknownNeed(ItemName),
    #[error(
        "{item} names no checks and the server has none for {repo}; ask the designer to name them"
    )]
    NoChecks { item: ItemName, repo: RepoName },
    #[error("{0} names no repo; give it one, or ask the designer to name it")]
    NoRepo(ItemName),
    /// Accept again replacing them, once the person agrees.
    #[error("accepting it replaces drafts of other decisions: {}", replaced_words(.0))]
    Replaces(Vec<ReplacedDraft>),
    #[error("others kept changing this thread; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

fn proposal_failed(error: DesignApiError) -> ProposalActionError {
    match error {
        DesignApiError::ProposalNotFound | DesignApiError::ThreadNotFound => {
            ProposalActionError::NotFound
        }
        DesignApiError::ThreadClosed { by } => ProposalActionError::Closed { by },
        DesignApiError::OnlyProposes { by } => ProposalActionError::OnlyProposes { by },
        DesignApiError::ProposalHandled { by, accepted } => {
            ProposalActionError::AlreadyHandled { by, accepted }
        }
        DesignApiError::NameTaken(name) => ProposalActionError::NameTaken(name),
        DesignApiError::UnknownNeed(name) => ProposalActionError::UnknownNeed(name),
        DesignApiError::NoChecks { item, repo } => ProposalActionError::NoChecks { item, repo },
        DesignApiError::NoRepo(item) => ProposalActionError::NoRepo(item),
        DesignApiError::ReplacesOtherDecision(replaced) => ProposalActionError::Replaces(replaced),
        DesignApiError::Contended => ProposalActionError::Contended,
        DesignApiError::InvalidFields(fields) => ProposalActionError::InvalidFields(fields),
        DesignApiError::Unreachable(fault) => ProposalActionError::ServerUnreachable(fault),
        DesignApiError::BoardUnavailable => ProposalActionError::BoardUnavailable,
        DesignApiError::BadResponse(fault) => ProposalActionError::ServerMisbehaved(Some(fault)),
        DesignApiError::DecisionNotFound
        | DesignApiError::UnknownDecision(_)
        | DesignApiError::DraftNotFound(_)
        | DesignApiError::DraftSent(_)
        | DesignApiError::NothingToSend
        | DesignApiError::NotFromAThread
        | DesignApiError::QuestionNotFound
        | DesignApiError::AlreadyAnswered { .. }
        | DesignApiError::QuestionWithdrawn { .. }
        | DesignApiError::ReplyNotAwaited { .. }
        | DesignApiError::DraftedTwice(_)
        | DesignApiError::BigPicture
        | DesignApiError::TooLong { .. } => ProposalActionError::ServerMisbehaved(None),
    }
}

/// Everything a person can do in design threads, whatever screen or command line drives it.
pub struct DesignActions<'a, A> {
    pub api: &'a A,
}

impl<A: DesignApi> DesignActions<'_, A> {
    pub async fn load(&self) -> Result<DesignView, LoadThreadsError> {
        let threads = self.api.threads().await.map_err(load_threads_failed)?;
        Ok(DesignView {
            now: threads.now,
            threads: threads.threads,
            designers: threads.designers,
        })
    }

    /// The accepted proposal an item on the board came from, if it came from one.
    pub async fn proposal_of(&self, item: &ItemName) -> Result<Option<Proposal>, LoadThreadsError> {
        let threads = self.api.threads().await.map_err(load_threads_failed)?;
        Ok(threads
            .threads
            .into_iter()
            .flat_map(|view| view.thread.proposals)
            .find(|proposal| {
                proposal.handled.as_ref().is_some_and(|it| it.accepted)
                    && proposal.drafts.iter().any(|draft| &draft.name == item)
            }))
    }

    /// The standing big-picture thread, for the design as a whole, started if it is not there.
    pub async fn open_big_picture(&self, by: &PlumeName) -> Result<Thread, StartThreadError> {
        self.api
            .open_big_picture(by)
            .await
            .map_err(start_thread_failed)
    }

    pub async fn start(&self, new: &NewThread) -> Result<Thread, StartThreadError> {
        self.api
            .start_thread(new)
            .await
            .map_err(start_thread_failed)
    }

    /// Names and files the thread: its title, tags, repo and the repos work drafted in it reads.
    /// Only what the filing sets changes.
    pub async fn file(
        &self,
        id: &ThreadId,
        filing: &ThreadFiling,
    ) -> Result<Thread, SayInThreadError> {
        self.api
            .file(id, filing)
            .await
            .map_err(say_in_thread_failed)
    }

    pub async fn say(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        text: &Prose,
    ) -> Result<Thread, SayInThreadError> {
        self.api
            .say(id, by, text)
            .await
            .map_err(say_in_thread_failed)
    }

    pub async fn close(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        reopen: bool,
    ) -> Result<Thread, CloseThreadError> {
        self.api
            .close(id, by, reopen)
            .await
            .map_err(close_thread_failed)
    }

    pub async fn decide(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, RecordDecisionError> {
        self.api
            .record_decision(id, by, ruling)
            .await
            .map_err(record_decision_failed)
    }

    pub async fn edit(
        &self,
        id: &DecisionId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> Result<Decision, EditDecisionError> {
        self.api
            .edit_decision(id, by, ruling)
            .await
            .map_err(edit_decision_failed)
    }

    pub async fn draft(&self, id: &ThreadId, draft: &DraftItem) -> Result<Thread, DraftWorkError> {
        self.api.draft(id, draft).await.map_err(draft_work_failed)
    }

    pub async fn discard(
        &self,
        id: &ThreadId,
        name: &ItemName,
    ) -> Result<Thread, DiscardDraftError> {
        self.api
            .discard(id, name)
            .await
            .map_err(discard_draft_failed)
    }

    pub async fn send(&self, id: &ThreadId, by: &PlumeName) -> Result<SentDrafts, SendDraftsError> {
        self.api.send(id, by).await.map_err(send_drafts_failed)
    }

    pub async fn decide_question(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
        ruling: &Ruling,
    ) -> Result<DecidedQuestion, DecideQuestionError> {
        self.api
            .decide_question(id, by, answer, ruling)
            .await
            .map_err(decide_question_failed)
    }

    /// Turns the thread's design agent on or off.
    pub async fn switch_design_agent(
        &self,
        id: &ThreadId,
        on: bool,
    ) -> Result<Thread, SwitchDesignAgentError> {
        self.api
            .switch_design_agent(id, on)
            .await
            .map_err(switch_failed)
    }

    /// Takes what a designer proposed, in one step: its decision is recorded under the person's
    /// name, as they worded it if they edited it, and its drafts go on the board as they filed
    /// them, all or none. If it would replace drafts of other decisions it is refused as
    /// `Replaces`, naming them, unless the person agreed to replace them.
    pub async fn accept_proposal(
        &self,
        id: &ProposalId,
        acceptance: &ProposalAcceptance,
    ) -> Result<AcceptedProposal, ProposalActionError> {
        self.api
            .accept_proposal(id, acceptance)
            .await
            .map_err(proposal_failed)
    }

    pub async fn discard_proposal(
        &self,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<Thread, ProposalActionError> {
        self.api
            .discard_proposal(id, by)
            .await
            .map_err(proposal_failed)
    }
}

/// A repo an accepted proposal named was not added to this machine's roost.
#[derive(Debug, thiserror::Error)]
pub enum AddProposedReposError {
    /// The repos before it in the proposal were added.
    #[error("{repo} was not added to the roost")]
    NotAdded {
        repo: RepoName,
        #[source]
        source: RoostControlError,
    },
}

/// Adds to the roost on this machine the repos a designer proposed adding, once a person accepted
/// the proposal: the roost never clones one on its own. A repo the roost holds at that address
/// stays as it is. Returns those it asked the roost to hold; none for a proposal nobody accepted.
pub async fn add_proposed_repos(
    roost: &impl RoostControl,
    proposal: &Proposal,
) -> Result<Vec<RepoName>, AddProposedReposError> {
    if !proposal.handled.as_ref().is_some_and(|it| it.accepted) {
        return Ok(Vec::new());
    }
    let mut added = Vec::new();
    for proposed in &proposal.repos {
        let repo = RepoSource {
            name: proposed.name.clone(),
            remote: RemoteAddress::new(proposed.remote.as_str()),
            checks: Vec::new(),
        };
        roost
            .add_repo(&repo)
            .await
            .map_err(|source| AddProposedReposError::NotAdded {
                repo: repo.name.clone(),
                source,
            })?;
        added.push(repo.name);
    }
    Ok(added)
}
