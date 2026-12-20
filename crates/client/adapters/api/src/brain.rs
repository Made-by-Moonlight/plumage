use plumage_client_app::{BrainApi, BrainApiError};
use plumage_client_domain::{
    BrainEntry, BrainView, BrokenPage, EntryKind, Found, Freshness, How, Match,
};
use plumage_kernel::{CommitId, EntryName, Fault, Line, RepoName, Tag, UnixMillis};
use plumage_protocol::brain::v1 as pb;
use plumage_protocol::errors::v1::ErrorReason;
use tonic::{Code, Status};
use tonic_types::StatusExt;

use crate::GrpcBoardApi;
use crate::wire::{WireError, each, text};

fn entry_name(field: &'static str) -> impl Fn(&str) -> Result<EntryName, WireError> {
    move |raw| EntryName::parse(raw).map_err(|source| WireError::BadName { field, source })
}

fn kind(raw: i32) -> Result<EntryKind, WireError> {
    match pb::EntryKind::try_from(raw) {
        Ok(pb::EntryKind::Decision) => Ok(EntryKind::Decision),
        Ok(pb::EntryKind::Feature) => Ok(EntryKind::Feature),
        Ok(pb::EntryKind::Lesson) => Ok(EntryKind::Lesson),
        Ok(pb::EntryKind::Repo) => Ok(EntryKind::Repo),
        Ok(pb::EntryKind::Unspecified) | Err(_) => Err(WireError::UnknownEntryKind(raw)),
    }
}

fn entry(sent: &pb::Entry) -> Result<BrainEntry, WireError> {
    Ok(BrainEntry {
        name: entry_name("entry.name")(&sent.name)?,
        kind: kind(sent.kind)?,
        text: sent.text.clone(),
        repos: each(&sent.repos, text("entry.repos", RepoName::parse))?,
        paths: each(&sent.paths, text("entry.paths", Line::parse))?,
        tags: each(&sent.tags, |raw| {
            Tag::parse(raw).map_err(|source| WireError::BadName {
                field: "entry.tags",
                source,
            })
        })?,
        links: each(&sent.links, entry_name("entry.links"))?,
        confirmed_at: CommitId::parse(&sent.confirmed_at).map_err(|source| {
            WireError::BadCommit {
                field: "entry.confirmed_at",
                source,
            }
        })?,
        stale: sent.stale,
        over_limit: sent.over_limit,
    })
}

fn broken(sent: &pb::BrokenPage) -> Result<BrokenPage, WireError> {
    Ok(BrokenPage {
        name: entry_name("broken.name")(&sent.name)?,
        problem: sent.problem.clone(),
    })
}

fn freshness(response: &pb::ListBrainResponse) -> Result<Freshness, WireError> {
    match pb::Freshness::try_from(response.freshness) {
        Ok(pb::Freshness::Local) => Ok(Freshness::Local),
        Ok(pb::Freshness::NeverSynced) => Ok(Freshness::NeverSynced),
        Ok(pb::Freshness::Synced) => Ok(Freshness::Synced {
            ago: UnixMillis::new(response.now_ms).since(UnixMillis::new(response.synced_at_ms)),
        }),
        Ok(pb::Freshness::Unspecified) | Err(_) => {
            Err(WireError::UnknownFreshness(response.freshness))
        }
    }
}

pub fn view(response: &pb::ListBrainResponse) -> Result<BrainView, WireError> {
    Ok(BrainView {
        entries: response
            .entries
            .iter()
            .map(entry)
            .collect::<Result<_, _>>()?,
        broken: response
            .broken
            .iter()
            .map(broken)
            .collect::<Result<_, _>>()?,
        freshness: freshness(response)?,
        limit: usize::try_from(response.entry_limit).unwrap_or(usize::MAX),
    })
}

pub fn found(response: &pb::SearchBrainResponse) -> Result<Found, WireError> {
    Ok(Found {
        matches: response
            .hits
            .iter()
            .map(|hit| {
                Ok(Match {
                    name: entry_name("hit.name")(&hit.name)?,
                    how: if hit.exact {
                        How::NamesTheSearch
                    } else {
                        How::Related
                    },
                })
            })
            .collect::<Result<_, WireError>>()?,
        by_meaning: response.by_meaning,
    })
}

fn failed(status: Status) -> BrainApiError {
    let reason = status
        .get_error_details()
        .error_info()
        .map(|info| info.reason.clone());
    if let Some(reason) = reason {
        return match ErrorReason::from_str_name(&reason) {
            Some(ErrorReason::BrainUnavailable) => BrainApiError::Unavailable,
            Some(_) | None => {
                BrainApiError::BadResponse(Fault::new(WireError::OtherReason(reason)))
            }
        };
    }
    match status.code() {
        Code::Unavailable | Code::DeadlineExceeded | Code::Cancelled | Code::Unknown => {
            BrainApiError::Unreachable(Fault::new(status))
        }
        Code::Unimplemented => BrainApiError::NotServed,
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
        | Code::Unauthenticated => BrainApiError::BadResponse(Fault::new(status)),
    }
}

fn unreadable(error: WireError) -> BrainApiError {
    BrainApiError::BadResponse(Fault::new(error))
}

impl BrainApi for GrpcBoardApi {
    async fn brain(&self) -> Result<BrainView, BrainApiError> {
        let response = self
            .brain
            .clone()
            .list_brain(pb::ListBrainRequest {})
            .await
            .map_err(failed)?
            .into_inner();
        view(&response).map_err(unreadable)
    }

    async fn search(&self, query: &str, limit: usize) -> Result<Found, BrainApiError> {
        let response = self
            .brain
            .clone()
            .search_brain(pb::SearchBrainRequest {
                query: query.to_owned(),
                limit: u32::try_from(limit).unwrap_or(u32::MAX),
            })
            .await
            .map_err(failed)?
            .into_inner();
        found(&response).map_err(unreadable)
    }
}
