use plumage_backend_app::{
    AcceptChatProposalError, AnswerInChatError, ArchiveWorkError, DiscardChatProposalError,
    JoinWorkError, KeepChatReplyError, KeepPreviewError, ListDesignsError, ListPreviewedError,
    ListProjectsError, ListSignOffsError, ReadDesignError, ReadPreviewError, ReadProjectError,
    ReadWorkBriefError, RemoveProjectError, RestoreWorkError, SayInProjectError, SettleInChatError,
    SignOffDesignError, StartProjectError, SuspendProjectError, TakeWorkError,
    UnsuspendProjectError,
};
use plumage_backend_app::{
    ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
    AssignItemError, ClaimItemError, DeleteItemsError, EditItemError, GetItemError, ListBoardError,
    ListPlumeCostsError, ListPlumesError, ListPricesError, ListQuestionsError, OfferAgainError,
    OpenReworkError, ReadLinkedIssuesError, ReportChecksError, ReportDesignUsageError,
    ReportMergeError, ReportStatusError, ReportUsageError, RequestContextError, SaveProgressError,
    SetPriceError, SplitItemError, SubmitItemError, VerifyAgainError, WithdrawItemError,
    WithdrawQuestionError,
};
use plumage_backend_app::{AddWorkWaitError, ReadWorkWaitsError, RemoveWorkWaitError};
use plumage_backend_app::{BrainStoreError, BriefBrainError, SearchBrainError, WriteBrainError};
use plumage_backend_app::{
    ChangeMergeGatesError, ReadAerieError, ReadMergeGatesError, RecordAerieActError,
    SetAerieAllowedError, SetAerieLimitError,
};
use plumage_backend_app::{
    ConnectIdeasError, DisconnectIdeasError, ReadIdeasError, SetIdeaLevelError,
};
use plumage_backend_app::{
    ReadSpecError, ReportBuiltDifferentlyError, RewriteSpecLineError, SpecCauseError,
    WriteSpecLineError,
};
use plumage_backend_domain::ProposeError;
use plumage_kernel::{Fault, GateError, ItemName, PlumeName, QuestionId};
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

pub fn report_merge(error: &ReportMergeError) -> Status {
    let message = error.to_string();
    match error {
        ReportMergeError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        ReportMergeError::NotDoneWork => {
            status(Code::FailedPrecondition, ErrorReason::NotVerified, message)
        }
        ReportMergeError::Contended => status(Code::Aborted, ErrorReason::Contended, message),
        ReportMergeError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn open_rework(error: &OpenReworkError) -> Status {
    let message = error.to_string();
    match error {
        OpenReworkError::NotFound => status(Code::NotFound, ErrorReason::ItemNotFound, message),
        OpenReworkError::NotVerified => {
            status(Code::FailedPrecondition, ErrorReason::NotVerified, message)
        }
        OpenReworkError::TooOften => status(
            Code::FailedPrecondition,
            ErrorReason::VerifiedTooOften,
            message,
        ),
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
        ReportDesignUsageError::NotFound => no_work(error.to_string()),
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
        AddItemError::UnknownProject(_) => no_project(message),
        AddItemError::BoundElsewhere { item, project } => status_with(
            Code::FailedPrecondition,
            ErrorReason::BoundElsewhere,
            message,
            vec![
                ("item".to_owned(), item.to_string()),
                ("project".to_owned(), project.to_string()),
            ],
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
        ClaimItemError::Suspended { by } => settled_by(ErrorReason::ProjectSuspended, by, message),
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
        SubmitItemError::ResultsRefused(refusal) => status(
            Code::FailedPrecondition,
            ErrorReason::ResultsRefused,
            format!("{message}: {refusal}"),
        ),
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
        EditItemError::UnknownProject(_) => no_project(message),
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
        AnswerInChatError::UnknownWork => no_work(message),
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
        AnswerInChatError::NotSettled(refused) => match refused {
            SettleInChatError::Contended => contended(message),
            SettleInChatError::Unavailable(fault) => unavailable(fault),
            SettleInChatError::NotDecidedByPerson
            | SettleInChatError::UnknownItem(_)
            | SettleInChatError::NothingToSettle(_)
            | SettleInChatError::LinesNeedAQuestion(_)
            | SettleInChatError::TooLongToAnswer(_) => {
                status(Code::FailedPrecondition, ErrorReason::NotSettled, message)
            }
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

pub fn list_designs(error: &ListDesignsError) -> Status {
    let message = error.to_string();
    match error {
        ListDesignsError::UnknownProject => no_project(message),
        ListDesignsError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn read_design(error: &ReadDesignError) -> Status {
    let message = error.to_string();
    match error {
        ReadDesignError::UnknownProject => no_project(message),
        ReadDesignError::UnknownDesign => invalid(&[FieldViolation {
            field: "name",
            problem: message,
        }]),
        ReadDesignError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn sign_off_design(error: &SignOffDesignError) -> Status {
    let message = error.to_string();
    match error {
        SignOffDesignError::UnknownProject => no_project(message),
        SignOffDesignError::UnknownDesign => invalid(&[FieldViolation {
            field: "name",
            problem: message,
        }]),
        SignOffDesignError::NotAPerson { by } => status_with(
            Code::PermissionDenied,
            ErrorReason::NotAPerson,
            message,
            vec![("by".to_owned(), by.to_string())],
        ),
        SignOffDesignError::Unavailable(fault) => unavailable(fault),
    }
}

fn bad_cause(error: &SpecCauseError) -> Status {
    invalid(&[FieldViolation {
        field: "cause",
        problem: error.to_string(),
    }])
}

pub fn write_spec_line(error: &WriteSpecLineError) -> Status {
    let message = error.to_string();
    match error {
        WriteSpecLineError::UnknownWork(_) => no_work(message),
        WriteSpecLineError::Cause(cause) => bad_cause(cause),
        WriteSpecLineError::Contended => contended(message),
        WriteSpecLineError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn rewrite_spec_line(error: &RewriteSpecLineError) -> Status {
    let message = error.to_string();
    match error {
        RewriteSpecLineError::UnknownLine(_) => invalid(&[FieldViolation {
            field: "line",
            problem: message,
        }]),
        RewriteSpecLineError::Unchanged(_) => invalid(&[FieldViolation {
            field: "text",
            problem: message,
        }]),
        RewriteSpecLineError::Cause(cause) => bad_cause(cause),
        RewriteSpecLineError::Contended => contended(message),
        RewriteSpecLineError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn add_work_wait(error: &AddWorkWaitError) -> Status {
    let message = error.to_string();
    match error {
        AddWorkWaitError::UnknownWork(_) => no_work(message),
        AddWorkWaitError::OnItself(_) | AddWorkWaitError::Loop { .. } => {
            status(Code::FailedPrecondition, ErrorReason::WorkWaitLoop, message)
        }
        AddWorkWaitError::Contended => contended(message),
        AddWorkWaitError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn remove_work_wait(error: &RemoveWorkWaitError) -> Status {
    let message = error.to_string();
    match error {
        RemoveWorkWaitError::NoSuchLink(..) => invalid(&[FieldViolation {
            field: "needs",
            problem: message,
        }]),
        RemoveWorkWaitError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn read_work_waits(error: &ReadWorkWaitsError) -> Status {
    let message = error.to_string();
    match error {
        ReadWorkWaitsError::UnknownWork(_) => no_work(message),
        ReadWorkWaitsError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn read_spec(error: &ReadSpecError) -> Status {
    let message = error.to_string();
    match error {
        ReadSpecError::UnknownWork(_) => no_work(message),
        ReadSpecError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn report_built_differently(error: &ReportBuiltDifferentlyError) -> Status {
    let message = error.to_string();
    let field = |field| {
        invalid(&[FieldViolation {
            field,
            problem: message.clone(),
        }])
    };
    match error {
        ReportBuiltDifferentlyError::UnknownWork(_) => no_work(message),
        ReportBuiltDifferentlyError::UnknownLine(_) => field("line"),
        ReportBuiltDifferentlyError::UnknownItem => field("item"),
        ReportBuiltDifferentlyError::NoSuchDecision(_)
        | ReportBuiltDifferentlyError::NoSuchQuestion { .. }
        | ReportBuiltDifferentlyError::QuestionWithdrawn { .. } => field("settled"),
        ReportBuiltDifferentlyError::Contended => contended(message),
        ReportBuiltDifferentlyError::Unavailable(fault) => unavailable(fault),
    }
}

fn not_a_person(by: &plumage_kernel::PlumeName, message: String) -> Status {
    status_with(
        Code::PermissionDenied,
        ErrorReason::NotAPerson,
        message,
        vec![("by".to_owned(), by.to_string())],
    )
}

pub fn connect_ideas(error: &ConnectIdeasError) -> Status {
    let message = error.to_string();
    match error {
        ConnectIdeasError::UnknownProject => no_project(message),
        ConnectIdeasError::NobodyTrusted => invalid(&[FieldViolation {
            field: "people",
            problem: message,
        }]),
        ConnectIdeasError::NotAPerson { by } => not_a_person(by, message),
        ConnectIdeasError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn disconnect_ideas(error: &DisconnectIdeasError) -> Status {
    let message = error.to_string();
    match error {
        DisconnectIdeasError::NotConnected => invalid(&[FieldViolation {
            field: "project",
            problem: message,
        }]),
        DisconnectIdeasError::NotAPerson { by } => not_a_person(by, message),
        DisconnectIdeasError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn set_idea_level(error: &SetIdeaLevelError) -> Status {
    let message = error.to_string();
    match error {
        SetIdeaLevelError::UnknownIdea(_) => invalid(&[FieldViolation {
            field: "number",
            problem: message,
        }]),
        SetIdeaLevelError::NotAPerson { by } => not_a_person(by, message),
        SetIdeaLevelError::Contended => contended(message),
        SetIdeaLevelError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn read_ideas(error: &ReadIdeasError) -> Status {
    match error {
        ReadIdeasError::UnknownProject => no_project(error.to_string()),
        ReadIdeasError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn read_merge_gates(error: &ReadMergeGatesError) -> Status {
    let message = error.to_string();
    match error {
        ReadMergeGatesError::UnknownProject => no_project(message),
        ReadMergeGatesError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn change_merge_gates(error: &ChangeMergeGatesError) -> Status {
    let message = error.to_string();
    match error {
        ChangeMergeGatesError::UnknownProject => no_project(message),
        ChangeMergeGatesError::NotAPersonOrDesigner { by } => status_with(
            Code::PermissionDenied,
            ErrorReason::NotAPerson,
            message,
            vec![("by".to_owned(), by.to_string())],
        ),
        ChangeMergeGatesError::Refused(refusal) => invalid(&[FieldViolation {
            field: match refusal {
                GateError::NoSuchPlace { .. } => "place",
                GateError::Fixed(_)
                | GateError::AlreadyThere(_)
                | GateError::NotThere(_)
                | GateError::UnknownGate
                | GateError::NoSetting(_)
                | GateError::BadSetting(_) => "gate",
            },
            problem: message,
        }]),
        ChangeMergeGatesError::Contended => contended(message),
        ChangeMergeGatesError::Unavailable(fault) => unavailable(fault),
    }
}

fn only_a_person(by: &PlumeName, message: String) -> Status {
    status_with(
        Code::PermissionDenied,
        ErrorReason::NotAPerson,
        message,
        vec![("by".to_owned(), by.to_string())],
    )
}

pub fn read_aerie(error: &ReadAerieError) -> Status {
    let message = error.to_string();
    match error {
        ReadAerieError::UnknownProject => no_project(message),
        ReadAerieError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn set_aerie_allowed(error: &SetAerieAllowedError) -> Status {
    let message = error.to_string();
    match error {
        SetAerieAllowedError::UnknownProject => no_project(message),
        SetAerieAllowedError::NotAPerson { by } => only_a_person(by, message),
        SetAerieAllowedError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn set_aerie_limit(error: &SetAerieLimitError) -> Status {
    let message = error.to_string();
    match error {
        SetAerieLimitError::UnknownProject => no_project(message),
        SetAerieLimitError::NotAPerson { by } => only_a_person(by, message),
        SetAerieLimitError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn record_aerie_act(error: &RecordAerieActError) -> Status {
    let message = error.to_string();
    match error {
        RecordAerieActError::UnknownProject => no_project(message),
        RecordAerieActError::TurnedOff(kind) => status_with(
            Code::FailedPrecondition,
            ErrorReason::AerieTurnedOff,
            message,
            vec![("kind".to_owned(), kind.slug().to_owned())],
        ),
        RecordAerieActError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn suspend_project(error: &SuspendProjectError) -> Status {
    let message = error.to_string();
    match error {
        SuspendProjectError::UnknownProject => no_project(message),
        SuspendProjectError::NotAPersonOrDesigner { by } => only_a_person(by, message),
        SuspendProjectError::Contended => contended(message),
        SuspendProjectError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn unsuspend_project(error: &UnsuspendProjectError) -> Status {
    let message = error.to_string();
    match error {
        UnsuspendProjectError::UnknownProject => no_project(message),
        UnsuspendProjectError::NotAPersonOrDesigner { by } => only_a_person(by, message),
        UnsuspendProjectError::Contended => contended(message),
        UnsuspendProjectError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn list_sign_offs(error: &ListSignOffsError) -> Status {
    let message = error.to_string();
    match error {
        ListSignOffsError::UnknownProject => no_project(message),
        ListSignOffsError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn keep_preview(error: &KeepPreviewError) -> Status {
    let message = error.to_string();
    match error {
        KeepPreviewError::UnknownProject => no_project(message),
        KeepPreviewError::UnknownDesign => invalid(&[FieldViolation {
            field: "preview",
            problem: message,
        }]),
        KeepPreviewError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn list_previewed(error: &ListPreviewedError) -> Status {
    let message = error.to_string();
    match error {
        ListPreviewedError::UnknownProject => no_project(message),
        ListPreviewedError::Unavailable(fault) => unavailable(fault),
    }
}

pub fn read_preview(error: &ReadPreviewError) -> Status {
    let message = error.to_string();
    match error {
        ReadPreviewError::UnknownProject => no_project(message),
        ReadPreviewError::NoPreview => invalid(&[FieldViolation {
            field: "name",
            problem: message,
        }]),
        ReadPreviewError::Unavailable(fault) => unavailable(fault),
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

pub fn join_work(error: &JoinWorkError) -> Status {
    let message = error.to_string();
    match error {
        JoinWorkError::UnknownProject => no_project(message),
        JoinWorkError::UnknownWork => no_work(message),
        JoinWorkError::SameWork => invalid(&[FieldViolation {
            field: "into",
            problem: message,
        }]),
        JoinWorkError::BothWaiting => invalid(&[FieldViolation {
            field: "from",
            problem: message,
        }]),
        JoinWorkError::WaitLoop { .. } => {
            status(Code::FailedPrecondition, ErrorReason::WorkWaitLoop, message)
        }
        JoinWorkError::Contended => contended(message),
        JoinWorkError::Unavailable(fault) => unavailable(fault),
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
        RemoveProjectError::Brain(error) => write_brain(error),
        RemoveProjectError::Unavailable(fault) => unavailable(fault),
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

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use plumage_backend_app::{
        ActOnClaimError, AddItemError, AllowItemError, AnswerQuestionError, AskQuestionError,
        AssignItemError, ClaimItemError, DeleteItemsError, EditItemError, GetItemError,
        ListBoardError, ListPlumeCostsError, ListPlumesError, ListPricesError, ListQuestionsError,
        OfferAgainError, OpenReworkError, ReportChecksError, ReportDesignUsageError,
        ReportMergeError, ReportStatusError, ReportUsageError, RequestContextError,
        SaveProgressError, SetPriceError, SplitItemError, SubmitItemError, SuspendProjectError,
        UnsuspendProjectError, VerifyAgainError, WithdrawItemError, WithdrawQuestionError,
    };
    use plumage_backend_domain::LinkError;
    use plumage_kernel::{Fault, ItemName, PlumeName, QuestionId};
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
    fn suspending_and_taking_up_again_answer_with_their_own_reasons() {
        let refused = |status: &Status| {
            let details = status.get_error_details();
            details.error_info().unwrap().reason.clone()
        };
        let suspending = [
            SuspendProjectError::UnknownProject,
            SuspendProjectError::NotAPersonOrDesigner { by: tawny() },
            SuspendProjectError::Contended,
            SuspendProjectError::Unavailable(fault()),
        ];
        let taking_up = [
            UnsuspendProjectError::UnknownProject,
            UnsuspendProjectError::NotAPersonOrDesigner { by: tawny() },
            UnsuspendProjectError::Contended,
            UnsuspendProjectError::Unavailable(fault()),
        ];
        let reasons = [
            "ERROR_REASON_PROJECT_NOT_FOUND",
            "ERROR_REASON_NOT_A_PERSON",
            "ERROR_REASON_CONTENDED",
            "ERROR_REASON_BOARD_UNAVAILABLE",
        ];
        let first = suspending.map(|error| refused(&super::suspend_project(&error)));
        let second = taking_up.map(|error| refused(&super::unsuspend_project(&error)));
        assert_eq!(first, reasons);
        assert_eq!(second, reasons);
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
    fn maps_report_merge_errors() {
        insta::assert_snapshot!(table(&[
            (
                "ReportMergeError::NotFound",
                super::report_merge(&ReportMergeError::NotFound),
            ),
            (
                "ReportMergeError::NotDoneWork",
                super::report_merge(&ReportMergeError::NotDoneWork),
            ),
            (
                "ReportMergeError::Contended",
                super::report_merge(&ReportMergeError::Contended),
            ),
            (
                "ReportMergeError::Unavailable",
                super::report_merge(&ReportMergeError::Unavailable(fault())),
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
                "OpenReworkError::TooOften",
                super::open_rework(&OpenReworkError::TooOften),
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
                "AddItemError::UnknownProject",
                super::add(&AddItemError::UnknownProject("finch".parse().unwrap(),)),
            ),
            (
                "AddItemError::BoundElsewhere",
                super::add(&AddItemError::BoundElsewhere {
                    item: ItemName::parse("built").unwrap(),
                    project: "finch".parse().unwrap(),
                }),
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
                "ClaimItemError::Suspended",
                super::claim(&ClaimItemError::Suspended { by: tawny() })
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
                "EditItemError::UnknownProject",
                super::edit_item(&EditItemError::UnknownProject("finch".parse().unwrap(),)),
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

    #[test]
    fn maps_brain_errors() {
        use plumage_backend_app::{BriefBrainError, SearchBrainError, WriteBrainError};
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
