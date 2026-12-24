use std::future::Future;

use plumage_backend_domain::{
    DesignUsage, Item, ModelPrice, Noted, ProgressEntry, Question, SessionUsage, StatusReport,
    WorkResult,
};
use plumage_kernel::ItemEdit;
use plumage_kernel::{
    Awaited, ChatMessage, ChatProposal, Decision, DesignerSeen, Fault, Handled, IssueRef, ItemName,
    PlumeName, PlumePresence, Project, ProjectId, ProposalId, QuestionId, RepoName, SentItem,
    Thread, ThreadId, UnixMillis, Work, WorkId, WorkIdeas,
};

/// The time now. Comes in through a port so tests and simulations control it.
pub trait Clock: Send + Sync {
    fn now(&self) -> UnixMillis;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedIssue {
    pub title: String,
    pub body: String,
    pub state: String,
}

#[derive(Debug, thiserror::Error)]
pub enum TrackerError {
    #[error("issue was not found")]
    NotFound,
    #[error("issue is not accessible")]
    NoAccess,
    #[error("tracker is unavailable")]
    Unavailable,
}

pub trait Tracker: Send + Sync {
    fn read(
        &self,
        issue: &IssueRef,
    ) -> impl Future<Output = Result<TrackedIssue, TrackerError>> + Send;
}

/// A counter the store bumps on every write, so two writers can't both win a race.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(pub u64);

impl Revision {
    pub const FIRST: Revision = Revision(1);

    #[must_use]
    pub fn next(self) -> Revision {
        Revision(self.0.saturating_add(1))
    }
}

/// An item as the store holds it, with the revision an update must name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub item: Item,
    pub revision: Revision,
}

/// An item with everything plumes have recorded about it since it was added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detail {
    pub item: Item,
    /// Oldest first.
    pub progress: Vec<ProgressEntry>,
    /// The last thing the holder said about how it is going, which is not in the progress log.
    pub status: Option<StatusReport>,
    /// The last thing the roost running the holder said it saw, kept apart from `status` so
    /// neither takes the other's place.
    pub observed: Option<StatusReport>,
    pub result: Option<WorkResult>,
    /// Oldest first. Only the last one may be open.
    pub questions: Vec<Question>,
    /// What people changed in it, oldest first.
    pub edits: Vec<ItemEdit>,
}

/// One of the writes [`ItemStore::apply`] makes together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub item: Item,
    /// The revision the item must still be at, or `None` for a new item, whose name must be free.
    pub expected: Option<Revision>,
    /// Goes at the end of the item's progress log. Nothing changes or removes an entry.
    pub progress: Option<ProgressEntry>,
    /// Takes the place of the item's status.
    pub status: Option<StatusReport>,
    /// Takes the place of what the roost last saw of the item.
    pub observed: Option<StatusReport>,
    /// Takes the place of the item's result.
    pub result: Option<WorkResult>,
    /// Takes the place of the item's question with this id, or is a new one. Turns are only ever
    /// added to a question.
    pub question: Option<Question>,
    /// Goes at the end of the item's edits. Nothing changes or removes an edit.
    pub edit: Option<ItemEdit>,
}

impl Change {
    pub fn to(item: Item, expected: Option<Revision>) -> Self {
        Self {
            item,
            expected,
            progress: None,
            status: None,
            observed: None,
            result: None,
            question: None,
            edit: None,
        }
    }
}

pub(crate) trait Recorded {
    fn change(&self, read_at: Revision) -> Change;
}

impl Recorded for Noted {
    fn change(&self, read_at: Revision) -> Change {
        Change {
            progress: Some(self.entry.clone()),
            question: Some(self.question.clone()),
            ..Change::to(self.item.clone(), Some(read_at))
        }
    }
}

/// When a roost last asked for work in a repo, which tells whether any roost has that repo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkAsked {
    pub repo: RepoName,
    pub at: UnixMillis,
}

#[derive(Debug, thiserror::Error)]
pub enum ItemStoreError {
    #[error("the item store is unavailable")]
    Unavailable(#[source] Fault),
}

#[derive(Debug, thiserror::Error)]
pub enum InsertError {
    #[error("an item with this name exists")]
    AlreadyExists,
    #[error("the item store is unavailable")]
    Unavailable(#[source] Fault),
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    /// Someone else wrote the item since it was read, it is gone, or the name of a new one is taken.
    #[error("the item changed since it was read")]
    Stale,
    #[error("the item store is unavailable")]
    Unavailable(#[source] Fault),
}

#[derive(Debug, thiserror::Error)]
pub enum TakeError {
    /// The plume holds a live claim, on this item or another.
    #[error("the plume already holds an item")]
    AlreadyHolding,
    /// Someone else wrote the item since it was read, or it is gone.
    #[error("the item changed since it was read")]
    Stale,
    #[error("the item store is unavailable")]
    Unavailable(#[source] Fault),
}

/// Where board items live. Every adapter must pass `plumage_backend_testing::item_store_contract`.
pub trait ItemStore: Send + Sync {
    fn get(
        &self,
        name: &ItemName,
    ) -> impl Future<Output = Result<Option<Stored>, ItemStoreError>> + Send;

    /// One item with its progress log, result and questions, which `get` and `list` leave out.
    fn detail(
        &self,
        name: &ItemName,
    ) -> impl Future<Output = Result<Option<Detail>, ItemStoreError>> + Send;

    /// Every item, ordered by name.
    fn list(&self) -> impl Future<Output = Result<Vec<Stored>, ItemStoreError>> + Send;

    fn question(
        &self,
        id: &QuestionId,
    ) -> impl Future<Output = Result<Option<Question>, ItemStoreError>> + Send;

    /// Every open question, oldest first, and then the ones settled last, newest first and at
    /// most this many.
    fn questions(
        &self,
        most_settled: usize,
    ) -> impl Future<Output = Result<Vec<Question>, ItemStoreError>> + Send;

    /// Stores a new item at [`Revision::FIRST`].
    fn insert(&self, item: &Item) -> impl Future<Output = Result<(), InsertError>> + Send;

    /// Replaces the item only if it is still at `expected`, and moves it to the next revision.
    fn update(
        &self,
        item: &Item,
        expected: Revision,
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;

    /// Does what `update` does, but only if `plume` holds no claim that is live at `now`.
    ///
    /// The check and the write are one step, so two calls for one plume, on any two items, cannot
    /// both succeed.
    fn take(
        &self,
        item: &Item,
        plume: &PlumeName,
        now: UnixMillis,
        expected: Revision,
    ) -> impl Future<Output = Result<(), TakeError>> + Send;

    /// Makes every change, or none of them if any cannot be made. One call is one transaction, so
    /// nobody ever sees some of the changes without the others. An item is read with its
    /// open question, if it has one, and as waiting exactly while that awaits a person.
    fn apply(&self, changes: &[Change]) -> impl Future<Output = Result<(), UpdateError>> + Send;

    /// Deletes every item with everything recorded about it, or none of them if any is no longer
    /// at its revision.
    fn delete(
        &self,
        items: &[(ItemName, Revision)],
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;

    /// Notes that a roost asked for work in each of these repos at `at`, in the place of what was
    /// noted of them before. Other repos are left as they were.
    fn asked_for_work(
        &self,
        asked: &[WorkAsked],
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// When work was last asked for in each repo ever noted, ordered by repo.
    fn work_asked(&self) -> impl Future<Output = Result<Vec<WorkAsked>, ItemStoreError>> + Send;
}

/// A design thread as the store holds it, with the revision a write must name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredThread {
    pub thread: Thread,
    pub revision: Revision,
}

/// A thread to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadChange {
    pub thread: Thread,
    /// The revision the thread must still be at, or `None` for a new thread, whose id must be free.
    pub expected: Option<Revision>,
}

/// Where design threads live, beside the items they become. Every adapter must pass
/// `plumage_backend_testing::thread_store_contract`.
pub trait ThreadStore: Send + Sync {
    fn thread(
        &self,
        id: &ThreadId,
    ) -> impl Future<Output = Result<Option<StoredThread>, ItemStoreError>> + Send;

    /// Every thread, ordered by id.
    fn threads(&self) -> impl Future<Output = Result<Vec<StoredThread>, ItemStoreError>> + Send;

    /// Writes the thread and makes every change to items with it, or none of them if any cannot be
    /// made, in one transaction. Messages, decisions and their wordings, and sent drafts are only
    /// ever added; drafts that are not sent yet take the place of the ones stored.
    fn write_thread(
        &self,
        thread: &ThreadChange,
        items: &[Change],
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;

    /// Notes that a designer plume asked for replies to write in a repo, in the place of what was
    /// noted of it for that repo before.
    fn seen_designer(
        &self,
        seen: &DesignerSeen,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Every designer plume noted, once for each repo it asked in, ordered by name and then repo.
    fn designers(&self) -> impl Future<Output = Result<Vec<DesignerSeen>, ItemStoreError>> + Send;
}

#[derive(Debug, thiserror::Error)]
pub enum ChatWriteError {
    #[error("the project or piece of work exists already")]
    AlreadyExists,
    #[error("the project is not in the store")]
    UnknownProject,
    #[error("the piece of work is not in the project")]
    UnknownWork,
    #[error("the piece of work is no longer as it was read")]
    Changed,
    #[error("the chat store is unavailable")]
    Unavailable(#[source] Fault),
}

/// One step in the decisions and proposals of a piece of work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdeasWrite {
    /// Adds a proposal, which must be the work's next.
    Propose(ChatProposal),
    /// Marks the proposal as taken, records its decision if it has one, and files its drafts as
    /// sent, each carrying out the decision it names. The proposal must not be handled yet.
    Accept {
        proposal: ProposalId,
        decision: Option<Decision>,
        sent: Vec<SentItem>,
        handled: Handled,
    },
    /// Marks the proposal as put aside. It must not be handled yet.
    Discard {
        proposal: ProposalId,
        handled: Handled,
    },
}

/// Where projects, their pieces of work and the messages filed under them live. Every adapter
/// must pass `plumage_backend_testing::chat_store_contract`.
pub trait ChatStore: Send + Sync {
    /// Every project, ordered by id.
    fn projects(&self) -> impl Future<Output = Result<Vec<Project>, ItemStoreError>> + Send;

    /// The project's work in the order it was added; none for a project the store lacks.
    fn project_work(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<Work>, ItemStoreError>> + Send;

    /// The project's messages, oldest first, of one piece of work or of all of it.
    fn chat_messages(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
    ) -> impl Future<Output = Result<Vec<ChatMessage>, ItemStoreError>> + Send;

    /// The decisions, proposals and sent items of each piece of the project's work that has any,
    /// in the order the work was added; none for a project the store lacks.
    fn work_ideas(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<WorkIdeas>, ItemStoreError>> + Send;

    fn add_project(
        &self,
        project: &Project,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Adds work to its project, whose work must not have its id yet.
    fn add_work(&self, work: &Work) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Takes the place of the stored work of the same project and id, except for whether it is
    /// archived and whether the designer is awaited.
    fn replace_work(&self, work: &Work) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Sets what the work waits for the designer as `next`, only if it is `expected` now: else
    /// fails with `Changed` and stores nothing.
    fn swap_awaited(
        &self,
        project: &ProjectId,
        work: &WorkId,
        expected: Option<&Awaited>,
        next: Option<&Awaited>,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Adds a message after the project's others, filed under work the project has.
    fn file_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Files every message of the work `from` under `into` and deletes `from`, in one
    /// transaction. Work `into` is added as given if the project lacks it; else only what it
    /// waits for the designer is set, to that of `into`, and only if it is `expected` now: else
    /// fails with `Changed` and stores nothing.
    fn refile_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &Work,
        expected: Option<&Awaited>,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Makes one step in the work's decisions and proposals, and every change to items with it, or
    /// none of them if any cannot be made, in one transaction. Fails with `Changed` and stores
    /// nothing if the work's proposals are not as the step expects, or an item's name is taken.
    fn write_ideas(
        &self,
        project: &ProjectId,
        work: &WorkId,
        write: &IdeasWrite,
        items: &[Change],
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Puts the work away or brings it back, all of it or none, keeping every message and the
    /// state of each piece. Fails with `UnknownWork` if the project lacks any of them.
    fn set_archived(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        archived: bool,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Deletes the work with its messages, decisions and proposals, in one transaction.
    fn remove_work(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Deletes the project with its work, messages, decisions and proposals, in one transaction.
    fn remove_project(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;
}

/// Remembers which plumes asked for work.
pub trait PresenceStore: Send + Sync {
    /// Notes that a plume asked for work, in the place of what was noted of it before.
    fn note_plume(
        &self,
        presence: &PlumePresence,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Every plume noted, ordered by name.
    fn plumes(&self) -> impl Future<Output = Result<Vec<PlumePresence>, ItemStoreError>> + Send;
}

/// What the harnesses reported spending, and what a token of each model costs.
pub trait UsageStore: Send + Sync {
    /// Keeps what a roost last reported of one run of a session, in the place of what it reported
    /// of that run before. A run is told apart by its item, plume, session and start.
    fn record_usage(
        &self,
        usage: &SessionUsage,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Every run reported for the item, oldest first.
    fn usages(
        &self,
        item: &ItemName,
    ) -> impl Future<Output = Result<Vec<SessionUsage>, ItemStoreError>> + Send;

    /// Keeps what a roost last reported of one run of a designer's session in a thread, in the
    /// place of what it reported of that run before. A run is told apart by its thread, plume,
    /// session and start.
    fn record_design_usage(
        &self,
        usage: &DesignUsage,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Every run reported for the thread, oldest first.
    fn design_usages(
        &self,
        thread: &ThreadId,
    ) -> impl Future<Output = Result<Vec<DesignUsage>, ItemStoreError>> + Send;

    /// Every run of any item that started at or after `since`, oldest first.
    fn usages_since(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<Vec<SessionUsage>, ItemStoreError>> + Send;

    /// Every run of a designer's session in any thread that started at or after `since`, oldest
    /// first.
    fn design_usages_since(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<Vec<DesignUsage>, ItemStoreError>> + Send;

    /// The price of every model, ordered by model.
    fn prices(&self) -> impl Future<Output = Result<Vec<ModelPrice>, ItemStoreError>> + Send;

    /// Keeps the price of one model, in the place of the one it had, or adds the model.
    fn replace_price(
        &self,
        price: &ModelPrice,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;
}
