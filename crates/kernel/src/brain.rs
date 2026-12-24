use crate::{
    CommitId, Decision, EntryName, ItemName, Line, Prose, RepoName, Tag, ThreadId, ThreadKind,
    Title, UnixMillis,
};

/// What kind of lasting knowledge a brain entry holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Decision,
    Feature,
    Lesson,
    Repo,
}

/// The content of a brain entry to write or update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryDraft {
    pub kind: EntryKind,
    pub text: Prose,
    pub repos: Vec<RepoName>,
    pub paths: Vec<Line>,
    pub tags: Vec<Tag>,
    pub links: Vec<Line>,
    pub confirmed_by: Option<CommitId>,
}

/// One page of the brain, with its name and current state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainEntry {
    pub name: EntryName,
    pub kind: EntryKind,
    pub text: Prose,
    pub repos: Vec<RepoName>,
    pub paths: Vec<Line>,
    pub tags: Vec<Tag>,
    pub links: Vec<Line>,
    pub confirmed_by: Option<CommitId>,
    pub stale: bool,
    pub over_limit: bool,
    pub retired: bool,
}

/// How current the local copy of a brain is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrainFreshness {
    /// There is no remote: the copy is the brain.
    Local,
    /// The remote was last reached at this time.
    Synced(UnixMillis),
    /// The remote has not been reached since the copy was made, or not yet.
    NeverSynced,
}

/// A scalar field of a brain entry that two concurrent edits disagreed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BrainField {
    Kind,
    Text,
    ConfirmedBy,
}

/// Fields two concurrent edits of one brain entry changed differently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrainOverlap {
    pub name: EntryName,
    pub fields: Vec<BrainField>,
}

/// A decision recorded in a design thread, with the thread it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadDecision {
    pub thread: ThreadId,
    pub thread_title: Title,
    pub thread_kind: ThreadKind,
    pub decision: Decision,
}

/// Where a board item sent from a design thread stands now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeatureItemState {
    Open,
    Waiting,
    InProgress,
    Done,
    Withdrawn,
}

/// One item a feature thread sent to the board, with its current state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureItem {
    pub name: ItemName,
    pub title: Title,
    pub state: FeatureItemState,
}

/// A feature thread, what it decided, and where its board items stand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeatureSummary {
    pub thread: ThreadId,
    pub title: Title,
    pub tags: Vec<Tag>,
    pub closed: bool,
    pub decisions: Vec<Decision>,
    pub items: Vec<FeatureItem>,
}
