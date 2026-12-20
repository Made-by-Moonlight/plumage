use std::future::Future;

use plumage_client_domain::{BrainView, Found, How, Match};
use plumage_kernel::{
    BrainEntry, BrainFreshness, BrainOverlap, CommitId, EntryDraft, EntryName, Fault,
    FeatureSummary, ItemName, Line, PlumeName, RepoName, Tag, ThreadDecision,
};

/// Who a brain write is on behalf of, kept in git commit messages when the brain is a git repo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainAuthor {
    pub plume: PlumeName,
    pub item: ItemName,
    pub model: Line,
}

/// What a brief or designer asks the brain to match against.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrainBriefQuery {
    pub repos: Vec<RepoName>,
    pub paths: Vec<Line>,
    pub tags: Vec<Tag>,
    pub text: String,
    pub limit: usize,
}

/// One brain entry matched for an item's brief, noting whether it overlaps the item's paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchedBrainEntry {
    pub entry: BrainEntry,
    pub touches_paths: bool,
}

/// Matching brain entries for a work item's brief, with how current the local copy is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefBrain {
    pub entries: Vec<MatchedBrainEntry>,
    pub freshness: BrainFreshness,
}

impl Default for BriefBrain {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            freshness: BrainFreshness::Local,
        }
    }
}

/// One search hit returned by `recall`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainSearchHit {
    pub entry: BrainEntry,
    pub exact: bool,
}

/// Search hits from the brain, with how current the local copy is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainSearch {
    pub hits: Vec<BrainSearchHit>,
    pub freshness: BrainFreshness,
    /// False when only keywords and exact matches ranked the hits, because the embedding model
    /// could not be used.
    pub by_meaning: bool,
}

/// Everything a designer gets from the brain and across design threads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignerBrain {
    pub decisions: Vec<ThreadDecision>,
    pub features: Vec<FeatureSummary>,
    pub entries: Vec<BrainEntry>,
    pub freshness: BrainFreshness,
}

impl Default for DesignerBrain {
    fn default() -> Self {
        Self {
            decisions: Vec::new(),
            features: Vec::new(),
            entries: Vec::new(),
            freshness: BrainFreshness::Local,
        }
    }
}

/// What adding, updating, confirming or retiring a brain entry left in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainWriteOutcome {
    pub entry: BrainEntry,
    pub overlap: Option<BrainOverlap>,
    pub conflict_noted: bool,
}

/// Every answer the brain part of the server can give, named by its `ErrorReason`.
#[derive(Debug, thiserror::Error)]
pub enum BrainApiError {
    #[error(
        "the entry is {length} characters and the limit is {max}; split it into smaller entries \
         that link to each other"
    )]
    TooLong { length: usize, max: usize },
    #[error("an entry needs at least one repo")]
    NoRepo,
    #[error("there is no brain entry named {0}")]
    NotFound(EntryName),
    #[error("the brain entry {0} is broken on disk and cannot be updated automatically")]
    BrokenPage(EntryName),
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("the brain's remote cannot be reached")]
    BrainUnreachable,
    #[error("the server cannot reach its brain")]
    BrainUnavailable,
    #[error("the server is older than the brain service")]
    Unimplemented,
    #[error("could not reach the server")]
    Unreachable(#[source] Fault),
    #[error("the server answered in a way this client does not understand")]
    BadResponse(#[source] Fault),
}

/// The brain service on the server. Implemented over gRPC in `client/adapters/api`.
pub trait BrainApi: Send + Sync {
    /// Every page of the server's local copy of the brain, with the pages that will not read.
    fn list_brain(&self) -> impl Future<Output = Result<BrainView, BrainApiError>> + Send;

    fn search_brain(
        &self,
        query: &str,
        limit: usize,
    ) -> impl Future<Output = Result<BrainSearch, BrainApiError>> + Send;

    fn brief_brain(
        &self,
        query: &BrainBriefQuery,
    ) -> impl Future<Output = Result<BriefBrain, BrainApiError>> + Send;

    fn designer_brain(
        &self,
        query: &BrainBriefQuery,
    ) -> impl Future<Output = Result<DesignerBrain, BrainApiError>> + Send;

    fn write_entry(
        &self,
        name: &EntryName,
        draft: &EntryDraft,
        base: Option<&BrainEntry>,
        author: &BrainAuthor,
    ) -> impl Future<Output = Result<BrainWriteOutcome, BrainApiError>> + Send;

    fn confirm_entry(
        &self,
        name: &EntryName,
        commit: &CommitId,
        author: &BrainAuthor,
    ) -> impl Future<Output = Result<BrainWriteOutcome, BrainApiError>> + Send;

    fn retire_entry(
        &self,
        name: &EntryName,
        commit: &CommitId,
        author: &BrainAuthor,
    ) -> impl Future<Output = Result<BrainWriteOutcome, BrainApiError>> + Send;
}

/// The most entries a search on the brain screen brings back.
pub const MOST_FOUND: usize = 200;

/// Loading the brain failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadBrainError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("this server keeps no brain")]
    NoBrain,
    #[error("the server cannot reach its brain")]
    BrainUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Searching the brain failed.
#[derive(Debug, thiserror::Error)]
pub enum SearchEntriesError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("this server keeps no brain")]
    NoBrain,
    #[error("the server cannot reach its brain")]
    BrainUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// What a person does with the brain: read it and search it.
pub struct BrainActions<'a, A> {
    pub api: &'a A,
}

impl<A: BrainApi> BrainActions<'_, A> {
    pub async fn load(&self) -> Result<BrainView, LoadBrainError> {
        self.api.list_brain().await.map_err(|error| match error {
            BrainApiError::Unreachable(fault) => LoadBrainError::ServerUnreachable(fault),
            BrainApiError::Unimplemented => LoadBrainError::NoBrain,
            BrainApiError::BrainUnavailable => LoadBrainError::BrainUnavailable,
            BrainApiError::BadResponse(fault) => LoadBrainError::ServerMisbehaved(Some(fault)),
            BrainApiError::TooLong { .. }
            | BrainApiError::NoRepo
            | BrainApiError::NotFound(_)
            | BrainApiError::BrokenPage(_)
            | BrainApiError::InvalidFields(_)
            | BrainApiError::BrainUnreachable => LoadBrainError::ServerMisbehaved(None),
        })
    }

    /// What the words find, or `None` for words that are blank, which find nothing in particular.
    pub async fn search(&self, query: &str) -> Result<Option<Found>, SearchEntriesError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(None);
        }
        let found =
            self.api
                .search_brain(query, MOST_FOUND)
                .await
                .map_err(|error| match error {
                    BrainApiError::Unreachable(fault) => {
                        SearchEntriesError::ServerUnreachable(fault)
                    }
                    BrainApiError::Unimplemented => SearchEntriesError::NoBrain,
                    BrainApiError::BrainUnavailable => SearchEntriesError::BrainUnavailable,
                    BrainApiError::BadResponse(fault) => {
                        SearchEntriesError::ServerMisbehaved(Some(fault))
                    }
                    BrainApiError::TooLong { .. }
                    | BrainApiError::NoRepo
                    | BrainApiError::NotFound(_)
                    | BrainApiError::BrokenPage(_)
                    | BrainApiError::InvalidFields(_)
                    | BrainApiError::BrainUnreachable => SearchEntriesError::ServerMisbehaved(None),
                })?;
        Ok(Some(Found {
            matches: found
                .hits
                .into_iter()
                .map(|hit| Match {
                    name: hit.entry.name,
                    how: if hit.exact {
                        How::NamesTheSearch
                    } else {
                        How::Related
                    },
                })
                .collect(),
            by_meaning: found.by_meaning,
        }))
    }
}
