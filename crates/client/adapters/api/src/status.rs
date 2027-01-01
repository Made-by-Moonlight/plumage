use plumage_client_app::{BoardApiError, BrainApiError, ProjectApiError};
use plumage_kernel::{Fault, PlumeName};
use plumage_protocol::errors::v1::ErrorReason;
use tonic::{Code, Status};
use tonic_types::{ErrorDetails, ErrorInfo, StatusExt};

use crate::wire::{self, WireError};

fn bad(error: WireError) -> BoardApiError {
    BoardApiError::BadResponse(Fault::new(error))
}

fn named<T>(
    info: &ErrorInfo,
    field: &'static str,
    parse: impl Fn(&'static str, &str) -> Result<T, WireError>,
) -> Result<T, WireError> {
    parse(field, info.metadata.get(field).map_or("", String::as_str))
}

enum Answer {
    Unreachable(Status),
    Bad(WireError),
}

fn transport(status: Status) -> Answer {
    match status.code() {
        Code::Unavailable | Code::DeadlineExceeded | Code::Cancelled | Code::Unknown => {
            Answer::Unreachable(status)
        }
        Code::Unimplemented => Answer::Bad(WireError::Unimplemented),
        Code::Ok
        | Code::InvalidArgument
        | Code::NotFound
        | Code::AlreadyExists
        | Code::PermissionDenied
        | Code::ResourceExhausted
        | Code::FailedPrecondition
        | Code::Aborted
        | Code::OutOfRange
        | Code::Internal
        | Code::DataLoss
        | Code::Unauthenticated => Answer::Bad(WireError::NoReason),
    }
}

fn violated_fields(details: &ErrorDetails) -> Vec<String> {
    details
        .bad_request()
        .map_or_else(Default::default, |request| {
            request
                .field_violations
                .iter()
                .map(|violation| violation.field.clone())
                .collect()
        })
}

fn handler(info: &ErrorInfo) -> Result<(PlumeName, bool), WireError> {
    let accepted = match info.metadata.get("accepted").map(String::as_str) {
        Some("true") => true,
        Some("false") => false,
        Some(_) | None => return Err(WireError::OtherReason(info.reason.clone())),
    };
    Ok((named(info, "by", wire::plume)?, accepted))
}

fn longest(info: &ErrorInfo) -> Result<usize, WireError> {
    named(info, "max", wire::count)
}

fn needed(info: &ErrorInfo) -> BoardApiError {
    let needing = info.metadata.get("by").map_or("", String::as_str);
    let by = needing
        .split_whitespace()
        .map(|raw| wire::name("by", raw))
        .collect::<Result<Vec<_>, _>>();
    match (named(info, "item", wire::name), by) {
        (Ok(item), Ok(by)) => BoardApiError::NeededBy { item, by },
        (Err(error), _) | (_, Err(error)) => bad(error),
    }
}

fn bound_elsewhere(info: &ErrorInfo) -> BoardApiError {
    match (
        named(info, "item", wire::name),
        named(info, "project", |_field, raw| wire::project_id(raw)),
    ) {
        (Ok(item), Ok(project)) => BoardApiError::BoundElsewhere { item, project },
        (Err(error), _) | (_, Err(error)) => bad(error),
    }
}

pub fn into_api_error(status: Status) -> BoardApiError {
    let details = status.get_error_details();
    let Some(info) = details.error_info() else {
        return match transport(status) {
            Answer::Unreachable(status) => BoardApiError::Unreachable(Fault::new(status)),
            Answer::Bad(error) => bad(error),
        };
    };
    let Some(reason) = ErrorReason::from_str_name(&info.reason) else {
        return bad(WireError::UnknownReason(info.reason.clone()));
    };
    board_reason(reason, info, &details, status.message())
}

fn board_reason(
    reason: ErrorReason,
    info: &ErrorInfo,
    details: &ErrorDetails,
    message: &str,
) -> BoardApiError {
    match reason {
        ErrorReason::Unspecified => bad(WireError::NoReason),
        ErrorReason::InvalidField => BoardApiError::InvalidFields(violated_fields(details)),
        ErrorReason::ItemNotFound | ErrorReason::WorkNotFound => BoardApiError::NotFound,
        ErrorReason::ItemAlreadyExists => BoardApiError::AlreadyExists,
        ErrorReason::UnknownVerifiedItem => BoardApiError::UnknownVerifiedItem,
        ErrorReason::VerifiesAVerification => BoardApiError::VerifiesAVerification,
        ErrorReason::MissingOutcome => BoardApiError::MissingOutcome,
        ErrorReason::UnknownLinkedItem => {
            let item = info.metadata.get("item").map_or("", String::as_str);
            wire::name("item", item).map_or_else(bad, BoardApiError::UnknownLinkedItem)
        }
        ErrorReason::ClaimedByOther => {
            let holder = info.metadata.get("plume").map_or("", String::as_str);
            wire::plume("plume", holder).map_or_else(bad, |by| BoardApiError::ClaimedByOther { by })
        }
        ErrorReason::ItemDone => BoardApiError::ItemDone,
        ErrorReason::NeedsPerson => match info.metadata.get("question") {
            None => BoardApiError::NeedsPerson,
            Some(question) => match wire::question_id("question", question) {
                Ok(question) => BoardApiError::AwaitsAnswer { question },
                Err(error) => bad(error),
            },
        },
        ErrorReason::QuestionNotFound => BoardApiError::QuestionNotFound,
        ErrorReason::AlreadyAnswered => match named(info, "by", wire::plume) {
            Ok(by) => BoardApiError::AlreadyAnswered { by },
            Err(error) => bad(error),
        },
        ErrorReason::QuestionWithdrawn => match named(info, "by", wire::plume) {
            Ok(by) => BoardApiError::QuestionWithdrawn { by },
            Err(error) => bad(error),
        },
        ErrorReason::ContextAlreadyWanted => match named(info, "by", wire::plume) {
            Ok(by) => BoardApiError::ContextAlreadyWanted { by },
            Err(error) => bad(error),
        },
        ErrorReason::QuestionOpen => match named(info, "question", wire::question_id) {
            Ok(question) => BoardApiError::QuestionOpen { question },
            Err(error) => bad(error),
        },
        ErrorReason::MissingVerdict => BoardApiError::MissingVerdict,
        ErrorReason::VerdictOnWork => BoardApiError::VerdictOnWork,
        ErrorReason::MissingCommit => BoardApiError::MissingCommit,
        ErrorReason::WorkNotBuilt => BoardApiError::WorkNotBuilt,
        ErrorReason::OtherCommit => BoardApiError::OtherCommit,
        ErrorReason::ResultsRefused => BoardApiError::ResultsRefused(message.to_owned()),
        ErrorReason::ChecksOnVerification => BoardApiError::ChecksOnVerification,
        ErrorReason::NotSubmitted => BoardApiError::NotSubmitted,
        ErrorReason::ChecksDiffer => BoardApiError::ChecksDiffer,
        ErrorReason::NotVerified => BoardApiError::NotVerified,
        ErrorReason::VerifiedTooOften => BoardApiError::VerifiedTooOften,
        ErrorReason::SplitRefused => BoardApiError::SplitRefused(message.to_owned()),
        ErrorReason::NotClaimed => BoardApiError::NotClaimed,
        ErrorReason::LeaseExpired => BoardApiError::LeaseExpired,
        ErrorReason::Contended => BoardApiError::Contended,
        ErrorReason::BoardUnavailable => BoardApiError::BoardUnavailable,
        ErrorReason::ItemWithdrawn => match named(info, "by", wire::plume) {
            Ok(by) => BoardApiError::Withdrawn { by },
            Err(error) => bad(error),
        },
        ErrorReason::ProjectSuspended => match named(info, "by", wire::plume) {
            Ok(by) => BoardApiError::Suspended { by },
            Err(error) => bad(error),
        },
        ErrorReason::NeedsItself => BoardApiError::NeedsItself,
        ErrorReason::ProjectNotFound => BoardApiError::UnknownProject,
        ErrorReason::BoundElsewhere => bound_elsewhere(info),
        ErrorReason::OutcomeOnVerification => BoardApiError::OutcomeOnVerification,
        ErrorReason::ItemHasHistory => match named(info, "item", wire::name) {
            Ok(item) => BoardApiError::HasHistory { item },
            Err(error) => bad(error),
        },
        ErrorReason::ItemNeeded => needed(info),
        ErrorReason::TooLong => {
            longest(info).map_or_else(bad, |max| BoardApiError::TooLong { max })
        }
        ErrorReason::DecisionNotFound
        | ErrorReason::ProposalNotFound
        | ErrorReason::ProposalHandled
        | ErrorReason::ReplyNotAwaited
        | ErrorReason::DraftedTwice
        | ErrorReason::NoRepo
        | ErrorReason::BrainUnavailable
        | ErrorReason::BrainUnreachable
        | ErrorReason::BrainEntryNotFound
        | ErrorReason::BrainEntryTooLong
        | ErrorReason::BrainNoRepo
        | ErrorReason::BrainBrokenPage
        | ErrorReason::NotAPerson
        | ErrorReason::AerieTurnedOff
        | ErrorReason::NotSettled
        | ErrorReason::WorkWaitLoop => bad(WireError::OtherReason(info.reason.clone())),
    }
}

fn project_bad(error: WireError) -> ProjectApiError {
    ProjectApiError::BadResponse(Fault::new(error))
}

fn project_handled(info: &ErrorInfo) -> ProjectApiError {
    handler(info).map_or_else(project_bad, |(by, accepted)| {
        ProjectApiError::ProposalHandled { by, accepted }
    })
}

pub fn into_project_error(status: Status) -> ProjectApiError {
    if status.code() == Code::Unimplemented {
        return ProjectApiError::Unimplemented;
    }
    let details = status.get_error_details();
    let Some(info) = details.error_info() else {
        return match transport(status) {
            Answer::Unreachable(status) => ProjectApiError::Unreachable(Fault::new(status)),
            Answer::Bad(error) => project_bad(error),
        };
    };
    let Some(reason) = ErrorReason::from_str_name(&info.reason) else {
        return project_bad(WireError::UnknownReason(info.reason.clone()));
    };
    let refusal = status.message().to_owned();
    match reason {
        ErrorReason::Unspecified => project_bad(WireError::NoReason),
        ErrorReason::InvalidField => ProjectApiError::InvalidFields(violated_fields(&details)),
        ErrorReason::ProjectNotFound => ProjectApiError::UnknownProject,
        ErrorReason::WorkNotFound => ProjectApiError::UnknownWork,
        ErrorReason::BoardUnavailable => ProjectApiError::BoardUnavailable,
        ErrorReason::Contended => ProjectApiError::Contended,
        ErrorReason::ReplyNotAwaited => match info.metadata.get("by") {
            None => ProjectApiError::NotHeld { by: None },
            Some(by) => match wire::plume("by", by) {
                Ok(by) => ProjectApiError::NotHeld { by: Some(by) },
                Err(error) => project_bad(error),
            },
        },
        ErrorReason::NotAPerson => match named(info, "by", wire::plume) {
            Ok(by) => ProjectApiError::NotAPerson { by },
            Err(error) => project_bad(error),
        },
        ErrorReason::AerieTurnedOff => match named(info, "kind", wire::aerie_kind) {
            Ok(kind) => ProjectApiError::AerieTurnedOff { kind },
            Err(error) => project_bad(error),
        },
        ErrorReason::ProposalNotFound => ProjectApiError::ProposalNotFound,
        ErrorReason::NotSettled => ProjectApiError::NotSettled(refusal),
        ErrorReason::WorkWaitLoop => ProjectApiError::WorkWaitLoop(refusal),
        ErrorReason::ProposalHandled => project_handled(info),
        ErrorReason::BrainUnavailable
        | ErrorReason::BrainUnreachable
        | ErrorReason::BrainEntryNotFound
        | ErrorReason::BrainEntryTooLong
        | ErrorReason::BrainNoRepo
        | ErrorReason::BrainBrokenPage => ProjectApiError::BrainRefused,
        ErrorReason::ItemAlreadyExists
        | ErrorReason::UnknownLinkedItem
        | ErrorReason::DraftedTwice
        | ErrorReason::NoRepo
        | ErrorReason::DecisionNotFound => ProjectApiError::ProposalRefused(refusal),
        ErrorReason::ItemNotFound
        | ErrorReason::UnknownVerifiedItem
        | ErrorReason::VerifiesAVerification
        | ErrorReason::MissingOutcome
        | ErrorReason::ClaimedByOther
        | ErrorReason::ItemDone
        | ErrorReason::NeedsPerson
        | ErrorReason::QuestionNotFound
        | ErrorReason::AlreadyAnswered
        | ErrorReason::QuestionWithdrawn
        | ErrorReason::ContextAlreadyWanted
        | ErrorReason::QuestionOpen
        | ErrorReason::MissingVerdict
        | ErrorReason::VerdictOnWork
        | ErrorReason::MissingCommit
        | ErrorReason::WorkNotBuilt
        | ErrorReason::OtherCommit
        | ErrorReason::ResultsRefused
        | ErrorReason::ChecksOnVerification
        | ErrorReason::NotSubmitted
        | ErrorReason::ChecksDiffer
        | ErrorReason::NotClaimed
        | ErrorReason::LeaseExpired
        | ErrorReason::ItemWithdrawn
        | ErrorReason::ProjectSuspended
        | ErrorReason::NeedsItself
        | ErrorReason::BoundElsewhere
        | ErrorReason::OutcomeOnVerification
        | ErrorReason::ItemHasHistory
        | ErrorReason::ItemNeeded
        | ErrorReason::TooLong
        | ErrorReason::NotVerified
        | ErrorReason::VerifiedTooOften
        | ErrorReason::SplitRefused => project_bad(WireError::OtherReason(info.reason.clone())),
    }
}

fn brain_bad(error: WireError) -> BrainApiError {
    BrainApiError::BadResponse(Fault::new(error))
}

pub fn into_brain_error(status: Status) -> BrainApiError {
    if status.code() == Code::Unimplemented {
        return BrainApiError::Unimplemented;
    }
    let details = status.get_error_details();
    let Some(info) = details.error_info() else {
        return match transport(status) {
            Answer::Unreachable(status) => BrainApiError::Unreachable(Fault::new(status)),
            Answer::Bad(error) => brain_bad(error),
        };
    };
    let Some(reason) = ErrorReason::from_str_name(&info.reason) else {
        return brain_bad(WireError::UnknownReason(info.reason.clone()));
    };
    match reason {
        ErrorReason::Unspecified => brain_bad(WireError::NoReason),
        ErrorReason::InvalidField => BrainApiError::InvalidFields(violated_fields(&details)),
        ErrorReason::BrainUnavailable | ErrorReason::BoardUnavailable => {
            BrainApiError::BrainUnavailable
        }
        ErrorReason::BrainUnreachable => BrainApiError::BrainUnreachable,
        ErrorReason::BrainEntryNotFound => {
            named(info, "entry", wire::entry_name).map_or_else(brain_bad, BrainApiError::NotFound)
        }
        ErrorReason::BrainBrokenPage => {
            named(info, "entry", wire::entry_name).map_or_else(brain_bad, BrainApiError::BrokenPage)
        }
        ErrorReason::BrainNoRepo => BrainApiError::NoRepo,
        ErrorReason::BrainEntryTooLong => {
            let parsed = named(info, "length", wire::count)
                .and_then(|length| Ok((length, named(info, "max", wire::count)?)));
            parsed.map_or_else(brain_bad, |(length, max)| BrainApiError::TooLong {
                length,
                max,
            })
        }
        ErrorReason::ItemNotFound
        | ErrorReason::ItemAlreadyExists
        | ErrorReason::UnknownVerifiedItem
        | ErrorReason::VerifiesAVerification
        | ErrorReason::MissingOutcome
        | ErrorReason::UnknownLinkedItem
        | ErrorReason::ClaimedByOther
        | ErrorReason::ItemDone
        | ErrorReason::NeedsPerson
        | ErrorReason::QuestionNotFound
        | ErrorReason::AlreadyAnswered
        | ErrorReason::QuestionWithdrawn
        | ErrorReason::ContextAlreadyWanted
        | ErrorReason::QuestionOpen
        | ErrorReason::MissingVerdict
        | ErrorReason::VerdictOnWork
        | ErrorReason::MissingCommit
        | ErrorReason::WorkNotBuilt
        | ErrorReason::OtherCommit
        | ErrorReason::ResultsRefused
        | ErrorReason::ChecksOnVerification
        | ErrorReason::NotSubmitted
        | ErrorReason::ChecksDiffer
        | ErrorReason::NotClaimed
        | ErrorReason::LeaseExpired
        | ErrorReason::Contended
        | ErrorReason::ItemWithdrawn
        | ErrorReason::ProjectSuspended
        | ErrorReason::AerieTurnedOff
        | ErrorReason::NotSettled
        | ErrorReason::NeedsItself
        | ErrorReason::BoundElsewhere
        | ErrorReason::OutcomeOnVerification
        | ErrorReason::ItemHasHistory
        | ErrorReason::ItemNeeded
        | ErrorReason::TooLong
        | ErrorReason::DecisionNotFound
        | ErrorReason::ProposalNotFound
        | ErrorReason::ProposalHandled
        | ErrorReason::ReplyNotAwaited
        | ErrorReason::DraftedTwice
        | ErrorReason::NoRepo
        | ErrorReason::NotVerified
        | ErrorReason::VerifiedTooOften
        | ErrorReason::ProjectNotFound
        | ErrorReason::WorkNotFound
        | ErrorReason::NotAPerson
        | ErrorReason::WorkWaitLoop
        | ErrorReason::SplitRefused => brain_bad(WireError::OtherReason(info.reason.clone())),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use plumage_client_app::{BoardApiError, BrainApiError, ProjectApiError};
    use plumage_protocol::errors::v1::ErrorReason;
    use tonic::{Code, Status};
    use tonic_types::{ErrorDetails, StatusExt};

    use super::{into_api_error, into_brain_error, into_project_error};

    fn with_reason(reason: &str, metadata: &[(&str, &str)]) -> Status {
        let metadata: HashMap<String, String> = metadata
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        Status::with_error_details(
            Code::FailedPrecondition,
            "x",
            ErrorDetails::with_error_info(reason, "plumage", metadata),
        )
    }

    #[test]
    fn project_reasons_map_to_project_errors() {
        let read = |reason: ErrorReason| into_project_error(with_reason(reason.as_str_name(), &[]));
        assert!(matches!(
            read(ErrorReason::ProjectNotFound),
            ProjectApiError::UnknownProject
        ));
        assert!(matches!(
            read(ErrorReason::WorkNotFound),
            ProjectApiError::UnknownWork
        ));
        assert!(matches!(
            read(ErrorReason::BoardUnavailable),
            ProjectApiError::BoardUnavailable
        ));
        assert!(matches!(
            read(ErrorReason::BrainUnavailable),
            ProjectApiError::BrainRefused
        ));
        assert!(matches!(
            read(ErrorReason::InvalidField),
            ProjectApiError::InvalidFields(_)
        ));
        assert!(matches!(
            into_project_error(Status::unimplemented("no such method")),
            ProjectApiError::Unimplemented
        ));
        assert!(matches!(
            into_project_error(Status::unavailable("connection refused")),
            ProjectApiError::Unreachable(_)
        ));
        assert!(matches!(
            into_project_error(Status::internal("panic")),
            ProjectApiError::BadResponse(_)
        ));
    }

    #[test]
    fn transport_failures_mean_the_server_is_unreachable() {
        assert!(matches!(
            into_api_error(Status::unavailable("connection refused")),
            BoardApiError::Unreachable(_)
        ));
        assert!(matches!(
            into_api_error(Status::internal("panic")),
            BoardApiError::BadResponse(_)
        ));
    }

    #[test]
    fn reads_the_holder_from_metadata() {
        let error = into_api_error(with_reason(
            ErrorReason::ClaimedByOther.as_str_name(),
            &[("plume", "tawny")],
        ));
        assert!(matches!(error, BoardApiError::ClaimedByOther { by } if by.as_str() == "tawny"));
        assert!(matches!(
            into_api_error(with_reason(ErrorReason::ClaimedByOther.as_str_name(), &[])),
            BoardApiError::BadResponse(_)
        ));
    }

    #[test]
    fn reads_who_withdrew_and_what_blocks_a_delete_from_metadata() {
        let read = |reason: ErrorReason, metadata: &[(&str, &str)]| {
            into_api_error(with_reason(reason.as_str_name(), metadata))
        };
        assert!(matches!(
            read(ErrorReason::ItemWithdrawn, &[("by", "kit")]),
            BoardApiError::Withdrawn { by } if by.as_str() == "kit"
        ));
        assert!(matches!(
            read(ErrorReason::NeedsItself, &[]),
            BoardApiError::NeedsItself
        ));
        assert!(matches!(
            read(ErrorReason::OutcomeOnVerification, &[]),
            BoardApiError::OutcomeOnVerification
        ));
        assert!(matches!(
            read(ErrorReason::ItemHasHistory, &[("item", "x")]),
            BoardApiError::HasHistory { item } if item.as_str() == "x"
        ));
        assert!(matches!(
            read(ErrorReason::ItemNeeded, &[("item", "x"), ("by", "y z")]),
            BoardApiError::NeededBy { item, by } if item.as_str() == "x" && by.len() == 2
        ));
        assert!(matches!(
            read(
                ErrorReason::ItemNeeded,
                &[("item", "x"), ("by", "Not a name")]
            ),
            BoardApiError::BadResponse(_)
        ));
        assert!(matches!(
            into_api_error(Status::unimplemented("no such method")),
            BoardApiError::BadResponse(fault) if std::error::Error::source(&fault).is_some_and(|source| source.to_string().contains("older"))
        ));
    }

    #[test]
    fn reads_how_long_a_question_or_reply_may_be() {
        let reason = ErrorReason::TooLong.as_str_name();
        assert!(matches!(
            into_api_error(with_reason(reason, &[("max", "400")])),
            BoardApiError::TooLong { max: 400 }
        ));
        assert!(matches!(
            into_api_error(with_reason(reason, &[("max", "many")])),
            BoardApiError::BadResponse(_)
        ));
    }

    #[test]
    fn reads_the_unknown_link_from_metadata() {
        let reason = ErrorReason::UnknownLinkedItem.as_str_name();
        assert!(matches!(
            into_api_error(with_reason(reason, &[("item", "missing")])),
            BoardApiError::UnknownLinkedItem(item) if item.as_str() == "missing"
        ));
        assert!(matches!(
            into_api_error(with_reason(reason, &[])),
            BoardApiError::BadResponse(_)
        ));
    }

    #[test]
    fn reads_the_question_and_who_answered_from_metadata() {
        let needs_person = ErrorReason::NeedsPerson.as_str_name();
        assert!(matches!(
            into_api_error(with_reason(needs_person, &[])),
            BoardApiError::NeedsPerson
        ));
        assert!(matches!(
            into_api_error(with_reason(needs_person, &[("question", "x-q1")])),
            BoardApiError::AwaitsAnswer { question } if question.as_str() == "x-q1"
        ));
        let answered = ErrorReason::AlreadyAnswered.as_str_name();
        assert!(matches!(
            into_api_error(with_reason(answered, &[("by", "barn")])),
            BoardApiError::AlreadyAnswered { by } if by.as_str() == "barn"
        ));
        let withdrawn = ErrorReason::QuestionWithdrawn.as_str_name();
        assert!(matches!(
            into_api_error(with_reason(withdrawn, &[("by", "tawny")])),
            BoardApiError::QuestionWithdrawn { by } if by.as_str() == "tawny"
        ));
        let wanted = ErrorReason::ContextAlreadyWanted.as_str_name();
        assert!(matches!(
            into_api_error(with_reason(wanted, &[("by", "barn")])),
            BoardApiError::ContextAlreadyWanted { by } if by.as_str() == "barn"
        ));
        let open = ErrorReason::QuestionOpen.as_str_name();
        assert!(matches!(
            into_api_error(with_reason(open, &[("question", "x-q1")])),
            BoardApiError::QuestionOpen { question } if question.as_str() == "x-q1"
        ));
        for (reason, metadata) in [
            (needs_person, [("question", "")]),
            (answered, [("by", "")]),
            (withdrawn, [("by", "")]),
            (wanted, [("by", "")]),
            (open, [("question", "")]),
        ] {
            assert!(matches!(
                into_api_error(with_reason(reason, &metadata)),
                BoardApiError::BadResponse(_)
            ));
        }
    }

    #[test]
    fn unknown_reasons_are_bad_responses() {
        assert!(matches!(
            into_api_error(with_reason("ERROR_REASON_FROM_THE_FUTURE", &[])),
            BoardApiError::BadResponse(_)
        ));
        assert!(matches!(
            into_api_error(with_reason(ErrorReason::Unspecified.as_str_name(), &[])),
            BoardApiError::BadResponse(_)
        ));
    }

    #[test]
    fn reasons_of_the_other_service_are_bad_responses() {
        assert!(matches!(
            into_api_error(with_reason(
                ErrorReason::ProposalNotFound.as_str_name(),
                &[]
            )),
            BoardApiError::BadResponse(_)
        ));
    }

    #[test]
    fn reads_which_project_bound_work_belongs_to() {
        let reason = ErrorReason::BoundElsewhere.as_str_name();
        assert!(matches!(
            into_api_error(with_reason(reason, &[("item", "song"), ("project", "finch")])),
            BoardApiError::BoundElsewhere { item, project }
                if item.as_str() == "song" && project.as_str() == "finch"
        ));
        assert!(matches!(
            into_api_error(with_reason(reason, &[("item", "song")])),
            BoardApiError::BadResponse(_)
        ));
        assert!(matches!(
            into_api_error(with_reason(reason, &[("project", "finch")])),
            BoardApiError::BadResponse(_)
        ));
    }

    #[test]
    fn reads_what_a_chat_reply_error_names_from_metadata() {
        assert!(matches!(
            into_project_error(with_reason(ErrorReason::Contended.as_str_name(), &[])),
            ProjectApiError::Contended
        ));
        let awaited = ErrorReason::ReplyNotAwaited.as_str_name();
        assert!(matches!(
            into_project_error(with_reason(awaited, &[])),
            ProjectApiError::NotHeld { by: None }
        ));
        assert!(matches!(
            into_project_error(with_reason(awaited, &[("by", "owl")])),
            ProjectApiError::NotHeld { by: Some(by) } if by.as_str() == "owl"
        ));
    }

    #[test]
    fn reads_invalid_fields() {
        let mut details = ErrorDetails::with_error_info(
            ErrorReason::InvalidField.as_str_name(),
            "plumage",
            HashMap::new(),
        );
        details.add_bad_request_violation("plume", "a name cannot be empty");
        let status = Status::with_error_details(Code::InvalidArgument, "x", details);

        assert!(matches!(
            into_api_error(status),
            BoardApiError::InvalidFields(fields) if fields == ["plume"]
        ));
    }

    #[test]
    fn reads_every_brain_error_reason() {
        let read = |reason: ErrorReason, metadata: &[(&str, &str)]| {
            into_brain_error(with_reason(reason.as_str_name(), metadata))
        };
        assert!(matches!(
            into_brain_error(Status::unimplemented("old server")),
            BrainApiError::Unimplemented
        ));
        assert!(matches!(
            into_brain_error(Status::unavailable("down")),
            BrainApiError::Unreachable(_)
        ));
        assert!(matches!(
            read(ErrorReason::BrainUnavailable, &[]),
            BrainApiError::BrainUnavailable
        ));
        assert!(matches!(
            read(ErrorReason::BrainUnreachable, &[]),
            BrainApiError::BrainUnreachable
        ));
        assert!(matches!(
            read(ErrorReason::BrainNoRepo, &[]),
            BrainApiError::NoRepo
        ));
        assert!(matches!(
            read(ErrorReason::BrainEntryNotFound, &[("entry", "tokens")]),
            BrainApiError::NotFound(name) if name.as_str() == "tokens"
        ));
        assert!(matches!(
            read(ErrorReason::BrainBrokenPage, &[("entry", "tokens")]),
            BrainApiError::BrokenPage(name) if name.as_str() == "tokens"
        ));
        assert!(matches!(
            read(
                ErrorReason::BrainEntryTooLong,
                &[("length", "601"), ("max", "600")]
            ),
            BrainApiError::TooLong {
                length: 601,
                max: 600
            }
        ));
        let mut details = ErrorDetails::with_error_info(
            ErrorReason::InvalidField.as_str_name(),
            "plumage",
            HashMap::new(),
        );
        details.add_bad_request_violation("name", "empty");
        assert!(matches!(
            into_brain_error(Status::with_error_details(
                Code::InvalidArgument,
                "bad",
                details
            )),
            BrainApiError::InvalidFields(fields) if fields == ["name"]
        ));
        assert!(matches!(
            read(ErrorReason::ItemDone, &[]),
            BrainApiError::BadResponse(_)
        ));
    }
}
