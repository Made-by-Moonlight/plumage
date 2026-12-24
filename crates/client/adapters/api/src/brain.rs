use plumage_client_app::{
    BrainApi, BrainApiError, BrainAuthor, BrainBriefQuery, BrainSearch, BrainSearchHit,
    BrainWriteOutcome, BriefBrain, DesignerBrain, MatchedBrainEntry,
};
use plumage_client_domain::{
    BrainEntry as ViewEntry, BrainView, BrokenPage, Freshness as ViewFreshness,
};
use plumage_kernel::{
    BrainEntry, BrainField, BrainFreshness, BrainOverlap, CommitId, EntryDraft, EntryKind,
    EntryName, Fault, FeatureItem, FeatureItemState, FeatureSummary, Line, RepoName, Tag,
    ThreadDecision, ThreadId, ThreadKind, Title, UnixMillis,
};
use plumage_protocol::brain::v1 as pb;
use plumage_protocol::design::v1 as design_pb;

use crate::GrpcBoardApi;
use crate::status::into_brain_error;
use crate::wire::{self, WireError};

fn unreadable(error: WireError) -> BrainApiError {
    BrainApiError::BadResponse(Fault::new(error))
}

fn entry_kind_req(kind: EntryKind) -> pb::EntryKind {
    match kind {
        EntryKind::Decision => pb::EntryKind::Decision,
        EntryKind::Feature => pb::EntryKind::Feature,
        EntryKind::Lesson => pb::EntryKind::Lesson,
        EntryKind::Repo => pb::EntryKind::Repo,
    }
}

fn parse_entry_kind(raw: i32) -> Result<EntryKind, WireError> {
    match pb::EntryKind::try_from(raw) {
        Ok(pb::EntryKind::Decision) => Ok(EntryKind::Decision),
        Ok(pb::EntryKind::Feature) => Ok(EntryKind::Feature),
        Ok(pb::EntryKind::Lesson) => Ok(EntryKind::Lesson),
        Ok(pb::EntryKind::Repo) => Ok(EntryKind::Repo),
        Ok(pb::EntryKind::Unspecified) | Err(_) => Err(WireError::UnknownEntryKind(raw)),
    }
}

fn parse_freshness(raw: Option<pb::BrainFreshness>) -> Result<BrainFreshness, WireError> {
    let Some(raw) = raw else {
        return Ok(BrainFreshness::Local);
    };
    match pb::BrainFreshnessKind::try_from(raw.kind) {
        Ok(pb::BrainFreshnessKind::Local) => Ok(BrainFreshness::Local),
        Ok(pb::BrainFreshnessKind::Synced) => {
            Ok(BrainFreshness::Synced(UnixMillis::new(raw.synced_at_ms)))
        }
        Ok(pb::BrainFreshnessKind::NeverSynced) => Ok(BrainFreshness::NeverSynced),
        Ok(pb::BrainFreshnessKind::Unspecified) | Err(_) => {
            Err(WireError::UnknownFreshness(raw.kind))
        }
    }
}

fn parse_entry(raw: &pb::BrainEntry) -> Result<BrainEntry, WireError> {
    Ok(BrainEntry {
        name: wire::entry_name("name", &raw.name)?,
        kind: parse_entry_kind(raw.kind)?,
        text: wire::prose("text", &raw.text)?,
        repos: raw
            .repos
            .iter()
            .map(|r| wire::repo("repos", r))
            .collect::<Result<_, _>>()?,
        paths: raw
            .paths
            .iter()
            .map(|p| wire::line("paths", p))
            .collect::<Result<_, _>>()?,
        tags: raw
            .tags
            .iter()
            .map(|t| wire::tag("tags", t))
            .collect::<Result<_, _>>()?,
        links: raw
            .links
            .iter()
            .map(|l| wire::line("links", l))
            .collect::<Result<_, _>>()?,
        confirmed_by: match raw.confirmed_by.as_str() {
            "" => None,
            sent => Some(wire::commit_id("confirmed_by", sent)?),
        },
        stale: raw.stale,
        over_limit: raw.over_limit,
        retired: raw.retired,
    })
}

fn entry_req(entry: &BrainEntry) -> pb::BrainEntry {
    pb::BrainEntry {
        name: entry.name.to_string(),
        kind: entry_kind_req(entry.kind).into(),
        text: entry.text.to_string(),
        repos: entry.repos.iter().map(RepoName::to_string).collect(),
        paths: entry.paths.iter().map(Line::to_string).collect(),
        tags: entry.tags.iter().map(Tag::to_string).collect(),
        links: entry.links.iter().map(Line::to_string).collect(),
        confirmed_by: entry
            .confirmed_by
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
        stale: entry.stale,
        over_limit: entry.over_limit,
        retired: entry.retired,
    }
}

fn draft_req(draft: &EntryDraft) -> pb::EntryDraft {
    pb::EntryDraft {
        kind: entry_kind_req(draft.kind).into(),
        text: draft.text.to_string(),
        repos: draft.repos.iter().map(RepoName::to_string).collect(),
        paths: draft.paths.iter().map(Line::to_string).collect(),
        tags: draft.tags.iter().map(Tag::to_string).collect(),
        links: draft.links.iter().map(Line::to_string).collect(),
        confirmed_by: draft
            .confirmed_by
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
    }
}

fn author_req(author: &BrainAuthor) -> pb::BrainAuthor {
    pb::BrainAuthor {
        plume: author.plume.to_string(),
        item: author.item.to_string(),
        model: author.model.to_string(),
    }
}

fn parse_overlap(raw: pb::BrainOverlap) -> Result<BrainOverlap, WireError> {
    let fields = raw
        .fields
        .into_iter()
        .map(|raw| match pb::BrainField::try_from(raw) {
            Ok(pb::BrainField::Kind) => Ok(BrainField::Kind),
            Ok(pb::BrainField::Text) => Ok(BrainField::Text),
            Ok(pb::BrainField::ConfirmedBy) => Ok(BrainField::ConfirmedBy),
            Ok(pb::BrainField::Unspecified) | Err(_) => Err(WireError::UnknownBrainField(raw)),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(BrainOverlap {
        name: wire::entry_name("overlap.name", &raw.name)?,
        fields,
    })
}

fn parse_outcome(
    entry: Option<&pb::BrainEntry>,
    overlap: Option<pb::BrainOverlap>,
    conflict_noted: bool,
) -> Result<BrainWriteOutcome, WireError> {
    let entry = entry.ok_or(WireError::MissingBrainEntry)?;
    Ok(BrainWriteOutcome {
        entry: parse_entry(entry)?,
        overlap: overlap.map(parse_overlap).transpose()?,
        conflict_noted,
    })
}

fn parse_thread_kind(raw: i32) -> Result<ThreadKind, WireError> {
    match design_pb::ThreadKind::try_from(raw) {
        Ok(design_pb::ThreadKind::Unspecified) => Ok(ThreadKind::Feature),
        Ok(design_pb::ThreadKind::BigPicture) => Ok(ThreadKind::BigPicture),
        Err(_) => Err(WireError::UnknownThreadKind(raw)),
    }
}

pub fn parse_feature_item_state(raw: i32) -> Result<FeatureItemState, WireError> {
    match pb::FeatureItemState::try_from(raw) {
        Ok(pb::FeatureItemState::Open) => Ok(FeatureItemState::Open),
        Ok(pb::FeatureItemState::Waiting) => Ok(FeatureItemState::Waiting),
        Ok(pb::FeatureItemState::InProgress) => Ok(FeatureItemState::InProgress),
        Ok(pb::FeatureItemState::Done) => Ok(FeatureItemState::Done),
        Ok(pb::FeatureItemState::Withdrawn) => Ok(FeatureItemState::Withdrawn),
        Ok(pb::FeatureItemState::Unspecified) | Err(_) => {
            Err(WireError::UnknownFeatureItemState(raw))
        }
    }
}

fn parse_thread_decision(raw: &pb::ThreadDecision) -> Result<ThreadDecision, WireError> {
    let thread = ThreadId::parse(&raw.thread).map_err(|source| WireError::BadName {
        field: "thread",
        source,
    })?;
    let thread_title = Title::parse(&raw.thread_title).map_err(WireError::BadTitle)?;
    let decision = wire::required_decision(raw.decision.as_ref())?;
    Ok(ThreadDecision {
        thread,
        thread_title,
        thread_kind: parse_thread_kind(raw.thread_kind)?,
        decision,
    })
}

fn parse_feature_summary(raw: pb::FeatureSummary) -> Result<FeatureSummary, WireError> {
    let thread = ThreadId::parse(&raw.thread).map_err(|source| WireError::BadName {
        field: "thread",
        source,
    })?;
    let title = Title::parse(&raw.title).map_err(WireError::BadTitle)?;
    let tags = raw
        .tags
        .iter()
        .map(|t| wire::tag("tags", t))
        .collect::<Result<_, _>>()?;
    let decisions = raw
        .decisions
        .iter()
        .map(|d| wire::required_decision(Some(d)))
        .collect::<Result<_, _>>()?;
    let items = raw
        .items
        .into_iter()
        .map(|item| {
            Ok(FeatureItem {
                name: wire::name("items.name", &item.name)?,
                title: Title::parse(&item.title).map_err(WireError::BadTitle)?,
                state: parse_feature_item_state(item.state)?,
            })
        })
        .collect::<Result<_, WireError>>()?;
    Ok(FeatureSummary {
        thread,
        title,
        tags,
        closed: raw.closed,
        decisions,
        items,
    })
}

fn limit_u32(limit: usize) -> u32 {
    u32::try_from(limit).unwrap_or(u32::MAX)
}

fn view_entry(raw: &pb::BrainEntry) -> Result<ViewEntry, WireError> {
    ViewEntry::of(&parse_entry(raw)?).map_err(|source| WireError::BadName {
        field: "links",
        source,
    })
}

fn view_freshness(response: &pb::ListBrainResponse) -> Result<ViewFreshness, WireError> {
    Ok(match parse_freshness(response.freshness)? {
        BrainFreshness::Local => ViewFreshness::Local,
        BrainFreshness::NeverSynced => ViewFreshness::NeverSynced,
        BrainFreshness::Synced(at) => ViewFreshness::Synced {
            ago: UnixMillis::new(response.now_ms).since(at),
        },
    })
}

fn view(response: &pb::ListBrainResponse) -> Result<BrainView, WireError> {
    Ok(BrainView {
        entries: response
            .entries
            .iter()
            .map(view_entry)
            .collect::<Result<_, _>>()?,
        broken: response
            .broken
            .iter()
            .map(|page| {
                Ok(BrokenPage {
                    name: wire::entry_name("broken.name", &page.name)?,
                    problem: page.problem.clone(),
                })
            })
            .collect::<Result<_, WireError>>()?,
        freshness: view_freshness(response)?,
        limit: usize::try_from(response.entry_limit).unwrap_or(usize::MAX),
    })
}

impl BrainApi for GrpcBoardApi {
    async fn list_brain(&self) -> Result<BrainView, BrainApiError> {
        let response = self
            .brain
            .clone()
            .list_brain(pb::ListBrainRequest {})
            .await
            .map_err(into_brain_error)?
            .into_inner();
        view(&response).map_err(unreadable)
    }

    async fn search_brain(&self, query: &str, limit: usize) -> Result<BrainSearch, BrainApiError> {
        let response = self
            .brain
            .clone()
            .search_brain(pb::SearchBrainRequest {
                query: query.to_owned(),
                limit: limit_u32(limit),
            })
            .await
            .map_err(into_brain_error)?
            .into_inner();
        let hits = response
            .hits
            .into_iter()
            .map(|hit| {
                let entry = hit.entry.as_ref().ok_or(WireError::MissingBrainEntry)?;
                Ok(BrainSearchHit {
                    entry: parse_entry(entry)?,
                    exact: hit.exact,
                })
            })
            .collect::<Result<Vec<_>, WireError>>()
            .map_err(unreadable)?;
        Ok(BrainSearch {
            hits,
            freshness: parse_freshness(response.freshness).map_err(unreadable)?,
            by_meaning: response.by_meaning,
        })
    }

    async fn brief_brain(&self, query: &BrainBriefQuery) -> Result<BriefBrain, BrainApiError> {
        let response = self
            .brain
            .clone()
            .brief_brain(pb::BriefBrainRequest {
                repos: query.repos.iter().map(RepoName::to_string).collect(),
                paths: query.paths.iter().map(Line::to_string).collect(),
                tags: query.tags.iter().map(Tag::to_string).collect(),
                text: query.text.clone(),
                limit: limit_u32(query.limit),
            })
            .await
            .map_err(into_brain_error)?
            .into_inner();
        let entries = response
            .entries
            .into_iter()
            .map(|matched| {
                let entry = matched.entry.as_ref().ok_or(WireError::MissingBrainEntry)?;
                Ok(MatchedBrainEntry {
                    entry: parse_entry(entry)?,
                    touches_paths: matched.touches_paths,
                })
            })
            .collect::<Result<Vec<_>, WireError>>()
            .map_err(unreadable)?;
        Ok(BriefBrain {
            entries,
            freshness: parse_freshness(response.freshness).map_err(unreadable)?,
        })
    }

    async fn designer_brain(
        &self,
        query: &BrainBriefQuery,
    ) -> Result<DesignerBrain, BrainApiError> {
        let response = self
            .brain
            .clone()
            .designer_context(pb::DesignerContextRequest {
                repos: query.repos.iter().map(RepoName::to_string).collect(),
                paths: query.paths.iter().map(Line::to_string).collect(),
                tags: query.tags.iter().map(Tag::to_string).collect(),
                text: query.text.clone(),
                lesson_limit: limit_u32(query.limit),
            })
            .await
            .map_err(into_brain_error)?
            .into_inner();
        let decisions = response
            .decisions
            .iter()
            .map(parse_thread_decision)
            .collect::<Result<Vec<_>, WireError>>()
            .map_err(unreadable)?;
        let features = response
            .features
            .into_iter()
            .map(parse_feature_summary)
            .collect::<Result<Vec<_>, WireError>>()
            .map_err(unreadable)?;
        let entries = response
            .entries
            .iter()
            .map(parse_entry)
            .collect::<Result<Vec<_>, WireError>>()
            .map_err(unreadable)?;
        Ok(DesignerBrain {
            decisions,
            features,
            entries,
            freshness: parse_freshness(response.freshness).map_err(unreadable)?,
        })
    }

    async fn write_entry(
        &self,
        name: &EntryName,
        draft: &EntryDraft,
        base: Option<&BrainEntry>,
        author: &BrainAuthor,
    ) -> Result<BrainWriteOutcome, BrainApiError> {
        let response = self
            .brain
            .clone()
            .write_entry(pb::WriteEntryRequest {
                name: name.to_string(),
                draft: Some(draft_req(draft)),
                base: base.map(entry_req),
                author: Some(author_req(author)),
            })
            .await
            .map_err(into_brain_error)?
            .into_inner();
        parse_outcome(
            response.entry.as_ref(),
            response.overlap,
            response.conflict_noted,
        )
        .map_err(unreadable)
    }

    async fn confirm_entry(
        &self,
        name: &EntryName,
        commit: &CommitId,
        author: &BrainAuthor,
    ) -> Result<BrainWriteOutcome, BrainApiError> {
        let response = self
            .brain
            .clone()
            .confirm_entry(pb::ConfirmEntryRequest {
                name: name.to_string(),
                confirmed_by: commit.to_string(),
                author: Some(author_req(author)),
            })
            .await
            .map_err(into_brain_error)?
            .into_inner();
        parse_outcome(
            response.entry.as_ref(),
            response.overlap,
            response.conflict_noted,
        )
        .map_err(unreadable)
    }

    async fn retire_entry(
        &self,
        name: &EntryName,
        commit: &CommitId,
        author: &BrainAuthor,
    ) -> Result<BrainWriteOutcome, BrainApiError> {
        let response = self
            .brain
            .clone()
            .retire_entry(pb::RetireEntryRequest {
                name: name.to_string(),
                confirmed_by: commit.to_string(),
                author: Some(author_req(author)),
            })
            .await
            .map_err(into_brain_error)?
            .into_inner();
        parse_outcome(
            response.entry.as_ref(),
            response.overlap,
            response.conflict_noted,
        )
        .map_err(unreadable)
    }
}
