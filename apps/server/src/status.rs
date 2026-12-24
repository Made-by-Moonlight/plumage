use plumage_backend_app::{
    AcceptChatProposalError, AnswerInChatError, ArchiveWorkError, DiscardChatProposalError,
    KeepChatReplyError, ListProjectsError, ReadProjectError, ReadWorkBriefError,
    RemoveProjectError, RestoreWorkError, SayInProjectError, StartProjectError, TakeWorkError,
};
use plumage_backend_app::{
    AcceptProposalError, BrainStoreError, BriefBrainError, CloseThreadError, DecideQuestionError,
    DesignerBrainError, DiscardDraftError, DiscardProposalError, DraftWorkError, EditDecisionError,
    FileThreadError, KeepReplyError, ListThreadsError, OpenBigPictureError, RecordDecisionError,
    ReplyInThreadError, SayInThreadError, SearchBrainError, SendDraftsError, StartThreadError,
    SwitchDesignAgentError, TakeReplyError, WriteBrainError,
};
use plumage_backend_app::{
    ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
    AssignItemError, ClaimItemError, DeleteItemsError, EditItemError, GetItemError, ListBoardError,
    ListPlumeCostsError, ListPlumesError, ListPricesError, ListQuestionsError, OfferAgainError,
    OpenReworkError, ReadLinkedIssuesError, ReportChecksError, ReportDesignUsageError,
    ReportStatusError, ReportUsageError, RequestContextError, SaveProgressError, SetPriceError,
    SplitItemError, SubmitItemError, VerifyAgainError, WithdrawItemError, WithdrawQuestionError,
};
use plumage_backend_domain::ProposeError;
use plumage_kernel::{Fault, ItemName, PlumeName, QuestionId};
use plumage_protocol::errors::v1::ErrorReason;
use tonic::{Code, Status};
use tonic_types::{ErrorDetails, StatusExt};

use crate::wire::FieldViolation;

const DOMAIN: &str = "plumage";

fn status(code: Code, reason: ErrorReason, message: String) -> Status {
    status_with(code, reason, message, Vec::new())
}

fn status_with(
    code: Code,
    reason: ErrorReason,
    message: String,
    metadata: Vec<(String, String)>,
) -> Status {
    let details = ErrorDetails::with_error_info(
        reason.as_str_name(),
        DOMAIN,
        metadata
            .into_iter()
            .collect::<std::collections::HashMap<_, _>>(),
    );
    Status::with_error_details(code, message, details)
}

fn unavailable(fault: &Fault) -> Status {
    eprintln!("plumage-server: board unavailable: {fault:?}");
    status(
        Code::Unavailable,
        ErrorReason::BoardUnavailable,
        "the board is unavailable".to_owned(),
    )
}

fn claimed_by(by: &plumage_kernel::PlumeName) -> Status {
    status_with(
        Code::FailedPrecondition,
        ErrorReason::ClaimedByOther,
        format!("{by} holds this item"),
        vec![("plume".to_owned(), by.to_string())],
    )
}

fn settled_by(reason: ErrorReason, by: &PlumeName, message: String) -> Status {
    status_with(
        Code::FailedPrecondition,
        reason,
        message,
        vec![("by".to_owned(), by.to_string())],
    )
}

fn awaits_answer(question: &QuestionId, message: String) -> Status {
    status_with(
        Code::FailedPrecondition,
        ErrorReason::NeedsPerson,
        message,
        vec![("question".to_owned(), question.to_string())],
    )
}

pub fn invalid(violations: &[FieldViolation]) -> Status {
    let mut details = ErrorDetails::with_error_info(
        ErrorReason::InvalidField.as_str_name(),
        DOMAIN,
        std::collections::HashMap::new(),
    );
    for violation in violations {
        details.add_bad_request_violation(violation.field, &violation.problem);
    }
    let fields: Vec<&str> = violations.iter().map(|v| v.field).collect();
    Status::with_error_details(
        Code::InvalidArgument,
        format!("invalid {}", fields.join(", ")),
        details,
    )
}

fn brain_unavailable(fault: &Fault) -> Status {
    eprintln!("plumage-server: brain unavailable: {fault:?}");
    status(
        Code::Unavailable,
        ErrorReason::BrainUnavailable,
        "the brain is unavailable".to_owned(),
    )
}

pub fn list_brain(error: &BrainStoreError) -> Status {
    match error {
        BrainStoreError::Unreachable(fault) | BrainStoreError::Unavailable(fault) => {
            brain_unavailable(fault)
        }
    }
}

pub fn search_brain(error: &SearchBrainError) -> Status {
    match error {
        SearchBrainError::Unavailable(fault) => brain_unavailable(fault),
    }
}

pub fn brief_brain(error: &BriefBrainError) -> Status {
    match error {
        BriefBrainError::Unavailable(fault) => brain_unavailable(fault),
    }
}

pub fn designer_brain(error: &DesignerBrainError) -> Status {
    match error {
        DesignerBrainError::BrainUnavailable(fault) => brain_unavailable(fault),
        DesignerBrainError::BoardUnavailable(fault) => unavailable(fault),
    }
}

pub fn write_brain(error: &WriteBrainError) -> Status {
    let message = error.to_string();
    match error {
        WriteBrainError::TooLong { length, max } => status_with(
            Code::InvalidArgument,
            ErrorReason::BrainEntryTooLong,
            message,
            vec![
                ("length".to_owned(), length.to_string()),
                ("max".to_owned(), max.to_string()),
            ],
        ),
        WriteBrainError::NoRepo => status(Code::InvalidArgument, ErrorReason::BrainNoRepo, message),
        WriteBrainError::NotFound(entry) => naming(
            Code::NotFound,
            ErrorReason::BrainEntryNotFound,
            "entry",
            entry.to_string(),
            message,
        ),
        WriteBrainError::BrokenPage(entry) => naming(
            Code::FailedPrecondition,
            ErrorReason::BrainBrokenPage,
            "entry",
            entry.to_string(),
            message,
        ),
        WriteBrainError::Unreachable(fault) => {
            eprintln!("plumage-server: brain remote unreachable: {fault:?}");
            status(Code::Unavailable, ErrorReason::BrainUnreachable, message)
        }
        WriteBrainError::Unavailable(fault) => brain_unavailable(fault),
    }
}

pub fn list(error: &ListBoardError) -> Status {
    match error {
        ListBoardError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn offer_again(error: &OfferAgainError) -> Status {
    match error {
        OfferAgainError::Contended => {
            status(Code::Aborted, ErrorReason::Contended, error.to_string())
        }
        OfferAgainError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn verify_again(error: &VerifyAgainError) -> Status {
    let message = error.to_string();
    match error {
        VerifyAgainError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        VerifyAgainError::NotVerified => {
            status(Code::FailedPrecondition, ErrorReason::NotVerified, message)
        }
        VerifyAgainError::TooOften => status(
            Code::FailedPrecondition,
            ErrorReason::VerifiedTooOften,
            message,
        ),
        VerifyAgainError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        VerifyAgainError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn open_rework(error: &OpenReworkError) -> Status {
    let message = error.to_string();
    match error {
        OpenReworkError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        OpenReworkError::NotVerified => {
            status(Code::FailedPrecondition, ErrorReason::NotVerified, message)
        }
        OpenReworkError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        OpenReworkError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn report_usage(error: &ReportUsageError) -> Status {
    match error {
        ReportUsageError::NotFound => {
            status(Code::NotFound, ErrorReason::ItemNotFound, error.to_string())
        }
        ReportUsageError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn report_design_usage(error: &ReportDesignUsageError) -> Status {
    match error {
        ReportDesignUsageError::NotFound => no_thread(error.to_string()),
        ReportDesignUsageError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn list_plume_costs(error: &ListPlumeCostsError) -> Status {
    match error {
        ListPlumeCostsError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn list_prices(error: &ListPricesError) -> Status {
    match error {
        ListPricesError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn set_price(error: &SetPriceError) -> Status {
    match error {
        SetPriceError::Unnamed => invalid(&[FieldViolation {
            field: "model",
            problem: error.to_string(),
        }]),
        SetPriceError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn list_plumes(error: &ListPlumesError) -> Status {
    match error {
        ListPlumesError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn get(error: &GetItemError) -> Status {
    match error {
        GetItemError::NotFound => {
            status(Code::NotFound, ErrorReason::ItemNotFound, error.to_string())
        }
        GetItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn add(error: &AddItemError) -> Status {
    let message = error.to_string();
    match error {
        AddItemError::MissingOutcome => {
            status(Code::InvalidArgument, ErrorReason::MissingOutcome, message)
        }
        AddItemError::UnknownLinkedItem(item) => status_with(
            Code::FailedPrecondition,
            ErrorReason::UnknownLinkedItem,
            message,
            vec![("item".to_owned(), item.to_string())],
        ),
        AddItemError::AlreadyExists => {
            status(Code::AlreadyExists, ErrorReason::ItemAlreadyExists, message)
        }
        AddItemError::UnknownVerifiedItem(_) => status(
            Code::FailedPrecondition,
            ErrorReason::UnknownVerifiedItem,
            message,
        ),
        AddItemError::VerifiesAVerification => status(
            Code::InvalidArgument,
            ErrorReason::VerifiesAVerification,
            message,
        ),
        AddItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn read_linked_issues(error: &ReadLinkedIssuesError) -> Status {
    match error {
        ReadLinkedIssuesError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn claim(error: &ClaimItemError) -> Status {
    let message = error.to_string();
    match error {
        ClaimItemError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        ClaimItemError::ClaimedByOther { by } => claimed_by(by),
        ClaimItemError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        ClaimItemError::NeedsPerson => {
            status(Code::FailedPrecondition, ErrorReason::NeedsPerson, message)
        }
        ClaimItemError::AwaitsAnswer { question } => awaits_answer(question, message),
        ClaimItemError::Withdrawn { by } => withdrawn_by(by, message),
        ClaimItemError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        ClaimItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn assign_item(error: &AssignItemError) -> Status {
    match error {
        AssignItemError::Contended => {
            status(Code::Aborted, ErrorReason::Contended, error.to_string())
        }
        AssignItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn act(error: &ActOnClaimError) -> Status {
    let message = error.to_string();
    match error {
        ActOnClaimError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        ActOnClaimError::NotClaimed => {
            status(Code::FailedPrecondition, ErrorReason::NotClaimed, message)
        }
        ActOnClaimError::ClaimedByOther { by } => claimed_by(by),
        ActOnClaimError::LeaseExpired => {
            status(Code::FailedPrecondition, ErrorReason::LeaseExpired, message)
        }
        ActOnClaimError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        ActOnClaimError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        ActOnClaimError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn save_progress(error: &SaveProgressError) -> Status {
    let message = error.to_string();
    match error {
        SaveProgressError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        SaveProgressError::NotClaimed => {
            status(Code::FailedPrecondition, ErrorReason::NotClaimed, message)
        }
        SaveProgressError::ClaimedByOther { by } => claimed_by(by),
        SaveProgressError::LeaseExpired => {
            status(Code::FailedPrecondition, ErrorReason::LeaseExpired, message)
        }
        SaveProgressError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        SaveProgressError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        SaveProgressError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn report_status(error: &ReportStatusError) -> Status {
    let message = error.to_string();
    match error {
        ReportStatusError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        ReportStatusError::NotClaimed => {
            status(Code::FailedPrecondition, ErrorReason::NotClaimed, message)
        }
        ReportStatusError::ClaimedByOther { by } => claimed_by(by),
        ReportStatusError::LeaseExpired => {
            status(Code::FailedPrecondition, ErrorReason::LeaseExpired, message)
        }
        ReportStatusError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        ReportStatusError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        ReportStatusError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn split(error: &SplitItemError) -> Status {
    let message = error.to_string();
    match error {
        SplitItemError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        SplitItemError::NotClaimed => {
            status(Code::FailedPrecondition, ErrorReason::NotClaimed, message)
        }
        SplitItemError::ClaimedByOther { by } => claimed_by(by),
        SplitItemError::LeaseExpired => {
            status(Code::FailedPrecondition, ErrorReason::LeaseExpired, message)
        }
        SplitItemError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        SplitItemError::NothingToSplitInto
        | SplitItemError::DuplicateName(_)
        | SplitItemError::NotWork(_)
        | SplitItemError::MissingOutcome(_)
        | SplitItemError::MissingChecks(_)
        | SplitItemError::Links(_) => {
            status(Code::InvalidArgument, ErrorReason::SplitRefused, message)
        }
        SplitItemError::NameTaken(_) => {
            status(Code::AlreadyExists, ErrorReason::ItemAlreadyExists, message)
        }
        SplitItemError::UnknownLinkedItem(item) => status_with(
            Code::FailedPrecondition,
            ErrorReason::UnknownLinkedItem,
            message,
            vec![("item".to_owned(), item.to_string())],
        ),
        SplitItemError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        SplitItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn submit_item(error: &SubmitItemError) -> Status {
    let message = error.to_string();
    match error {
        SubmitItemError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        SubmitItemError::NotClaimed => {
            status(Code::FailedPrecondition, ErrorReason::NotClaimed, message)
        }
        SubmitItemError::ClaimedByOther { by } => claimed_by(by),
        SubmitItemError::LeaseExpired => {
            status(Code::FailedPrecondition, ErrorReason::LeaseExpired, message)
        }
        SubmitItemError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        SubmitItemError::MissingVerdict => {
            status(Code::InvalidArgument, ErrorReason::MissingVerdict, message)
        }
        SubmitItemError::VerdictOnWork => {
            status(Code::InvalidArgument, ErrorReason::VerdictOnWork, message)
        }
        SubmitItemError::MissingCommit => {
            status(Code::InvalidArgument, ErrorReason::MissingCommit, message)
        }
        SubmitItemError::WorkNotBuilt => {
            status(Code::FailedPrecondition, ErrorReason::WorkNotBuilt, message)
        }
        SubmitItemError::OtherCommit => {
            status(Code::FailedPrecondition, ErrorReason::OtherCommit, message)
        }
        SubmitItemError::QuestionOpen { question } => status_with(
            Code::FailedPrecondition,
            ErrorReason::QuestionOpen,
            message,
            vec![("question".to_owned(), question.to_string())],
        ),
        SubmitItemError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        SubmitItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn report_checks(error: &ReportChecksError) -> Status {
    let message = error.to_string();
    match error {
        ReportChecksError::ClaimedByOther { by } => claimed_by(by),
        ReportChecksError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        ReportChecksError::NotClaimed => {
            status(Code::FailedPrecondition, ErrorReason::NotClaimed, message)
        }
        ReportChecksError::LeaseExpired => {
            status(Code::FailedPrecondition, ErrorReason::LeaseExpired, message)
        }
        ReportChecksError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        ReportChecksError::ChecksOnVerification => status(
            Code::InvalidArgument,
            ErrorReason::ChecksOnVerification,
            message,
        ),
        ReportChecksError::NotSubmitted => {
            status(Code::FailedPrecondition, ErrorReason::NotSubmitted, message)
        }
        ReportChecksError::OtherCommit => {
            status(Code::FailedPrecondition, ErrorReason::OtherCommit, message)
        }
        ReportChecksError::ChecksDiffer => {
            status(Code::InvalidArgument, ErrorReason::ChecksDiffer, message)
        }
        ReportChecksError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        ReportChecksError::Unavailable(fault) => unavailable(fault),
    }
}

fn withdrawn_by(by: &PlumeName, message: String) -> Status {
    status_with(
        Code::FailedPrecondition,
        ErrorReason::ItemWithdrawn,
        message,
        vec![("by".to_owned(), by.to_string())],
    )
}

pub fn withdraw_item(error: &WithdrawItemError) -> Status {
    let message = error.to_string();
    match error {
        WithdrawItemError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        WithdrawItemError::HeldBy { by } => claimed_by(by),
        WithdrawItemError::AwaitsAnswer { question } => awaits_answer(question, message),
        WithdrawItemError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        WithdrawItemError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        WithdrawItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn edit_item(error: &EditItemError) -> Status {
    let message = error.to_string();
    match error {
        EditItemError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        EditItemError::HeldBy { by } => claimed_by(by),
        EditItemError::AwaitsAnswer { question } => awaits_answer(question, message),
        EditItemError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        EditItemError::Withdrawn { by } => withdrawn_by(by, message),
        EditItemError::NeedsItself => {
            status(Code::InvalidArgument, ErrorReason::NeedsItself, message)
        }
        EditItemError::UnknownLinkedItem(item) => status_with(
            Code::FailedPrecondition,
            ErrorReason::UnknownLinkedItem,
            message,
            vec![("item".to_owned(), item.to_string())],
        ),
        EditItemError::ChecksOnVerification => status(
            Code::InvalidArgument,
            ErrorReason::ChecksOnVerification,
            message,
        ),
        EditItemError::OutcomeOnVerification => status(
            Code::InvalidArgument,
            ErrorReason::OutcomeOnVerification,
            message,
        ),
        EditItemError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        EditItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn delete_items(error: &DeleteItemsError) -> Status {
    let message = error.to_string();
    match error {
        DeleteItemsError::NotFound(item) => status_with(
            Code::NotFound,
            ErrorReason::ItemNotFound,
            message,
            vec![("item".to_owned(), item.to_string())],
        ),
        DeleteItemsError::HasHistory { item } => status_with(
            Code::FailedPrecondition,
            ErrorReason::ItemHasHistory,
            message,
            vec![("item".to_owned(), item.to_string())],
        ),
        DeleteItemsError::NeededBy { item, by } => status_with(
            Code::FailedPrecondition,
            ErrorReason::ItemNeeded,
            message,
            vec![
                ("item".to_owned(), item.to_string()),
                (
                    "by".to_owned(),
                    by.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
            ],
        ),
        DeleteItemsError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        DeleteItemsError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn allow(error: &AllowItemError) -> Status {
    let message = error.to_string();
    match error {
        AllowItemError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        AllowItemError::AwaitsAnswer { question } | AllowItemError::NothingNew { question } => {
            awaits_answer(question, message)
        }
        AllowItemError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        AllowItemError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn ask(error: &AskQuestionError) -> Status {
    let message = error.to_string();
    match error {
        AskQuestionError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        AskQuestionError::UnknownQuestion => {
            status(Code::NotFound, ErrorReason::QuestionNotFound, message)
        }
        AskQuestionError::AlreadyAnswered { by } => {
            settled_by(ErrorReason::AlreadyAnswered, by, message)
        }
        AskQuestionError::Withdrawn { by } => {
            settled_by(ErrorReason::QuestionWithdrawn, by, message)
        }
        AskQuestionError::NotClaimed => {
            status(Code::FailedPrecondition, ErrorReason::NotClaimed, message)
        }
        AskQuestionError::ClaimedByOther { by } => claimed_by(by),
        AskQuestionError::LeaseExpired => {
            status(Code::FailedPrecondition, ErrorReason::LeaseExpired, message)
        }
        AskQuestionError::AlreadyDone => {
            status(Code::FailedPrecondition, ErrorReason::ItemDone, message)
        }
        AskQuestionError::TooLong { max } => too_long(*max, message),
        AskQuestionError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        AskQuestionError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn answer(error: &AnswerQuestionError) -> Status {
    let message = error.to_string();
    match error {
        AnswerQuestionError::NotFound => {
            status(Code::NotFound, ErrorReason::QuestionNotFound, message)
        }
        AnswerQuestionError::AlreadyAnswered { by } => {
            settled_by(ErrorReason::AlreadyAnswered, by, message)
        }
        AnswerQuestionError::Withdrawn { by } => {
            settled_by(ErrorReason::QuestionWithdrawn, by, message)
        }
        AnswerQuestionError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        AnswerQuestionError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn request_context(error: &RequestContextError) -> Status {
    let message = error.to_string();
    match error {
        RequestContextError::NotFound => {
            status(Code::NotFound, ErrorReason::QuestionNotFound, message)
        }
        RequestContextError::AlreadyAnswered { by } => {
            settled_by(ErrorReason::AlreadyAnswered, by, message)
        }
        RequestContextError::Withdrawn { by } => {
            settled_by(ErrorReason::QuestionWithdrawn, by, message)
        }
        RequestContextError::AlreadyWanted { by } => {
            settled_by(ErrorReason::ContextAlreadyWanted, by, message)
        }
        RequestContextError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        RequestContextError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn withdraw(error: &WithdrawQuestionError) -> Status {
    let message = error.to_string();
    match error {
        WithdrawQuestionError::NotFound => {
            status(Code::NotFound, ErrorReason::QuestionNotFound, message)
        }
        WithdrawQuestionError::AlreadyAnswered { by } => {
            settled_by(ErrorReason::AlreadyAnswered, by, message)
        }
        WithdrawQuestionError::Withdrawn { by } => {
            settled_by(ErrorReason::QuestionWithdrawn, by, message)
        }
        WithdrawQuestionError::NotClaimed => {
            status(Code::FailedPrecondition, ErrorReason::NotClaimed, message)
        }
        WithdrawQuestionError::ClaimedByOther { by } => claimed_by(by),
        WithdrawQuestionError::LeaseExpired => {
            status(Code::FailedPrecondition, ErrorReason::LeaseExpired, message)
        }
        WithdrawQuestionError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        WithdrawQuestionError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn questions(error: &ListQuestionsError) -> Status {
    match error {
        ListQuestionsError::Unavailable(fault) => unavailable(fault),
    }
}

fn naming(code: Code, reason: ErrorReason, key: &str, value: String, message: String) -> Status {
    status_with(code, reason, message, vec![(key.to_owned(), value)])
}

fn too_long(max: usize, message: String) -> Status {
    naming(
        Code::InvalidArgument,
        ErrorReason::TooLong,
        "max",
        max.to_string(),
        message,
    )
}

fn contended(message: String) -> Status {
    status(Code::Aborted, ErrorReason::Contended, message)
}

fn no_thread(message: String) -> Status {
    status(Code::NotFound, ErrorReason::ThreadNotFound, message)
}

fn closed(by: &PlumeName, message: String) -> Status {
    settled_by(ErrorReason::ThreadClosed, by, message)
}

fn draft_sent(item: &ItemName, message: String) -> Status {
    naming(
        Code::FailedPrecondition,
        ErrorReason::DraftSent,
        "item",
        item.to_string(),
        message,
    )
}

fn name_taken(item: &ItemName, message: String) -> Status {
    naming(
        Code::AlreadyExists,
        ErrorReason::ItemAlreadyExists,
        "item",
        item.to_string(),
        message,
    )
}

fn unknown_need(item: &ItemName, message: String) -> Status {
    naming(
        Code::FailedPrecondition,
        ErrorReason::UnknownLinkedItem,
        "item",
        item.to_string(),
        message,
    )
}

fn no_project(message: String) -> Status {
    status(Code::NotFound, ErrorReason::ProjectNotFound, message)
}

fn no_work(message: String) -> Status {
    status(Code::NotFound, ErrorReason::WorkNotFound, message)
}

pub fn read_project(error: &ReadProjectError) -> Status {
    let message = error.to_string();
    match error {
        ReadProjectError::UnknownProject => no_project(message),
        ReadProjectError::UnknownWork => no_work(message),
        ReadProjectError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn list_projects(error: &ListProjectsError) -> Status {
    match error {
        ListProjectsError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn start_project(error: &StartProjectError) -> Status {
    match error {
        StartProjectError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn say_in_project(error: &SayInProjectError) -> Status {
    let message = error.to_string();
    match error {
        SayInProjectError::UnknownProject => no_project(message),
        SayInProjectError::UnknownWork | SayInProjectError::Archived => no_work(message),
        SayInProjectError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn take_chat_reply(error: &TakeWorkError) -> Status {
    match error {
        TakeWorkError::Contended => contended(error.to_string()),
        TakeWorkError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn keep_chat_reply(error: &KeepChatReplyError) -> Status {
    let message = error.to_string();
    match error {
        KeepChatReplyError::UnknownProject => no_project(message),
        KeepChatReplyError::UnknownWork => no_work(message),
        KeepChatReplyError::NotAwaited | KeepChatReplyError::NotHeld => not_awaited(None, message),
        KeepChatReplyError::HeldByOther { by } => not_awaited(Some(by), message),
        KeepChatReplyError::Contended => contended(message),
        KeepChatReplyError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn answer_chat_reply(error: &AnswerInChatError) -> Status {
    let message = error.to_string();
    match error {
        AnswerInChatError::UnknownProject => no_project(message),
        AnswerInChatError::UnknownWork | AnswerInChatError::NotOpen { .. } => no_work(message),
        AnswerInChatError::AlreadyFiled => invalid(&[FieldViolation {
            field: "file_under",
            problem: message,
        }]),
        AnswerInChatError::NotAwaited | AnswerInChatError::NotHeld => not_awaited(None, message),
        AnswerInChatError::HeldByOther { by } => not_awaited(Some(by), message),
        AnswerInChatError::BadProposal(refused) => match refused {
            ProposeError::NameTaken(item) => name_taken(item, message),
            ProposeError::DraftedTwice(item) => naming(
                Code::InvalidArgument,
                ErrorReason::DraftedTwice,
                "name",
                item.to_string(),
                message,
            ),
            ProposeError::NoRepo(item) => no_repo(item, message),
            ProposeError::UnknownDecision(decision) => naming(
                Code::FailedPrecondition,
                ErrorReason::DecisionNotFound,
                "decision",
                decision.to_string(),
                message,
            ),
            ProposeError::UnknownNeed(item) => unknown_need(item, message),
        },
        AnswerInChatError::Contended => contended(message),
        AnswerInChatError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn accept_chat_proposal(error: &AcceptChatProposalError) -> Status {
    let message = error.to_string();
    match error {
        AcceptChatProposalError::UnknownProject => no_project(message),
        AcceptChatProposalError::UnknownWork => no_work(message),
        AcceptChatProposalError::NotFound => no_proposal(message),
        AcceptChatProposalError::AlreadyHandled { by, accepted } => handled(by, *accepted, message),
        AcceptChatProposalError::NameTaken(item) => name_taken(item, message),
        AcceptChatProposalError::UnknownNeed(item) => unknown_need(item, message),
        AcceptChatProposalError::NoRepo(item) => no_repo(item, message),
        AcceptChatProposalError::Contended => contended(message),
        AcceptChatProposalError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn discard_chat_proposal(error: &DiscardChatProposalError) -> Status {
    let message = error.to_string();
    match error {
        DiscardChatProposalError::UnknownProject => no_project(message),
        DiscardChatProposalError::UnknownWork => no_work(message),
        DiscardChatProposalError::NotFound => no_proposal(message),
        DiscardChatProposalError::AlreadyHandled { by, accepted } => {
            handled(by, *accepted, message)
        }
        DiscardChatProposalError::Contended => contended(message),
        DiscardChatProposalError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn read_work_brief(error: &ReadWorkBriefError) -> Status {
    let message = error.to_string();
    match error {
        ReadWorkBriefError::UnknownProject => no_project(message),
        ReadWorkBriefError::UnknownWork => no_work(message),
        ReadWorkBriefError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn archive_work(error: &ArchiveWorkError) -> Status {
    let message = error.to_string();
    match error {
        ArchiveWorkError::UnknownProject => no_project(message),
        ArchiveWorkError::UnknownWork => no_work(message),
        ArchiveWorkError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn restore_work(error: &RestoreWorkError) -> Status {
    let message = error.to_string();
    match error {
        RestoreWorkError::UnknownProject => no_project(message),
        RestoreWorkError::UnknownWork => no_work(message),
        RestoreWorkError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn remove_project(error: &RemoveProjectError) -> Status {
    let message = error.to_string();
    match error {
        RemoveProjectError::UnknownProject => no_project(message),
        RemoveProjectError::UnknownWork => no_work(message),
        RemoveProjectError::Unnameable(_) | RemoveProjectError::Unwordable(_) => {
            status(Code::FailedPrecondition, ErrorReason::InvalidField, message)
        }
        RemoveProjectError::NothingMerged => {
            status(Code::FailedPrecondition, ErrorReason::BrainNoRepo, message)
        }
        RemoveProjectError::Brain(error) => write_brain(error),
        RemoveProjectError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn list_threads(error: &ListThreadsError) -> Status {
    match error {
        ListThreadsError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn start_thread(error: &StartThreadError) -> Status {
    match error {
        StartThreadError::Contended => contended(error.to_string()),
        StartThreadError::UnknownDecision(decision) => naming(
            Code::FailedPrecondition,
            ErrorReason::DecisionNotFound,
            "decision",
            decision.to_string(),
            error.to_string(),
        ),
        StartThreadError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn open_big_picture(error: &OpenBigPictureError) -> Status {
    match error {
        OpenBigPictureError::Contended => contended(error.to_string()),
        OpenBigPictureError::Unavailable(fault) => unavailable(fault),
    }
}

fn big_picture(message: String) -> Status {
    status(Code::FailedPrecondition, ErrorReason::BigPicture, message)
}

pub fn say_in_thread(error: &SayInThreadError) -> Status {
    let message = error.to_string();
    match error {
        SayInThreadError::NotFound => no_thread(message),
        SayInThreadError::Closed { by } => closed(by, message),
        SayInThreadError::Contended => contended(message),
        SayInThreadError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn close_thread(error: &CloseThreadError) -> Status {
    let message = error.to_string();
    match error {
        CloseThreadError::NotFound => no_thread(message),
        CloseThreadError::Contended => contended(message),
        CloseThreadError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn file_thread(error: &FileThreadError) -> Status {
    let message = error.to_string();
    match error {
        FileThreadError::NotFound => no_thread(message),
        FileThreadError::Closed { by } => closed(by, message),
        FileThreadError::Contended => contended(message),
        FileThreadError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn record_decision(error: &RecordDecisionError) -> Status {
    let message = error.to_string();
    match error {
        RecordDecisionError::NotFound => no_thread(message),
        RecordDecisionError::Closed { by } => closed(by, message),
        RecordDecisionError::OnlyProposes { by } => only_proposes(by, message),
        RecordDecisionError::Contended => contended(message),
        RecordDecisionError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn edit_decision(error: &EditDecisionError) -> Status {
    let message = error.to_string();
    match error {
        EditDecisionError::NotFound => {
            status(Code::NotFound, ErrorReason::DecisionNotFound, message)
        }
        EditDecisionError::OnlyProposes { by } => only_proposes(by, message),
        EditDecisionError::Contended => contended(message),
        EditDecisionError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn draft_work(error: &DraftWorkError) -> Status {
    let message = error.to_string();
    match error {
        DraftWorkError::NotFound => no_thread(message),
        DraftWorkError::Closed { by } => closed(by, message),
        DraftWorkError::UnknownDecision(decision) => naming(
            Code::FailedPrecondition,
            ErrorReason::DecisionNotFound,
            "decision",
            decision.to_string(),
            message,
        ),
        DraftWorkError::AlreadySent(item) => draft_sent(item, message),
        DraftWorkError::NameTaken(item) => name_taken(item, message),
        DraftWorkError::UnknownNeed(item) => unknown_need(item, message),
        DraftWorkError::BigPicture => big_picture(message),
        DraftWorkError::Contended => contended(message),
        DraftWorkError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn discard_draft(error: &DiscardDraftError) -> Status {
    let message = error.to_string();
    match error {
        DiscardDraftError::NotFound => no_thread(message),
        DiscardDraftError::Closed { by } => closed(by, message),
        DiscardDraftError::AlreadySent(item) => draft_sent(item, message),
        DiscardDraftError::NoSuchDraft(item) => naming(
            Code::NotFound,
            ErrorReason::DraftNotFound,
            "item",
            item.to_string(),
            message,
        ),
        DiscardDraftError::Contended => contended(message),
        DiscardDraftError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn send_drafts(error: &SendDraftsError) -> Status {
    let message = error.to_string();
    match error {
        SendDraftsError::NotFound => no_thread(message),
        SendDraftsError::Closed { by } => closed(by, message),
        SendDraftsError::OnlyProposes { by } => only_proposes(by, message),
        SendDraftsError::NothingToSend => status(
            Code::FailedPrecondition,
            ErrorReason::NothingToSend,
            message,
        ),
        SendDraftsError::NameTaken(item) => name_taken(item, message),
        SendDraftsError::UnknownNeed(item) => unknown_need(item, message),
        SendDraftsError::NoRepo(item) => no_repo(item, message),
        SendDraftsError::Contended => contended(message),
        SendDraftsError::Unavailable(fault) => unavailable(fault),
    }
}

fn no_repo(item: &ItemName, message: String) -> Status {
    naming(
        Code::FailedPrecondition,
        ErrorReason::NoRepo,
        "item",
        item.to_string(),
        message,
    )
}

fn words(each: impl Iterator<Item = String>) -> String {
    each.collect::<Vec<_>>().join(" ")
}

pub fn decide_question(error: &DecideQuestionError) -> Status {
    let message = error.to_string();
    match error {
        DecideQuestionError::NotFound => {
            status(Code::NotFound, ErrorReason::QuestionNotFound, message)
        }
        DecideQuestionError::NotFromAThread => status(
            Code::FailedPrecondition,
            ErrorReason::NotFromAThread,
            message,
        ),
        DecideQuestionError::AlreadyAnswered { by } => {
            settled_by(ErrorReason::AlreadyAnswered, by, message)
        }
        DecideQuestionError::Withdrawn { by } => {
            settled_by(ErrorReason::QuestionWithdrawn, by, message)
        }
        DecideQuestionError::Closed { by } => closed(by, message),
        DecideQuestionError::OnlyProposes { by } => only_proposes(by, message),
        DecideQuestionError::Contended => contended(message),
        DecideQuestionError::Unavailable(fault) => unavailable(fault),
    }
}

fn only_proposes(by: &PlumeName, message: String) -> Status {
    settled_by(ErrorReason::OnlyProposes, by, message)
}

fn not_awaited(by: Option<&PlumeName>, message: String) -> Status {
    let metadata = by
        .map(|by| ("by".to_owned(), by.to_string()))
        .into_iter()
        .collect();
    status_with(
        Code::FailedPrecondition,
        ErrorReason::ReplyNotAwaited,
        message,
        metadata,
    )
}

fn handled(by: &PlumeName, accepted: bool, message: String) -> Status {
    status_with(
        Code::FailedPrecondition,
        ErrorReason::ProposalHandled,
        message,
        vec![
            ("by".to_owned(), by.to_string()),
            ("accepted".to_owned(), accepted.to_string()),
        ],
    )
}

fn no_proposal(message: String) -> Status {
    status(Code::NotFound, ErrorReason::ProposalNotFound, message)
}

pub fn switch_design_agent(error: &SwitchDesignAgentError) -> Status {
    let message = error.to_string();
    match error {
        SwitchDesignAgentError::NotFound => no_thread(message),
        SwitchDesignAgentError::Closed { by } => closed(by, message),
        SwitchDesignAgentError::Contended => contended(message),
        SwitchDesignAgentError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn take_reply(error: &TakeReplyError) -> Status {
    match error {
        TakeReplyError::Contended => contended(error.to_string()),
        TakeReplyError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn keep_reply(error: &KeepReplyError) -> Status {
    let message = error.to_string();
    match error {
        KeepReplyError::NotFound => no_thread(message),
        KeepReplyError::Closed { by } => closed(by, message),
        KeepReplyError::NotAwaited | KeepReplyError::NotHeld => not_awaited(None, message),
        KeepReplyError::HeldByOther { by } => not_awaited(Some(by), message),
        KeepReplyError::Contended => contended(message),
        KeepReplyError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn reply(error: &ReplyInThreadError) -> Status {
    let message = error.to_string();
    match error {
        ReplyInThreadError::NotFound => no_thread(message),
        ReplyInThreadError::Closed { by } => closed(by, message),
        ReplyInThreadError::NotAwaited | ReplyInThreadError::NotHeld => not_awaited(None, message),
        ReplyInThreadError::HeldByOther { by } => not_awaited(Some(by), message),
        ReplyInThreadError::UnknownDecision(decision) => naming(
            Code::FailedPrecondition,
            ErrorReason::DecisionNotFound,
            "decision",
            decision.to_string(),
            message,
        ),
        ReplyInThreadError::NameTaken(item) => name_taken(item, message),
        ReplyInThreadError::DraftedTwice(item) => naming(
            Code::InvalidArgument,
            ErrorReason::DraftedTwice,
            "name",
            item.to_string(),
            message,
        ),
        ReplyInThreadError::UnknownNeed(item) => unknown_need(item, message),
        ReplyInThreadError::NoRepo(item) => no_repo(item, message),
        ReplyInThreadError::BigPicture => big_picture(message),
        ReplyInThreadError::TooLong { max } => too_long(*max, message),
        ReplyInThreadError::Contended => contended(message),
        ReplyInThreadError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn accept_proposal(error: &AcceptProposalError) -> Status {
    let message = error.to_string();
    match error {
        AcceptProposalError::NotFound => no_proposal(message),
        AcceptProposalError::Closed { by } => closed(by, message),
        AcceptProposalError::OnlyProposes { by } => only_proposes(by, message),
        AcceptProposalError::AlreadyHandled { by, accepted } => handled(by, *accepted, message),
        AcceptProposalError::NameTaken(item) => name_taken(item, message),
        AcceptProposalError::UnknownNeed(item) => unknown_need(item, message),
        AcceptProposalError::NoRepo(item) => no_repo(item, message),
        AcceptProposalError::Replaces(replaced) => status_with(
            Code::FailedPrecondition,
            ErrorReason::ReplacesOtherDecision,
            message,
            vec![
                (
                    "items".to_owned(),
                    words(replaced.iter().map(|it| it.name.to_string())),
                ),
                (
                    "decisions".to_owned(),
                    words(replaced.iter().map(|it| it.decision.to_string())),
                ),
            ],
        ),
        AcceptProposalError::Contended => contended(message),
        AcceptProposalError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn discard_proposal(error: &DiscardProposalError) -> Status {
    let message = error.to_string();
    match error {
        DiscardProposalError::NotFound => no_proposal(message),
        DiscardProposalError::Closed { by } => closed(by, message),
        DiscardProposalError::OnlyProposes { by } => only_proposes(by, message),
        DiscardProposalError::AlreadyHandled { by, accepted } => handled(by, *accepted, message),
        DiscardProposalError::Contended => contended(message),
        DiscardProposalError::Unavailable(fault) => unavailable(fault),
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use plumage_backend_app::{
        AcceptProposalError, CloseThreadError, DecideQuestionError, DiscardDraftError,
        DiscardProposalError, DraftWorkError, EditDecisionError, FileThreadError, KeepReplyError,
        ListThreadsError, OpenBigPictureError, RecordDecisionError, ReplyInThreadError,
        SayInThreadError, SendDraftsError, StartThreadError, SwitchDesignAgentError,
        TakeReplyError,
    };
    use plumage_backend_app::{
        ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
        AssignItemError, ClaimItemError, DeleteItemsError, EditItemError, GetItemError,
        ListBoardError, ListPlumeCostsError, ListPlumesError, ListPricesError, ListQuestionsError,
        OfferAgainError, OpenReworkError, ReportChecksError, ReportDesignUsageError,
        ReportStatusError, ReportUsageError, RequestContextError, SaveProgressError, SetPriceError,
        SplitItemError, SubmitItemError, VerifyAgainError, WithdrawItemError,
        WithdrawQuestionError,
    };
    use plumage_backend_domain::{LinkError, Replaced};
    use plumage_kernel::{DecisionId, Fault, ItemName, PlumeName, QuestionId};
    use tonic::Status;
    use tonic_types::StatusExt;

    use crate::wire::FieldViolation;

    fn fault() -> Fault {
        Fault::new(std::io::Error::other("db down"))
    }

    fn table(cases: &[(&str, Status)]) -> String {
        let mut out = String::new();
        for (variant, status) in cases {
            let details = status.get_error_details();
            let info = details.error_info().unwrap();
            let mut metadata: Vec<_> = info.metadata.iter().collect();
            metadata.sort();
            writeln!(
                out,
                "{variant:<38} {:<20} {:<38} {metadata:?}",
                format!("{:?}", status.code()),
                info.reason
            )
            .unwrap();
        }
        out
    }

    fn tawny() -> PlumeName {
        PlumeName::parse("tawny").unwrap()
    }

    fn first_question() -> QuestionId {
        QuestionId::of(&ItemName::parse("x").unwrap(), 1)
    }

    #[test]
    fn maps_question_errors() {
        insta::assert_snapshot!(table(&[
            (
                "AskQuestionError::NotFound",
                super::ask(&AskQuestionError::NotFound)
            ),
            (
                "AskQuestionError::NotClaimed",
                super::ask(&AskQuestionError::NotClaimed)
            ),
            (
                "AskQuestionError::ClaimedByOther",
                super::ask(&AskQuestionError::ClaimedByOther { by: tawny() }),
            ),
            (
                "AskQuestionError::LeaseExpired",
                super::ask(&AskQuestionError::LeaseExpired)
            ),
            (
                "AskQuestionError::AlreadyDone",
                super::ask(&AskQuestionError::AlreadyDone)
            ),
            (
                "AskQuestionError::TooLong",
                super::ask(&AskQuestionError::TooLong { max: 400 })
            ),
            (
                "AskQuestionError::Contended",
                super::ask(&AskQuestionError::Contended)
            ),
            (
                "AskQuestionError::Unavailable",
                super::ask(&AskQuestionError::Unavailable(fault()))
            ),
            (
                "AnswerQuestionError::NotFound",
                super::answer(&AnswerQuestionError::NotFound)
            ),
            (
                "AnswerQuestionError::AlreadyAnswered",
                super::answer(&AnswerQuestionError::AlreadyAnswered { by: tawny() }),
            ),
            (
                "AnswerQuestionError::Contended",
                super::answer(&AnswerQuestionError::Contended)
            ),
            (
                "AnswerQuestionError::Unavailable",
                super::answer(&AnswerQuestionError::Unavailable(fault()))
            ),
            (
                "AskQuestionError::UnknownQuestion",
                super::ask(&AskQuestionError::UnknownQuestion)
            ),
            (
                "AskQuestionError::AlreadyAnswered",
                super::ask(&AskQuestionError::AlreadyAnswered { by: tawny() })
            ),
            (
                "AskQuestionError::Withdrawn",
                super::ask(&AskQuestionError::Withdrawn { by: tawny() })
            ),
            (
                "AnswerQuestionError::Withdrawn",
                super::answer(&AnswerQuestionError::Withdrawn { by: tawny() })
            ),
            (
                "ListQuestionsError::Unavailable",
                super::questions(&ListQuestionsError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_errors_of_unclear_questions() {
        insta::assert_snapshot!(table(&[
            (
                "RequestContextError::NotFound",
                super::request_context(&RequestContextError::NotFound)
            ),
            (
                "RequestContextError::AlreadyAnswered",
                super::request_context(&RequestContextError::AlreadyAnswered { by: tawny() })
            ),
            (
                "RequestContextError::Withdrawn",
                super::request_context(&RequestContextError::Withdrawn { by: tawny() })
            ),
            (
                "RequestContextError::AlreadyWanted",
                super::request_context(&RequestContextError::AlreadyWanted { by: tawny() })
            ),
            (
                "RequestContextError::Contended",
                super::request_context(&RequestContextError::Contended)
            ),
            (
                "RequestContextError::Unavailable",
                super::request_context(&RequestContextError::Unavailable(fault()))
            ),
            (
                "WithdrawQuestionError::NotFound",
                super::withdraw(&WithdrawQuestionError::NotFound)
            ),
            (
                "WithdrawQuestionError::AlreadyAnswered",
                super::withdraw(&WithdrawQuestionError::AlreadyAnswered { by: tawny() })
            ),
            (
                "WithdrawQuestionError::Withdrawn",
                super::withdraw(&WithdrawQuestionError::Withdrawn { by: tawny() })
            ),
            (
                "WithdrawQuestionError::NotClaimed",
                super::withdraw(&WithdrawQuestionError::NotClaimed)
            ),
            (
                "WithdrawQuestionError::ClaimedByOther",
                super::withdraw(&WithdrawQuestionError::ClaimedByOther { by: tawny() })
            ),
            (
                "WithdrawQuestionError::LeaseExpired",
                super::withdraw(&WithdrawQuestionError::LeaseExpired)
            ),
            (
                "WithdrawQuestionError::Contended",
                super::withdraw(&WithdrawQuestionError::Contended)
            ),
            (
                "WithdrawQuestionError::Unavailable",
                super::withdraw(&WithdrawQuestionError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_list_and_validation_errors() {
        insta::assert_snapshot!(table(&[
            (
                "ListBoardError::Unavailable",
                super::list(&ListBoardError::Unavailable(fault())),
            ),
            (
                "ListPlumesError::Unavailable",
                super::list_plumes(&ListPlumesError::Unavailable(fault())),
            ),
            (
                "ListPlumeCostsError::Unavailable",
                super::list_plume_costs(&ListPlumeCostsError::Unavailable(fault())),
            ),
            (
                "ReportUsageError::NotFound",
                super::report_usage(&ReportUsageError::NotFound),
            ),
            (
                "ReportUsageError::Unavailable",
                super::report_usage(&ReportUsageError::Unavailable(fault())),
            ),
            (
                "ReportDesignUsageError::NotFound",
                super::report_design_usage(&ReportDesignUsageError::NotFound),
            ),
            (
                "ReportDesignUsageError::Unavailable",
                super::report_design_usage(&ReportDesignUsageError::Unavailable(fault())),
            ),
            (
                "OfferAgainError::Contended",
                super::offer_again(&OfferAgainError::Contended),
            ),
            (
                "OfferAgainError::Unavailable",
                super::offer_again(&OfferAgainError::Unavailable(fault())),
            ),
            (
                "invalid fields",
                super::invalid(&[FieldViolation {
                    field: "name",
                    problem: "a name cannot be empty".to_owned(),
                }]),
            ),
        ]));
    }

    #[test]
    fn maps_price_errors() {
        insta::assert_snapshot!(table(&[
            (
                "ListPricesError::Unavailable",
                super::list_prices(&ListPricesError::Unavailable(fault())),
            ),
            (
                "SetPriceError::Unnamed",
                super::set_price(&SetPriceError::Unnamed)
            ),
            (
                "SetPriceError::Unavailable",
                super::set_price(&SetPriceError::Unavailable(fault())),
            ),
        ]));
    }

    #[test]
    fn maps_verify_again_errors() {
        insta::assert_snapshot!(table(&[
            (
                "VerifyAgainError::NotFound",
                super::verify_again(&VerifyAgainError::NotFound),
            ),
            (
                "VerifyAgainError::NotVerified",
                super::verify_again(&VerifyAgainError::NotVerified),
            ),
            (
                "VerifyAgainError::TooOften",
                super::verify_again(&VerifyAgainError::TooOften),
            ),
            (
                "VerifyAgainError::Contended",
                super::verify_again(&VerifyAgainError::Contended),
            ),
            (
                "VerifyAgainError::Unavailable",
                super::verify_again(&VerifyAgainError::Unavailable(fault())),
            ),
        ]));
    }

    #[test]
    fn maps_open_rework_errors() {
        insta::assert_snapshot!(table(&[
            (
                "OpenReworkError::NotFound",
                super::open_rework(&OpenReworkError::NotFound),
            ),
            (
                "OpenReworkError::NotVerified",
                super::open_rework(&OpenReworkError::NotVerified),
            ),
            (
                "OpenReworkError::Contended",
                super::open_rework(&OpenReworkError::Contended),
            ),
            (
                "OpenReworkError::Unavailable",
                super::open_rework(&OpenReworkError::Unavailable(fault())),
            ),
        ]));
    }

    #[test]
    fn maps_get_item_errors() {
        insta::assert_snapshot!(table(&[
            (
                "GetItemError::NotFound",
                super::get(&GetItemError::NotFound)
            ),
            (
                "GetItemError::Unavailable",
                super::get(&GetItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_add_item_errors() {
        insta::assert_snapshot!(table(&[
            (
                "AddItemError::MissingOutcome",
                super::add(&AddItemError::MissingOutcome)
            ),
            (
                "AddItemError::UnknownLinkedItem",
                super::add(&AddItemError::UnknownLinkedItem(
                    ItemName::parse("x").unwrap()
                )),
            ),
            (
                "AddItemError::AlreadyExists",
                super::add(&AddItemError::AlreadyExists)
            ),
            (
                "AddItemError::UnknownVerifiedItem",
                super::add(&AddItemError::UnknownVerifiedItem(
                    ItemName::parse("x").unwrap()
                )),
            ),
            (
                "AddItemError::VerifiesAVerification",
                super::add(&AddItemError::VerifiesAVerification),
            ),
            (
                "AddItemError::Unavailable",
                super::add(&AddItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_claim_item_errors() {
        insta::assert_snapshot!(table(&[
            (
                "ClaimItemError::NotFound",
                super::claim(&ClaimItemError::NotFound)
            ),
            (
                "ClaimItemError::ClaimedByOther",
                super::claim(&ClaimItemError::ClaimedByOther { by: tawny() }),
            ),
            (
                "ClaimItemError::AlreadyDone",
                super::claim(&ClaimItemError::AlreadyDone)
            ),
            (
                "ClaimItemError::NeedsPerson",
                super::claim(&ClaimItemError::NeedsPerson)
            ),
            (
                "ClaimItemError::AwaitsAnswer",
                super::claim(&ClaimItemError::AwaitsAnswer {
                    question: first_question()
                })
            ),
            (
                "ClaimItemError::Withdrawn",
                super::claim(&ClaimItemError::Withdrawn { by: tawny() })
            ),
            (
                "ClaimItemError::Contended",
                super::claim(&ClaimItemError::Contended)
            ),
            (
                "ClaimItemError::Unavailable",
                super::claim(&ClaimItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_assign_item_errors() {
        insta::assert_snapshot!(table(&[
            (
                "AssignItemError::Contended",
                super::assign_item(&AssignItemError::Contended)
            ),
            (
                "AssignItemError::Unavailable",
                super::assign_item(&AssignItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_act_on_claim_errors() {
        insta::assert_snapshot!(table(&[
            (
                "ActOnClaimError::NotFound",
                super::act(&ActOnClaimError::NotFound)
            ),
            (
                "ActOnClaimError::NotClaimed",
                super::act(&ActOnClaimError::NotClaimed)
            ),
            (
                "ActOnClaimError::ClaimedByOther",
                super::act(&ActOnClaimError::ClaimedByOther { by: tawny() }),
            ),
            (
                "ActOnClaimError::LeaseExpired",
                super::act(&ActOnClaimError::LeaseExpired)
            ),
            (
                "ActOnClaimError::AlreadyDone",
                super::act(&ActOnClaimError::AlreadyDone)
            ),
            (
                "ActOnClaimError::Contended",
                super::act(&ActOnClaimError::Contended)
            ),
            (
                "ActOnClaimError::Unavailable",
                super::act(&ActOnClaimError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_save_progress_errors() {
        insta::assert_snapshot!(table(&[
            (
                "SaveProgressError::NotFound",
                super::save_progress(&SaveProgressError::NotFound)
            ),
            (
                "SaveProgressError::NotClaimed",
                super::save_progress(&SaveProgressError::NotClaimed)
            ),
            (
                "SaveProgressError::ClaimedByOther",
                super::save_progress(&SaveProgressError::ClaimedByOther { by: tawny() }),
            ),
            (
                "SaveProgressError::LeaseExpired",
                super::save_progress(&SaveProgressError::LeaseExpired)
            ),
            (
                "SaveProgressError::AlreadyDone",
                super::save_progress(&SaveProgressError::AlreadyDone)
            ),
            (
                "SaveProgressError::Contended",
                super::save_progress(&SaveProgressError::Contended)
            ),
            (
                "SaveProgressError::Unavailable",
                super::save_progress(&SaveProgressError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_report_status_errors() {
        insta::assert_snapshot!(table(&[
            (
                "ReportStatusError::NotFound",
                super::report_status(&ReportStatusError::NotFound)
            ),
            (
                "ReportStatusError::NotClaimed",
                super::report_status(&ReportStatusError::NotClaimed)
            ),
            (
                "ReportStatusError::ClaimedByOther",
                super::report_status(&ReportStatusError::ClaimedByOther { by: tawny() }),
            ),
            (
                "ReportStatusError::LeaseExpired",
                super::report_status(&ReportStatusError::LeaseExpired)
            ),
            (
                "ReportStatusError::AlreadyDone",
                super::report_status(&ReportStatusError::AlreadyDone)
            ),
            (
                "ReportStatusError::Contended",
                super::report_status(&ReportStatusError::Contended)
            ),
            (
                "ReportStatusError::Unavailable",
                super::report_status(&ReportStatusError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_split_item_errors() {
        let part = || ItemName::parse("part").unwrap();
        insta::assert_snapshot!(table(&[
            (
                "SplitItemError::NotFound",
                super::split(&SplitItemError::NotFound)
            ),
            (
                "SplitItemError::NotClaimed",
                super::split(&SplitItemError::NotClaimed)
            ),
            (
                "SplitItemError::ClaimedByOther",
                super::split(&SplitItemError::ClaimedByOther { by: tawny() })
            ),
            (
                "SplitItemError::LeaseExpired",
                super::split(&SplitItemError::LeaseExpired)
            ),
            (
                "SplitItemError::AlreadyDone",
                super::split(&SplitItemError::AlreadyDone)
            ),
            (
                "SplitItemError::NothingToSplitInto",
                super::split(&SplitItemError::NothingToSplitInto)
            ),
            (
                "SplitItemError::DuplicateName",
                super::split(&SplitItemError::DuplicateName(part()))
            ),
            (
                "SplitItemError::NameTaken",
                super::split(&SplitItemError::NameTaken(part()))
            ),
            (
                "SplitItemError::NotWork",
                super::split(&SplitItemError::NotWork(part()))
            ),
            (
                "SplitItemError::MissingOutcome",
                super::split(&SplitItemError::MissingOutcome(part()))
            ),
            (
                "SplitItemError::MissingChecks",
                super::split(&SplitItemError::MissingChecks(part()))
            ),
            (
                "SplitItemError::UnknownLinkedItem",
                super::split(&SplitItemError::UnknownLinkedItem(part()))
            ),
            (
                "SplitItemError::Links",
                super::split(&SplitItemError::Links(LinkError::ParentCycle {
                    chain: vec![part()]
                }))
            ),
            (
                "SplitItemError::Contended",
                super::split(&SplitItemError::Contended)
            ),
            (
                "SplitItemError::Unavailable",
                super::split(&SplitItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_submit_item_errors() {
        insta::assert_snapshot!(table(&[
            (
                "SubmitItemError::NotFound",
                super::submit_item(&SubmitItemError::NotFound)
            ),
            (
                "SubmitItemError::NotClaimed",
                super::submit_item(&SubmitItemError::NotClaimed)
            ),
            (
                "SubmitItemError::ClaimedByOther",
                super::submit_item(&SubmitItemError::ClaimedByOther { by: tawny() }),
            ),
            (
                "SubmitItemError::LeaseExpired",
                super::submit_item(&SubmitItemError::LeaseExpired)
            ),
            (
                "SubmitItemError::AlreadyDone",
                super::submit_item(&SubmitItemError::AlreadyDone)
            ),
            (
                "SubmitItemError::MissingVerdict",
                super::submit_item(&SubmitItemError::MissingVerdict)
            ),
            (
                "SubmitItemError::VerdictOnWork",
                super::submit_item(&SubmitItemError::VerdictOnWork)
            ),
            (
                "SubmitItemError::MissingCommit",
                super::submit_item(&SubmitItemError::MissingCommit)
            ),
            (
                "SubmitItemError::WorkNotBuilt",
                super::submit_item(&SubmitItemError::WorkNotBuilt)
            ),
            (
                "SubmitItemError::OtherCommit",
                super::submit_item(&SubmitItemError::OtherCommit)
            ),
            (
                "SubmitItemError::QuestionOpen",
                super::submit_item(&SubmitItemError::QuestionOpen {
                    question: first_question()
                })
            ),
            (
                "SubmitItemError::Contended",
                super::submit_item(&SubmitItemError::Contended)
            ),
            (
                "SubmitItemError::Unavailable",
                super::submit_item(&SubmitItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_report_checks_errors() {
        insta::assert_snapshot!(table(&[
            (
                "ReportChecksError::ClaimedByOther",
                super::report_checks(&ReportChecksError::ClaimedByOther { by: tawny() })
            ),
            (
                "ReportChecksError::NotFound",
                super::report_checks(&ReportChecksError::NotFound)
            ),
            (
                "ReportChecksError::NotClaimed",
                super::report_checks(&ReportChecksError::NotClaimed)
            ),
            (
                "ReportChecksError::LeaseExpired",
                super::report_checks(&ReportChecksError::LeaseExpired)
            ),
            (
                "ReportChecksError::AlreadyDone",
                super::report_checks(&ReportChecksError::AlreadyDone)
            ),
            (
                "ReportChecksError::ChecksOnVerification",
                super::report_checks(&ReportChecksError::ChecksOnVerification)
            ),
            (
                "ReportChecksError::NotSubmitted",
                super::report_checks(&ReportChecksError::NotSubmitted)
            ),
            (
                "ReportChecksError::OtherCommit",
                super::report_checks(&ReportChecksError::OtherCommit)
            ),
            (
                "ReportChecksError::ChecksDiffer",
                super::report_checks(&ReportChecksError::ChecksDiffer)
            ),
            (
                "ReportChecksError::Contended",
                super::report_checks(&ReportChecksError::Contended)
            ),
            (
                "ReportChecksError::Unavailable",
                super::report_checks(&ReportChecksError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_allow_item_errors() {
        insta::assert_snapshot!(table(&[
            (
                "AllowItemError::NotFound",
                super::allow(&AllowItemError::NotFound)
            ),
            (
                "AllowItemError::AwaitsAnswer",
                super::allow(&AllowItemError::AwaitsAnswer {
                    question: first_question()
                })
            ),
            (
                "AllowItemError::NothingNew",
                super::allow(&AllowItemError::NothingNew {
                    question: first_question()
                })
            ),
            (
                "AllowItemError::Contended",
                super::allow(&AllowItemError::Contended)
            ),
            (
                "AllowItemError::Unavailable",
                super::allow(&AllowItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_withdraw_item_errors() {
        insta::assert_snapshot!(table(&[
            (
                "WithdrawItemError::NotFound",
                super::withdraw_item(&WithdrawItemError::NotFound)
            ),
            (
                "WithdrawItemError::HeldBy",
                super::withdraw_item(&WithdrawItemError::HeldBy { by: tawny() })
            ),
            (
                "WithdrawItemError::AwaitsAnswer",
                super::withdraw_item(&WithdrawItemError::AwaitsAnswer {
                    question: first_question()
                })
            ),
            (
                "WithdrawItemError::AlreadyDone",
                super::withdraw_item(&WithdrawItemError::AlreadyDone)
            ),
            (
                "WithdrawItemError::Contended",
                super::withdraw_item(&WithdrawItemError::Contended)
            ),
            (
                "WithdrawItemError::Unavailable",
                super::withdraw_item(&WithdrawItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_edit_item_errors() {
        insta::assert_snapshot!(table(&[
            (
                "EditItemError::NotFound",
                super::edit_item(&EditItemError::NotFound)
            ),
            (
                "EditItemError::HeldBy",
                super::edit_item(&EditItemError::HeldBy { by: tawny() })
            ),
            (
                "EditItemError::AwaitsAnswer",
                super::edit_item(&EditItemError::AwaitsAnswer {
                    question: first_question()
                })
            ),
            (
                "EditItemError::AlreadyDone",
                super::edit_item(&EditItemError::AlreadyDone)
            ),
            (
                "EditItemError::Withdrawn",
                super::edit_item(&EditItemError::Withdrawn { by: tawny() })
            ),
            (
                "EditItemError::NeedsItself",
                super::edit_item(&EditItemError::NeedsItself)
            ),
            (
                "EditItemError::UnknownLinkedItem",
                super::edit_item(&EditItemError::UnknownLinkedItem(
                    ItemName::parse("ghost").unwrap()
                ))
            ),
            (
                "EditItemError::ChecksOnVerification",
                super::edit_item(&EditItemError::ChecksOnVerification)
            ),
            (
                "EditItemError::OutcomeOnVerification",
                super::edit_item(&EditItemError::OutcomeOnVerification)
            ),
            (
                "EditItemError::Contended",
                super::edit_item(&EditItemError::Contended)
            ),
            (
                "EditItemError::Unavailable",
                super::edit_item(&EditItemError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_delete_items_errors() {
        let name = |raw| ItemName::parse(raw).unwrap();
        insta::assert_snapshot!(table(&[
            (
                "DeleteItemsError::NotFound",
                super::delete_items(&DeleteItemsError::NotFound(name("ghost")))
            ),
            (
                "DeleteItemsError::HasHistory",
                super::delete_items(&DeleteItemsError::HasHistory { item: name("x") })
            ),
            (
                "DeleteItemsError::NeededBy",
                super::delete_items(&DeleteItemsError::NeededBy {
                    item: name("x"),
                    by: vec![name("y"), name("z")]
                })
            ),
            (
                "DeleteItemsError::Contended",
                super::delete_items(&DeleteItemsError::Contended)
            ),
            (
                "DeleteItemsError::Unavailable",
                super::delete_items(&DeleteItemsError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn invalid_fields_carry_bad_request_violations() {
        let status = super::invalid(&[FieldViolation {
            field: "plume",
            problem: "a name cannot be empty".to_owned(),
        }]);
        let violations = status
            .get_error_details()
            .bad_request()
            .unwrap()
            .field_violations
            .clone();

        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].field, "plume");
        assert_eq!(violations[0].description, "a name cannot be empty");
    }

    fn rotate() -> ItemName {
        ItemName::parse("rotate").unwrap()
    }

    #[test]
    fn maps_thread_errors() {
        insta::assert_snapshot!(table(&[
            (
                "ListThreadsError::Unavailable",
                super::list_threads(&ListThreadsError::Unavailable(fault()))
            ),
            (
                "StartThreadError::Contended",
                super::start_thread(&StartThreadError::Contended)
            ),
            (
                "StartThreadError::UnknownDecision",
                super::start_thread(&StartThreadError::UnknownDecision(
                    DecisionId::parse("big-picture-d1").unwrap()
                ))
            ),
            (
                "StartThreadError::Unavailable",
                super::start_thread(&StartThreadError::Unavailable(fault()))
            ),
            (
                "OpenBigPictureError::Contended",
                super::open_big_picture(&OpenBigPictureError::Contended)
            ),
            (
                "OpenBigPictureError::Unavailable",
                super::open_big_picture(&OpenBigPictureError::Unavailable(fault()))
            ),
            (
                "SayInThreadError::NotFound",
                super::say_in_thread(&SayInThreadError::NotFound)
            ),
            (
                "SayInThreadError::Closed",
                super::say_in_thread(&SayInThreadError::Closed { by: tawny() })
            ),
            (
                "SayInThreadError::Contended",
                super::say_in_thread(&SayInThreadError::Contended)
            ),
            (
                "SayInThreadError::Unavailable",
                super::say_in_thread(&SayInThreadError::Unavailable(fault()))
            ),
            (
                "CloseThreadError::NotFound",
                super::close_thread(&CloseThreadError::NotFound)
            ),
            (
                "CloseThreadError::Contended",
                super::close_thread(&CloseThreadError::Contended)
            ),
            (
                "CloseThreadError::Unavailable",
                super::close_thread(&CloseThreadError::Unavailable(fault()))
            ),
            (
                "RecordDecisionError::NotFound",
                super::record_decision(&RecordDecisionError::NotFound)
            ),
            (
                "RecordDecisionError::Closed",
                super::record_decision(&RecordDecisionError::Closed { by: tawny() })
            ),
            (
                "RecordDecisionError::Contended",
                super::record_decision(&RecordDecisionError::Contended)
            ),
            (
                "RecordDecisionError::Unavailable",
                super::record_decision(&RecordDecisionError::Unavailable(fault()))
            ),
            (
                "EditDecisionError::NotFound",
                super::edit_decision(&EditDecisionError::NotFound)
            ),
            (
                "EditDecisionError::Contended",
                super::edit_decision(&EditDecisionError::Contended)
            ),
            (
                "EditDecisionError::Unavailable",
                super::edit_decision(&EditDecisionError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_draft_errors() {
        let item = rotate;
        insta::assert_snapshot!(table(&[
            (
                "DraftWorkError::NotFound",
                super::draft_work(&DraftWorkError::NotFound)
            ),
            (
                "DraftWorkError::Closed",
                super::draft_work(&DraftWorkError::Closed { by: tawny() })
            ),
            (
                "DraftWorkError::UnknownDecision",
                super::draft_work(&DraftWorkError::UnknownDecision(
                    DecisionId::parse("tokens-d2").unwrap()
                ))
            ),
            (
                "DraftWorkError::AlreadySent",
                super::draft_work(&DraftWorkError::AlreadySent(item()))
            ),
            (
                "DraftWorkError::NameTaken",
                super::draft_work(&DraftWorkError::NameTaken(item()))
            ),
            (
                "DraftWorkError::UnknownNeed",
                super::draft_work(&DraftWorkError::UnknownNeed(item()))
            ),
            (
                "DraftWorkError::BigPicture",
                super::draft_work(&DraftWorkError::BigPicture)
            ),
            (
                "DraftWorkError::Contended",
                super::draft_work(&DraftWorkError::Contended)
            ),
            (
                "DraftWorkError::Unavailable",
                super::draft_work(&DraftWorkError::Unavailable(fault()))
            ),
            (
                "DiscardDraftError::NotFound",
                super::discard_draft(&DiscardDraftError::NotFound)
            ),
            (
                "DiscardDraftError::Closed",
                super::discard_draft(&DiscardDraftError::Closed { by: tawny() })
            ),
            (
                "DiscardDraftError::AlreadySent",
                super::discard_draft(&DiscardDraftError::AlreadySent(item()))
            ),
            (
                "DiscardDraftError::NoSuchDraft",
                super::discard_draft(&DiscardDraftError::NoSuchDraft(item()))
            ),
            (
                "DiscardDraftError::Contended",
                super::discard_draft(&DiscardDraftError::Contended)
            ),
            (
                "DiscardDraftError::Unavailable",
                super::discard_draft(&DiscardDraftError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_send_and_decide_errors() {
        let item = rotate;
        insta::assert_snapshot!(table(&[
            (
                "SendDraftsError::NotFound",
                super::send_drafts(&SendDraftsError::NotFound)
            ),
            (
                "SendDraftsError::Closed",
                super::send_drafts(&SendDraftsError::Closed { by: tawny() })
            ),
            (
                "SendDraftsError::NothingToSend",
                super::send_drafts(&SendDraftsError::NothingToSend)
            ),
            (
                "SendDraftsError::NameTaken",
                super::send_drafts(&SendDraftsError::NameTaken(item()))
            ),
            (
                "SendDraftsError::UnknownNeed",
                super::send_drafts(&SendDraftsError::UnknownNeed(item()))
            ),
            (
                "SendDraftsError::NoRepo",
                super::send_drafts(&SendDraftsError::NoRepo(item()))
            ),
            (
                "SendDraftsError::Contended",
                super::send_drafts(&SendDraftsError::Contended)
            ),
            (
                "FileThreadError::NotFound",
                super::file_thread(&FileThreadError::NotFound)
            ),
            (
                "FileThreadError::Closed",
                super::file_thread(&FileThreadError::Closed { by: tawny() })
            ),
            (
                "FileThreadError::Contended",
                super::file_thread(&FileThreadError::Contended)
            ),
            (
                "FileThreadError::Unavailable",
                super::file_thread(&FileThreadError::Unavailable(fault()))
            ),
            (
                "SendDraftsError::Unavailable",
                super::send_drafts(&SendDraftsError::Unavailable(fault()))
            ),
            (
                "DecideQuestionError::NotFound",
                super::decide_question(&DecideQuestionError::NotFound)
            ),
            (
                "DecideQuestionError::NotFromAThread",
                super::decide_question(&DecideQuestionError::NotFromAThread)
            ),
            (
                "DecideQuestionError::AlreadyAnswered",
                super::decide_question(&DecideQuestionError::AlreadyAnswered { by: tawny() })
            ),
            (
                "DecideQuestionError::Withdrawn",
                super::decide_question(&DecideQuestionError::Withdrawn { by: tawny() })
            ),
            (
                "DecideQuestionError::Closed",
                super::decide_question(&DecideQuestionError::Closed { by: tawny() })
            ),
            (
                "DecideQuestionError::Contended",
                super::decide_question(&DecideQuestionError::Contended)
            ),
            (
                "DecideQuestionError::Unavailable",
                super::decide_question(&DecideQuestionError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_design_agent_errors() {
        insta::assert_snapshot!(table(&[
            (
                "RecordDecisionError::OnlyProposes",
                super::record_decision(&RecordDecisionError::OnlyProposes { by: tawny() })
            ),
            (
                "EditDecisionError::OnlyProposes",
                super::edit_decision(&EditDecisionError::OnlyProposes { by: tawny() })
            ),
            (
                "SendDraftsError::OnlyProposes",
                super::send_drafts(&SendDraftsError::OnlyProposes { by: tawny() })
            ),
            (
                "DecideQuestionError::OnlyProposes",
                super::decide_question(&DecideQuestionError::OnlyProposes { by: tawny() })
            ),
            (
                "SwitchDesignAgentError::NotFound",
                super::switch_design_agent(&SwitchDesignAgentError::NotFound)
            ),
            (
                "SwitchDesignAgentError::Closed",
                super::switch_design_agent(&SwitchDesignAgentError::Closed { by: tawny() })
            ),
            (
                "SwitchDesignAgentError::Contended",
                super::switch_design_agent(&SwitchDesignAgentError::Contended)
            ),
            (
                "SwitchDesignAgentError::Unavailable",
                super::switch_design_agent(&SwitchDesignAgentError::Unavailable(fault()))
            ),
            (
                "TakeReplyError::Contended",
                super::take_reply(&TakeReplyError::Contended)
            ),
            (
                "TakeReplyError::Unavailable",
                super::take_reply(&TakeReplyError::Unavailable(fault()))
            ),
            (
                "KeepReplyError::NotFound",
                super::keep_reply(&KeepReplyError::NotFound)
            ),
            (
                "KeepReplyError::Closed",
                super::keep_reply(&KeepReplyError::Closed { by: tawny() })
            ),
            (
                "KeepReplyError::NotAwaited",
                super::keep_reply(&KeepReplyError::NotAwaited)
            ),
            (
                "KeepReplyError::NotHeld",
                super::keep_reply(&KeepReplyError::NotHeld)
            ),
            (
                "KeepReplyError::HeldByOther",
                super::keep_reply(&KeepReplyError::HeldByOther { by: tawny() })
            ),
            (
                "KeepReplyError::Contended",
                super::keep_reply(&KeepReplyError::Contended)
            ),
            (
                "KeepReplyError::Unavailable",
                super::keep_reply(&KeepReplyError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_reply_errors() {
        let item = rotate;
        let decision = DecisionId::parse("tokens-d2").unwrap();
        insta::assert_snapshot!(table(&[
            (
                "ReplyInThreadError::NotFound",
                super::reply(&ReplyInThreadError::NotFound)
            ),
            (
                "ReplyInThreadError::Closed",
                super::reply(&ReplyInThreadError::Closed { by: tawny() })
            ),
            (
                "ReplyInThreadError::NotAwaited",
                super::reply(&ReplyInThreadError::NotAwaited)
            ),
            (
                "ReplyInThreadError::NotHeld",
                super::reply(&ReplyInThreadError::NotHeld)
            ),
            (
                "ReplyInThreadError::HeldByOther",
                super::reply(&ReplyInThreadError::HeldByOther { by: tawny() })
            ),
            (
                "ReplyInThreadError::UnknownDecision",
                super::reply(&ReplyInThreadError::UnknownDecision(decision))
            ),
            (
                "ReplyInThreadError::NameTaken",
                super::reply(&ReplyInThreadError::NameTaken(item()))
            ),
            (
                "ReplyInThreadError::DraftedTwice",
                super::reply(&ReplyInThreadError::DraftedTwice(item()))
            ),
            (
                "ReplyInThreadError::UnknownNeed",
                super::reply(&ReplyInThreadError::UnknownNeed(item()))
            ),
            (
                "ReplyInThreadError::NoRepo",
                super::reply(&ReplyInThreadError::NoRepo(item()))
            ),
            (
                "ReplyInThreadError::BigPicture",
                super::reply(&ReplyInThreadError::BigPicture)
            ),
            (
                "ReplyInThreadError::TooLong",
                super::reply(&ReplyInThreadError::TooLong { max: 1_200 })
            ),
            (
                "ReplyInThreadError::Contended",
                super::reply(&ReplyInThreadError::Contended)
            ),
            (
                "ReplyInThreadError::Unavailable",
                super::reply(&ReplyInThreadError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_proposal_errors() {
        let item = rotate;
        insta::assert_snapshot!(table(&[
            (
                "AcceptProposalError::NotFound",
                super::accept_proposal(&AcceptProposalError::NotFound)
            ),
            (
                "AcceptProposalError::Closed",
                super::accept_proposal(&AcceptProposalError::Closed { by: tawny() })
            ),
            (
                "AcceptProposalError::OnlyProposes",
                super::accept_proposal(&AcceptProposalError::OnlyProposes { by: tawny() })
            ),
            (
                "AcceptProposalError::AlreadyHandled",
                super::accept_proposal(&AcceptProposalError::AlreadyHandled {
                    by: tawny(),
                    accepted: true
                })
            ),
            (
                "AcceptProposalError::NameTaken",
                super::accept_proposal(&AcceptProposalError::NameTaken(item()))
            ),
            (
                "AcceptProposalError::UnknownNeed",
                super::accept_proposal(&AcceptProposalError::UnknownNeed(item()))
            ),
            (
                "AcceptProposalError::NoRepo",
                super::accept_proposal(&AcceptProposalError::NoRepo(item()))
            ),
            (
                "AcceptProposalError::Replaces",
                super::accept_proposal(&AcceptProposalError::Replaces(vec![Replaced {
                    name: item(),
                    decision: DecisionId::parse("tokens-d1").unwrap(),
                }]))
            ),
            (
                "AcceptProposalError::Contended",
                super::accept_proposal(&AcceptProposalError::Contended)
            ),
            (
                "AcceptProposalError::Unavailable",
                super::accept_proposal(&AcceptProposalError::Unavailable(fault()))
            ),
            (
                "DiscardProposalError::NotFound",
                super::discard_proposal(&DiscardProposalError::NotFound)
            ),
            (
                "DiscardProposalError::Closed",
                super::discard_proposal(&DiscardProposalError::Closed { by: tawny() })
            ),
            (
                "DiscardProposalError::OnlyProposes",
                super::discard_proposal(&DiscardProposalError::OnlyProposes { by: tawny() })
            ),
            (
                "DiscardProposalError::AlreadyHandled",
                super::discard_proposal(&DiscardProposalError::AlreadyHandled {
                    by: tawny(),
                    accepted: false
                })
            ),
            (
                "DiscardProposalError::Contended",
                super::discard_proposal(&DiscardProposalError::Contended)
            ),
            (
                "DiscardProposalError::Unavailable",
                super::discard_proposal(&DiscardProposalError::Unavailable(fault()))
            ),
        ]));
    }

    #[test]
    fn maps_brain_errors() {
        use plumage_backend_app::{
            BriefBrainError, DesignerBrainError, SearchBrainError, WriteBrainError,
        };
        let entry = plumage_kernel::EntryName::parse("tokens").unwrap();
        insta::assert_snapshot!(table(&[
            (
                "SearchBrainError::Unavailable",
                super::search_brain(&SearchBrainError::Unavailable(fault()))
            ),
            (
                "BriefBrainError::Unavailable",
                super::brief_brain(&BriefBrainError::Unavailable(fault()))
            ),
            (
                "DesignerBrainError::BrainUnavailable",
                super::designer_brain(&DesignerBrainError::BrainUnavailable(fault()))
            ),
            (
                "DesignerBrainError::BoardUnavailable",
                super::designer_brain(&DesignerBrainError::BoardUnavailable(fault()))
            ),
            (
                "WriteBrainError::TooLong",
                super::write_brain(&WriteBrainError::TooLong {
                    length: 601,
                    max: 600,
                })
            ),
            (
                "WriteBrainError::NoRepo",
                super::write_brain(&WriteBrainError::NoRepo)
            ),
            (
                "WriteBrainError::NotFound",
                super::write_brain(&WriteBrainError::NotFound(entry.clone()))
            ),
            (
                "WriteBrainError::BrokenPage",
                super::write_brain(&WriteBrainError::BrokenPage(entry))
            ),
            (
                "WriteBrainError::Unreachable",
                super::write_brain(&WriteBrainError::Unreachable(fault()))
            ),
            (
                "WriteBrainError::Unavailable",
                super::write_brain(&WriteBrainError::Unavailable(fault()))
            ),
        ]));
    }
}
