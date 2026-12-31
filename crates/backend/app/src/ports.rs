use std::future::Future;

use plumage_backend_domain::{
    DesignUsage, Item, LandedPictures, MarkedStep, ModelPrice, Noted, ProgressEntry, Question,
    SeenIdea, SessionUsage, StatusReport, WorkResult,
};
use plumage_kernel::ItemEdit;
use plumage_kernel::{
    AerieAct, AerieKind, AerieSwitches, AerieWake, Awaited, BuiltDifferently, ChatMessage,
    ChatProposal, Decision, Design, DesignPreview, DesignVersion, Fault, GateRecord, Handled, Idea,
    IdeaSource, IssueRef, ItemName, KeptDesign, Line, MergeGates, PastSuspension, PlumeName,
    PlumePresence, Previewed, Project, ProjectId, ProposalId, QuestionId, RepoName, SentItem,
    SignOff, SpecLine, SpecLineId, SpecWording, StepKind, Suspension, UnixMillis, Work, WorkId,
    WorkIdeas, WorkWait,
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

/// What a tracker answered when asked for the open issues of the repo a project's ideas come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SeenIdeas {
    /// Nothing changed since the answer with the tag asked about, which the tracker does not count
    /// as a request.
    Unchanged,
    Fresh {
        tag: Option<String>,
        ideas: Vec<SeenIdea>,
    },
}

pub trait Tracker: Send + Sync {
    fn read(
        &self,
        issue: &IssueRef,
    ) -> impl Future<Output = Result<TrackedIssue, TrackerError>> + Send;

    /// The open issues of the source, with who wrote, edited and labelled each. With the tag of an
    /// earlier answer, the tracker says whether anything changed since. A tracker that does not
    /// take ideas in is unavailable.
    fn ideas(
        &self,
        _source: &IdeaSource,
        _tag: Option<&str>,
    ) -> impl Future<Output = Result<SeenIdeas, TrackerError>> + Send {
        std::future::ready(Err(TrackerError::Unavailable))
    }

    /// Writes a short comment on an issue of the source.
    fn comment(
        &self,
        _source: &IdeaSource,
        _number: u64,
        _text: &str,
    ) -> impl Future<Output = Result<(), TrackerError>> + Send {
        std::future::ready(Err(TrackerError::Unavailable))
    }

    /// Closes an issue of the source.
    fn close(
        &self,
        _source: &IdeaSource,
        _number: u64,
    ) -> impl Future<Output = Result<(), TrackerError>> + Send {
        std::future::ready(Err(TrackerError::Unavailable))
    }
}

/// Where each project's ideas come from, and how far each idea has been taken.
pub trait IdeaStore: Send + Sync {
    /// Every source, ordered by project, with the tag of the tracker's last answer for it.
    fn idea_sources(
        &self,
    ) -> impl Future<Output = Result<Vec<(IdeaSource, Option<String>)>, ItemStoreError>> + Send;

    /// Makes the source the project's, forgetting its ideas and tag. `false` if the project is
    /// unknown.
    fn keep_idea_source(
        &self,
        source: &IdeaSource,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> + Send;

    /// Stops a project taking ideas in, and forgets them. It says whether there was a source.
    fn drop_idea_source(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> + Send;

    fn keep_idea_tag(
        &self,
        project: &ProjectId,
        tag: Option<&str>,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// The project's ideas, ordered by issue number.
    fn ideas(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<Idea>, ItemStoreError>> + Send;

    /// Keeps `next` in the place of `previous`, if the idea is still exactly that, or new when
    /// `previous` is none. Stale when it is not.
    fn swap_idea(
        &self,
        previous: Option<&Idea>,
        next: &Idea,
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;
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

    /// Makes the changes and deletes every item with everything recorded about it as one
    /// transaction: all of it, or none if any change or deletion is no longer at its revision.
    fn delete(
        &self,
        changes: &[Change],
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

/// One step in putting a project aside and taking it up again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuspensionWrite {
    Begin(Suspension),
    /// The sessions on its items end at once from now on. Who put it aside and when stays.
    EndSessions,
    TakeUp {
        by: PlumeName,
        at: UnixMillis,
    },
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

    /// Every time the project was put aside, oldest first; none for a project the store lacks. An
    /// item read from [`ItemStore`] carries the suspension of its project that has not ended.
    fn suspensions(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<PastSuspension>, ItemStoreError>> + Send;

    /// Writes the step only if the project's suspension is `expected` now, else fails with
    /// `Changed` and stores nothing. The changes to its items are stored in the same step, and
    /// every item of the project moves to its next revision, so that a claim read before fails.
    fn write_suspension(
        &self,
        project: &ProjectId,
        expected: Option<&Suspension>,
        write: &SuspensionWrite,
        items: &[Change],
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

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

    /// Adds a message as `file_message` does, and keeps each design with it as the next version
    /// of the design of its name, in one transaction. Returns the versions made, in order.
    fn file_designed_message(
        &self,
        project: &ProjectId,
        message: &ChatMessage,
        designs: &[Design],
    ) -> impl Future<Output = Result<Vec<DesignVersion>, ChatWriteError>> + Send;

    /// Every version of every design of the project, ordered by name and then version; none for a
    /// project the store lacks.
    fn designs(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<DesignVersion>, ItemStoreError>> + Send;

    /// One version of the design called `name`, or its latest if `version` is not given. None if
    /// there is no such design or version.
    fn design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
    ) -> impl Future<Output = Result<Option<KeptDesign>, ItemStoreError>> + Send;

    /// Keeps the preview of a design version, replacing the one it had. `UnknownWork` if the
    /// project has no such version.
    fn keep_preview(
        &self,
        project: &ProjectId,
        preview: &DesignPreview,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// The versions of the project's designs that have a preview, ordered by name and then
    /// version; none for a project the store lacks.
    fn previewed(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<Previewed>, ItemStoreError>> + Send;

    /// The preview of one version of a design. None if it has none.
    fn preview(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> impl Future<Output = Result<Option<DesignPreview>, ItemStoreError>> + Send;

    /// Keeps `sign_off` as the sign-off of its design, replacing the one it had. `UnknownWork` if
    /// the project has no such version.
    fn sign_off(
        &self,
        project: &ProjectId,
        sign_off: &SignOff,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// The sign-off of each design of the project that has one, ordered by name; none for a
    /// project the store lacks.
    fn sign_offs(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<SignOff>, ItemStoreError>> + Send;

    /// The project's merge gates, or the standard five for a project that never changed them. None
    /// for a project the store lacks.
    fn merge_gates(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Option<MergeGates>, ItemStoreError>> + Send;

    /// Keeps `gates` as the project's gates and `record` with them, in one transaction, only if
    /// the gates are `expected` now: else fails with `Changed` and stores nothing.
    fn change_merge_gates(
        &self,
        project: &ProjectId,
        expected: &MergeGates,
        gates: &MergeGates,
        record: &GateRecord,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Every change made to the project's gates, oldest first; none for a project the store lacks.
    fn merge_gate_changes(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<GateRecord>, ItemStoreError>> + Send;

    /// Files every message of the work `from` under the new work `into` and deletes `from`, in
    /// one transaction. Fails with `Changed` and stores nothing if the project already has work
    /// `into`: messages are never moved into existing work.
    fn refile_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &Work,
    ) -> impl Future<Output = Result<(), ChatWriteError>> + Send;

    /// Moves everything of the work `from` into the existing work `into` and deletes `from`, in
    /// one transaction: its messages, which keep their place in time order, and its decisions,
    /// proposals and sent items, which are numbered after the ones `into` has, so that every
    /// item's link to its decision follows. A question or designer wait that `from` held goes to
    /// `into` unless `into` has its own. Fails with `UnknownWork` if the project lacks either.
    fn join_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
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
    /// Its items stay on the board and belong to no project any more.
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

/// The spec of each piece of work: separate lines, each kept with every wording it had and what
/// caused each. Work is told apart by its project, as a work id is only unique within one.
pub trait SpecStore: Send + Sync {
    /// The lines of the work's spec in the order they were written, each with all its wordings.
    fn spec(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<Vec<SpecLine>, ItemStoreError>> + Send;

    /// Keeps a new line with all its wordings, or none of them. It is stale if the work already
    /// has a line with this id.
    fn add_spec_line(
        &self,
        project: &ProjectId,
        line: &SpecLine,
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;

    /// Keeps a rewrite after the `held` wordings the line had when it was read. It is stale if
    /// the line has another number of wordings by now, or none.
    fn add_spec_rewrite(
        &self,
        project: &ProjectId,
        line: &SpecLineId,
        held: usize,
        wording: &SpecWording,
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;

    /// What was built differently from the work's spec, oldest first.
    fn built_differently(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<Vec<BuiltDifferently>, ItemStoreError>> + Send;

    /// Keeps that an item built a spec line differently. It is stale if the item already said so
    /// of that line.
    fn add_built_differently(
        &self,
        project: &ProjectId,
        built: &BuiltDifferently,
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;
}

/// Which feature waits on which, across all projects.
pub trait WorkWaitStore: Send + Sync {
    /// Every link kept, in no set order.
    fn work_waits(&self) -> impl Future<Output = Result<Vec<WorkWait>, ItemStoreError>> + Send;

    /// Keeps a link, if the links kept are still exactly `held`, the ones it was checked against.
    /// It is stale if any was added or taken away since. Keeping a link already kept changes
    /// nothing.
    fn add_work_wait(
        &self,
        wait: &WorkWait,
        held: &[WorkWait],
    ) -> impl Future<Output = Result<(), UpdateError>> + Send;

    /// Takes a link away. It says whether there was one.
    fn remove_work_wait(
        &self,
        wait: &WorkWait,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> + Send;
}

/// What Aerie did by itself, and which kinds of that a project turned off.
pub trait AerieStore: Send + Sync {
    /// The kinds a project turned off; none for a project that never did.
    fn aerie_switches(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<AerieSwitches, ItemStoreError>> + Send;

    /// Turns a kind off for a project, or allows it again. Doing either twice changes nothing.
    fn set_aerie_allowed(
        &self,
        project: &ProjectId,
        kind: AerieKind,
        allowed: bool,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Keeps what Aerie did, unless its kind is turned off for the project, decided in the same
    /// step so turning it off cannot lose the race. It says whether the act was kept.
    fn record_aerie_act(
        &self,
        project: &ProjectId,
        act: &AerieAct,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> + Send;

    /// How many sessions of Aerie a project allows in a day; the default for a project that
    /// never set it.
    fn aerie_limit(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<u32, ItemStoreError>> + Send;

    /// Sets how many sessions of Aerie a project allows in a day. Zero allows none.
    fn set_aerie_limit(
        &self,
        project: &ProjectId,
        wakes_a_day: u32,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Every event of a project that a rule settled or that woke Aerie, oldest first.
    fn aerie_wakes(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<AerieWake>, ItemStoreError>> + Send;

    /// Keeps an event, unless one with its key is kept already, decided in the same step so the
    /// same event never counts twice. It says whether the event was kept.
    fn keep_aerie_wake(
        &self,
        project: &ProjectId,
        wake: &AerieWake,
    ) -> impl Future<Output = Result<bool, ItemStoreError>> + Send;

    /// The newest acts of a project, newest first, at most `most`.
    fn aerie_acts(
        &self,
        project: &ProjectId,
        most: usize,
    ) -> impl Future<Output = Result<Vec<AerieAct>, ItemStoreError>> + Send;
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

    /// Keeps what a roost last reported of one run of a designer's session in a piece of work, in
    /// the place of what it reported of that run before. A run is told apart by its work, plume,
    /// session and start.
    fn record_design_usage(
        &self,
        usage: &DesignUsage,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Every run reported for the work, oldest first.
    fn design_usages(
        &self,
        work: &WorkId,
    ) -> impl Future<Output = Result<Vec<DesignUsage>, ItemStoreError>> + Send;

    /// Every run of any item that started at or after `since`, oldest first.
    fn usages_since(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<Vec<SessionUsage>, ItemStoreError>> + Send;

    /// Every run of a designer's session in any work that started at or after `since`, oldest
    /// first.
    fn design_usages_since(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<Vec<DesignUsage>, ItemStoreError>> + Send;

    /// Starts a step of the item at `at`, unless a step of this kind is already open.
    fn begin_step(
        &self,
        item: &ItemName,
        kind: StepKind,
        at: UnixMillis,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Ends at `at` every open step of this kind that the item has. Nothing happens if none is.
    fn end_steps(
        &self,
        item: &ItemName,
        kind: StepKind,
        at: UnixMillis,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// Every step begun for the item, oldest first.
    fn marked_steps(
        &self,
        item: &ItemName,
    ) -> impl Future<Output = Result<Vec<MarkedStep>, ItemStoreError>> + Send;

    /// Keeps the kept pictures the work changed, as of `at`, unless pictures of it were kept
    /// before: the first report stands, so saying it again changes nothing.
    fn keep_pictures(
        &self,
        item: &ItemName,
        at: UnixMillis,
        pictures: &[Line],
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;

    /// The pictures kept for each item at or after `since`, oldest first.
    fn landed_pictures(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<Vec<LandedPictures>, ItemStoreError>> + Send;

    /// The price of every model, ordered by model.
    fn prices(&self) -> impl Future<Output = Result<Vec<ModelPrice>, ItemStoreError>> + Send;

    /// Keeps the price of one model, in the place of the one it had, or adds the model.
    fn replace_price(
        &self,
        price: &ModelPrice,
    ) -> impl Future<Output = Result<(), ItemStoreError>> + Send;
}
