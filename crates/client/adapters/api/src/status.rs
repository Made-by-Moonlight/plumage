use plumage_client_app::BoardApiError;
use plumage_kernel::Fault;
use plumage_protocol::errors::v1::ErrorReason;
use tonic::{Code, Status};
use tonic_types::{ErrorInfo, StatusExt};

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

pub fn into_api_error(status: Status) -> BoardApiError {
    let details = status.get_error_details();
    let Some(info) = details.error_info() else {
        return match status.code() {
            Code::Unavailable | Code::DeadlineExceeded | Code::Cancelled | Code::Unknown => {
                BoardApiError::Unreachable(Fault::new(status))
            }
            Code::Ok
            | Code::InvalidArgument
            | Code::NotFound
            | Code::AlreadyExists
            | Code::PermissionDenied
            | Code::ResourceExhausted
            | Code::FailedPrecondition
            | Code::Aborted
            | Code::OutOfRange
            | Code::Unimplemented
            | Code::Internal
            | Code::DataLoss
            | Code::Unauthenticated => bad(WireError::NoReason),
        };
    };
    let Some(reason) = ErrorReason::from_str_name(&info.reason) else {
        return bad(WireError::UnknownReason(info.reason.clone()));
    };
    match reason {
        ErrorReason::Unspecified => bad(WireError::NoReason),
        ErrorReason::InvalidField => BoardApiError::InvalidFields(
            details
                .bad_request()
                .map(|request| {
                    request
                        .field_violations
                        .iter()
                        .map(|violation| violation.field.clone())
                        .collect()
                })
                .unwrap_or_default(),
        ),
        ErrorReason::ItemNotFound => BoardApiError::NotFound,
        ErrorReason::ItemAlreadyExists => BoardApiError::AlreadyExists,
        ErrorReason::UnknownVerifiedItem => BoardApiError::UnknownVerifiedItem,
        ErrorReason::VerifiesAVerification => BoardApiError::VerifiesAVerification,
        ErrorReason::MissingOutcome => BoardApiError::MissingOutcome,
        ErrorReason::UnknownLinkedItem => {
            let item = info.metadata.get("item").map_or("", String::as_str);
            match wire::name("item", item) {
                Ok(item) => BoardApiError::UnknownLinkedItem(item),
                Err(error) => bad(error),
            }
        }
        ErrorReason::ClaimedByOther => {
            let holder = info.metadata.get("plume").map_or("", String::as_str);
            match wire::plume("plume", holder) {
                Ok(by) => BoardApiError::ClaimedByOther { by },
                Err(error) => bad(error),
            }
        }
        ErrorReason::ItemDone => BoardApiError::ItemDone,
        ErrorReason::OwnWork => BoardApiError::OwnWork,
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
        ErrorReason::ChecksOnVerification => BoardApiError::ChecksOnVerification,
        ErrorReason::NotSubmitted => BoardApiError::NotSubmitted,
        ErrorReason::ChecksDiffer => BoardApiError::ChecksDiffer,
        ErrorReason::NotClaimed => BoardApiError::NotClaimed,
        ErrorReason::LeaseExpired => BoardApiError::LeaseExpired,
        ErrorReason::Contended => BoardApiError::Contended,
        ErrorReason::BoardUnavailable => BoardApiError::BoardUnavailable,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use plumage_client_app::BoardApiError;
    use plumage_protocol::errors::v1::ErrorReason;
    use tonic::{Code, Status};
    use tonic_types::{ErrorDetails, StatusExt};

    use super::into_api_error;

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
}
