use std::collections::BTreeMap;
use std::future::Future;

use plumage_client_domain::{
    AskedQuestion, Brief, Card, CheckRun, ItemDetail, Links, MoneyError, ThreadView, parse_dollars,
};
use plumage_kernel::{
    AnswerText, BranchName, ChatFiling, CommitId, Craft, Decision, DecisionId, DesignerSeen,
    DraftItem, DraftLabels, Fault, ItemCost, ItemLevel, ItemName, Micros, Phase, PlumeName,
    PlumePresence, ProposalId, ProposedRepo, ProposedThread, Prose, Question, QuestionId,
    ReleaseReason, Remark, RepoName, Ruling, Statement, StatusSource, Tag, Thread, ThreadFiling,
    ThreadId, Title, TokenUsage, UnixMillis, Verdict, VerifyAgainReason,
};
use plumage_kernel::{CheckCommand, ItemEdit, Line, Outcome};

/// The board as the server last saw it, with the server's own clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub now: UnixMillis,
    pub cards: Vec<Card>,
}

/// One run of a harness session on an item, as its roost tells the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunReport {
    /// The harness's own name for the session.
    pub session: String,
    /// When the run started, which tells it from an earlier run of the same session.
    pub started_at: UnixMillis,
    pub harness: String,
    pub model: Option<String>,
    /// `None` if the harness reported no tokens.
    pub tokens: Option<TokenUsage>,
}

/// What a million tokens of a model cost, as the server's price table holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPrice {
    pub model: String,
    pub input: Micros,
    pub output: Micros,
    /// `None` if there is no price for cached reads; runs that used them stay unpriced.
    pub cache_read: Option<Micros>,
    /// `None` if there is no price for cache writes; runs that used them stay unpriced.
    pub cache_write: Option<Micros>,
    /// When the price was set.
    pub set_at: UnixMillis,
}

/// What a person sets a model's price to. The server dates it when it keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceChange {
    pub model: String,
    pub input: Micros,
    pub output: Micros,
    pub cache_read: Option<Micros>,
    pub cache_write: Option<Micros>,
}

/// What a person typed for a price was not an amount of dollars.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PriceTextError {
    #[error("the model needs a name")]
    Unnamed,
    #[error("the {field} price: {source}")]
    Money {
        field: &'static str,
        #[source]
        source: MoneyError,
    },
}

impl PriceChange {
    /// A price as a person types it, in dollars per million tokens. A cache price left blank is
    /// no price, which leaves the runs that used that cache unpriced.
    pub fn typed(
        model: &str,
        input: &str,
        output: &str,
        cache_read: &str,
        cache_write: &str,
    ) -> Result<Self, PriceTextError> {
        let model = model.trim();
        if model.is_empty() {
            return Err(PriceTextError::Unnamed);
        }
        let required = |field, text: &str| {
            parse_dollars(text).map_err(|source| PriceTextError::Money { field, source })
        };
        let optional = |field, text: &str| {
            if text.trim().is_empty() {
                Ok(None)
            } else {
                required(field, text).map(Some)
            }
        };
        Ok(Self {
            model: model.to_owned(),
            input: required("input", input)?,
            output: required("output", output)?,
            cache_read: optional("cache read", cache_read)?,
            cache_write: optional("cache write", cache_write)?,
        })
    }
}

/// A new item to put on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: ItemName,
    pub title: Title,
    /// The work item this checks; `None` makes it a work item.
    pub verifies: Option<ItemName>,
    pub level: ItemLevel,
    pub tags: Vec<Tag>,
    /// The server refuses work whose brief has no outcome.
    pub brief: Brief,
    pub links: Links,
}

/// What a person changes about an item on the board. A field left `None` stays as it is; an
/// empty list clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemChanges {
    pub outcome: Option<Outcome>,
    pub checks: Option<Vec<CheckCommand>>,
    pub needs: Option<Vec<ItemName>>,
    pub paths: Option<Vec<Line>>,
    pub out_of_scope: Option<Vec<Line>>,
    pub tags: Option<Vec<Tag>>,
    pub reads: Option<Vec<RepoName>>,
    /// The one repo the item changes.
    pub repo: Option<RepoName>,
    /// How hard the item is: light, standard or deep.
    pub level: Option<ItemLevel>,
    /// Whether the item is taken before others.
    pub priority: Option<bool>,
    /// The person was told a plume holds the item and goes on: it is given back, unfinished,
    /// and starts again as changed.
    pub give_back: bool,
}

/// The item as edited, and what changed; `None` if nothing did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edited {
    pub card: Card,
    pub edit: Option<ItemEdit>,
}

/// The plume to assign an item to, and what it can work on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignee {
    pub plume: PlumeName,
    /// Every repo the plume's roost has. Only items whose repo, and every repo they read, are among
    /// these are offered. The first one is all that servers older than many repos look at.
    pub repos: Vec<RepoName>,
    /// Items sharing any of these come first.
    pub tags: Vec<Tag>,
    /// What the plume works with. The server records it on the item and beside the plume.
    pub craft: Option<Craft>,
}

/// What a plume does with an item it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimAction {
    Renew,
    /// Keeps the item although nobody works on it, up to the server's limit. Renewing or claiming
    /// it again ends the pause; pausing again does not extend it.
    Pause,
    /// Giving up keeps the item from being assigned to the plume again.
    Release(ReleaseReason),
}

/// How a plume says it is going with the item it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSaid {
    /// The plume itself, or the roost watching it.
    pub source: StatusSource,
    pub phase: Phase,
    /// What the plume is doing now.
    pub line: Line,
    /// What is in the way, if anything.
    pub issue: Option<Line>,
}

/// A note for whoever works on an item next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressNote {
    pub done: Prose,
    pub learned: Option<Prose>,
    pub left: Option<Prose>,
    /// Where the unfinished work is kept.
    pub branch: Option<BranchName>,
    pub commit: Option<CommitId>,
}

/// How a plume breaks the item it holds into parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Splitting {
    /// Work items, each linked to the split item as its parent by the server.
    pub parts: Vec<Draft>,
    pub note: ProgressNote,
}

/// What a split did: the item that now waits, and its parts in the order given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitMade {
    pub parent: Card,
    pub parts: Vec<Card>,
}

/// What a plume asks a person, and its unfinished work for whoever carries on with the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asking {
    pub statement: Statement,
    /// The question this explains to a person who wanted more context.
    pub explains: Option<QuestionId>,
    pub so_far: Option<Prose>,
    /// Where the unfinished work is kept.
    pub branch: Option<BranchName>,
    pub commit: Option<CommitId>,
}

/// The questions as the server has them, with its own clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Questions {
    pub now: UnixMillis,
    pub asked: Vec<AskedQuestion>,
}

/// The work a plume says it finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    pub summary: Prose,
    /// The commit to check, if the item has one.
    pub final_commit: Option<CommitId>,
}

/// What a verifier found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    pub verdict: Verdict,
    /// Why, for each point that was to be judged.
    pub reasons: Prose,
    /// The commit that was looked at. `None` takes the one the verification names.
    pub commit: Option<CommitId>,
}

/// What the board made of the results of an item's checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// If so, the work is closed. If not, the plume still holds it and may submit again.
    pub passed: bool,
    /// How many submissions in a row failed their checks, this one included. The server has no
    /// limit of its own.
    pub failed_tries: u32,
    /// The item that asks another plume to verify the work, if the checks passed.
    pub verification: Option<ItemName>,
}

/// Every answer the board server can give, named by its `ErrorReason`.
#[derive(Debug, thiserror::Error)]
pub enum BoardApiError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("an item with this name exists")]
    AlreadyExists,
    #[error("the item to verify does not exist")]
    UnknownVerifiedItem,
    #[error("a verification can only verify work")]
    VerifiesAVerification,
    #[error("a work item needs an outcome: one sentence saying what is true once it is done")]
    MissingOutcome,
    #[error("there is no item named {0} to link to")]
    UnknownLinkedItem(ItemName),
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("this item is done")]
    ItemDone,
    #[error("this item waits for a person to allow it")]
    NeedsPerson,
    #[error("this item waits for a person to answer {question}")]
    AwaitsAnswer { question: QuestionId },
    #[error("there is no question with this id")]
    QuestionNotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    QuestionWithdrawn { by: PlumeName },
    #[error("{by} already asked for more context")]
    ContextAlreadyWanted { by: PlumeName },
    #[error("{question} is still open")]
    QuestionOpen { question: QuestionId },
    /// A person reads a question at a glance; the detail is for when they want more context.
    #[error(
        "the question and why it matters are over {max} characters together; say it shorter, \
         and give the detail if the person asks for more context"
    )]
    TooLong { max: usize },
    #[error("a verification is submitted with a verdict: pass or fail")]
    MissingVerdict,
    #[error("only a verification has a verdict")]
    VerdictOnWork,
    #[error("work in a repo is submitted with the commit to check")]
    MissingCommit,
    #[error("the work to verify is not built yet")]
    WorkNotBuilt,
    #[error("that is not the commit in question")]
    OtherCommit,
    #[error("a verification is finished by its verdict and has no checks")]
    ChecksOnVerification,
    #[error("the plume has not submitted this item")]
    NotSubmitted,
    #[error("the results are not for exactly the checks this item names")]
    ChecksDiffer,
    /// The message is the server's, which names the part and what is wrong with it.
    #[error("the split was refused: {0}")]
    SplitRefused(String),
    #[error("{by} withdrew this item")]
    Withdrawn { by: PlumeName },
    #[error("an item cannot need itself")]
    NeedsItself,
    #[error("a verification's outcome comes from the work it verifies")]
    OutcomeOnVerification,
    #[error("a plume has claimed {item}, so it can only be withdrawn")]
    HasHistory { item: ItemName },
    #[error("{} {item}; delete them together, or withdraw it", needing(.by))]
    NeededBy { item: ItemName, by: Vec<ItemName> },
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("the claim lapsed before it was renewed")]
    LeaseExpired,
    #[error("this is not work that was verified and left as it was")]
    NotVerified,
    #[error("this work was verified again as often as it may be")]
    VerifiedTooOften,
    #[error("other plumes kept changing this item")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("could not reach the server")]
    Unreachable(#[source] Fault),
    #[error("the server answered in a way this client does not understand")]
    BadResponse(#[source] Fault),
}

/// What the server says about the board changing, for as long as the client listens.
pub trait BoardChanges: Send {
    /// Waits until the board, its questions or its design threads may have changed, or the server
    /// went out of reach. `Ok` means read them again; the first one comes as soon as the server is
    /// reached. `Err` means the connection was lost: ask again to wait for it to come back, which
    /// the implementation does by itself, pausing between its attempts.
    fn next(&mut self) -> impl Future<Output = Result<(), BoardApiError>> + Send;
}

/// The board server. Implemented over gRPC in `client/adapters/api`.
pub trait BoardApi: Send + Sync {
    type Changes: BoardChanges + 'static;

    /// Starts listening for changes. Nothing is sent to the server until the first `next`.
    fn watch(&self) -> Self::Changes;

    fn snapshot(&self) -> impl Future<Output = Result<Snapshot, BoardApiError>> + Send;

    fn detail(
        &self,
        name: &ItemName,
    ) -> impl Future<Output = Result<ItemDetail, BoardApiError>> + Send;

    fn add(&self, draft: &Draft) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

    /// Puts an item on the board that no plume takes until a person allows it.
    fn suggest(&self, draft: &Draft) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

    /// Breaks the item the plume holds into parts, saves the note and gives the item back to wait
    /// for them, all or nothing.
    fn split(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        splitting: &Splitting,
    ) -> impl Future<Output = Result<SplitMade, BoardApiError>> + Send;

    fn claim(
        &self,
        name: &ItemName,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

    /// The item the server picked for the plume, or the one it already holds; `None` when there is
    /// nothing for it to do now. Called by the roost when a fresh session asks `whoami`.
    fn assign_item(
        &self,
        assignee: &Assignee,
    ) -> impl Future<Output = Result<Option<Card>, BoardApiError>> + Send;

    fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

    /// Adds a note to the progress log of an item the plume holds.
    fn save_progress(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        note: &ProgressNote,
    ) -> impl Future<Output = Result<(), BoardApiError>> + Send;

    /// Keeps what the plume says about how it is going, apart from the progress log.
    fn report_status(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        said: &StatusSaid,
    ) -> impl Future<Output = Result<(), BoardApiError>> + Send;

    /// Records the work the plume finished, in place of any earlier submission. The item is not
    /// done and the plume still holds it, until [`report_checks`](Self::report_checks) says its
    /// checks passed.
    fn submit(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        submission: &Submission,
    ) -> impl Future<Output = Result<(), BoardApiError>> + Send;

    /// Closes the verification the plume holds. A failing verdict also opens an item to put the
    /// work right, which is returned. Repeating the same verdict is safe.
    fn judge(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        judgement: &Judgement,
    ) -> impl Future<Output = Result<Option<ItemName>, BoardApiError>> + Send;

    /// Opens another verification of verified work that changed before it landed, at `commit`,
    /// and returns it. Asking again for the same commit and reason returns the one opened before.
    fn verify_again(
        &self,
        work: &ItemName,
        commit: &CommitId,
        reason: VerifyAgainReason,
        by: &PlumeName,
    ) -> impl Future<Output = Result<ItemName, BoardApiError>> + Send;

    /// Says how the checks of submitted work went, one run for each check the item names.
    /// `commit` must be the one submitted last. When the work is verified after merge,
    /// `merged_commit` is the exact commit the merge put on the default branch, and the
    /// verification opens on it. The first report on a submission stands, so repeating it is safe.
    fn report_checks(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        commit: Option<&CommitId>,
        runs: &[CheckRun],
        merged_commit: Option<&CommitId>,
    ) -> impl Future<Output = Result<CheckReport, BoardApiError>> + Send;

    /// Puts a question to a person, or explains one to them, and ends the plume's hold on the item,
    /// which nobody can take until the person reacts. It does not count as giving up. Repeating the
    /// same question is safe.
    fn ask(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        asking: &Asking,
    ) -> impl Future<Output = Result<Question, BoardApiError>> + Send;

    /// Answers a question, which opens its item again, or leaves it with the plume that is
    /// explaining. Repeating the same answer is safe.
    fn answer(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
    ) -> impl Future<Output = Result<Question, BoardApiError>> + Send;

    /// Gives a question back to the plumes to explain. Repeating the same request is safe.
    fn request_context(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        missing: Option<&Remark>,
    ) -> impl Future<Output = Result<Question, BoardApiError>> + Send;

    /// Takes back a question that the plume was to explain and that nobody has to answer. The plume
    /// keeps the item. Repeating the same reason is safe.
    fn withdraw_question(
        &self,
        id: &QuestionId,
        plume: &PlumeName,
        reason: &Remark,
    ) -> impl Future<Output = Result<Question, BoardApiError>> + Send;

    /// Every open question, oldest first, and then the ones settled last.
    fn questions(&self) -> impl Future<Output = Result<Questions, BoardApiError>> + Send;

    /// Lets plumes take an item that waited for a person. Repeating it is safe.
    fn allow(&self, name: &ItemName) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

    /// Takes an item no plume holds off the work, with a reason. It stays on the board. Repeating
    /// it is safe; the first reason stands.
    fn withdraw(
        &self,
        name: &ItemName,
        by: &PlumeName,
        reason: &Remark,
    ) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

    /// Changes what an item no plume holds asks for. The item records who changed what.
    fn edit(
        &self,
        name: &ItemName,
        by: &PlumeName,
        changes: &ItemChanges,
    ) -> impl Future<Output = Result<Edited, BoardApiError>> + Send;

    /// Deletes items no plume ever claimed, all or none.
    fn delete(&self, names: &[ItemName]) -> impl Future<Output = Result<(), BoardApiError>> + Send;

    /// Every plume that asked for work, builders and designers alike, ordered by name.
    fn plumes(&self) -> impl Future<Output = Result<Vec<PlumePresence>, BoardApiError>> + Send;

    /// What each plume spent since `since` (typically local midnight on the person's machine),
    /// from the runs of its sessions that started at or after it. A plume with no run since then
    /// is not in it.
    fn plume_costs(
        &self,
        since: UnixMillis,
    ) -> impl Future<Output = Result<BTreeMap<PlumeName, ItemCost>, BoardApiError>> + Send;

    /// Has every item the plume gave back offered to it again, and names them. Safe to repeat.
    fn offer_again(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<Vec<ItemName>, BoardApiError>> + Send;

    /// What every model's tokens are priced at, ordered by model.
    fn prices(&self) -> impl Future<Output = Result<Vec<ModelPrice>, BoardApiError>> + Send;

    /// Sets the price of a model, or adds the model, and returns it as the server kept it.
    fn set_price(
        &self,
        change: &PriceChange,
    ) -> impl Future<Output = Result<ModelPrice, BoardApiError>> + Send;

    /// Tells the board what a run of a session spent on an item. Telling it again for the same
    /// run replaces the figure, so the last report is the total.
    fn report_usage(
        &self,
        item: &ItemName,
        plume: &PlumeName,
        run: &RunReport,
    ) -> impl Future<Output = Result<(), BoardApiError>> + Send;

    /// Tells the board what a run of a designer's session spent in a design thread, as it does for
    /// a run on an item. Telling it again for the same run replaces the figure.
    fn report_design_usage(
        &self,
        thread: &ThreadId,
        plume: &PlumeName,
        run: &RunReport,
    ) -> impl Future<Output = Result<(), BoardApiError>> + Send;
}

/// A design thread to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewThread {
    /// Left out, the server names it after the first words of `first` until it is named.
    pub title: Option<Title>,
    pub tags: Vec<Tag>,
    /// Where the work drafted in it goes, unless a draft names another repo.
    pub repo: Option<RepoName>,
    /// Other repos the work drafted in it reads, unless a draft names its own.
    pub reads: Vec<RepoName>,
    pub by: PlumeName,
    /// What they say first. A thread without a title needs it.
    pub first: Option<Prose>,
    /// Decisions of other threads, such as the big picture's, that it follows from.
    pub follows: Vec<DecisionId>,
}

/// The design threads as the server has them, with its own clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Threads {
    pub now: UnixMillis,
    /// Open ones first, each with the one active last first.
    pub threads: Vec<ThreadView>,
    /// The designer plumes that asked for replies to write, ordered by name.
    pub designers: Vec<DesignerSeen>,
}

/// What sending a thread's drafts to the board did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentDrafts {
    pub thread: Thread,
    /// The items put on the board; empty if an earlier send already had.
    pub items: Vec<ItemName>,
}

/// How a person accepts a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalAcceptance {
    pub by: PlumeName,
    /// The decision as they worded it, in place of the proposed one.
    pub edited: Option<Ruling>,
    /// They were told which drafts of other decisions it replaces, and go on.
    pub replace: bool,
    /// Proposed drafts as they filed them: tags, repo and the repos each reads.
    pub labels: Vec<DraftLabels>,
}

/// What accepting a proposal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedProposal {
    pub thread: Thread,
    /// The items it put on the board; empty if an earlier accept already had.
    pub items: Vec<ItemName>,
}

/// A draft not sent yet that accepting a proposal would replace, and the other decision it
/// carries out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplacedDraft {
    pub name: ItemName,
    pub decision: DecisionId,
}

/// A question answered and recorded as a decision of the thread its item came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecidedQuestion {
    pub question: Question,
    pub thread: ThreadId,
    pub decision: Decision,
}

/// Every answer the design part of the server can give, named by its `ErrorReason`.
#[derive(Debug, thiserror::Error)]
pub enum DesignApiError {
    #[error("there is no thread with this id")]
    ThreadNotFound,
    #[error("{by} closed this thread")]
    ThreadClosed { by: PlumeName },
    #[error("there is no decision with this id")]
    DecisionNotFound,
    #[error("the thread has no decision {0}")]
    UnknownDecision(DecisionId),
    #[error("the thread has no draft named {0}")]
    DraftNotFound(ItemName),
    #[error("{0} was sent to the board and cannot change")]
    DraftSent(ItemName),
    #[error("the thread has nothing drafted to send")]
    NothingToSend,
    #[error("the question is about an item that did not come from a thread")]
    NotFromAThread,
    #[error("an item named {0} is on the board")]
    NameTaken(ItemName),
    #[error("there is no item or draft named {0} to finish first")]
    UnknownNeed(ItemName),
    #[error("there is no question with this id")]
    QuestionNotFound,
    #[error("{by} already answered this question")]
    AlreadyAnswered { by: PlumeName },
    #[error("{by} withdrew this question")]
    QuestionWithdrawn { by: PlumeName },
    #[error("there is no proposal with this id")]
    ProposalNotFound,
    #[error("{by} already took or put aside this proposal")]
    ProposalHandled { by: PlumeName, accepted: bool },
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("nobody waits for this reply, or another plume writes it")]
    ReplyNotAwaited { by: Option<PlumeName> },
    #[error("{0} is proposed twice")]
    DraftedTwice(ItemName),
    #[error("{0} names no repo; name the one repo it changes")]
    NoRepo(ItemName),
    #[error("the big-picture thread drafts no work; start a feature thread from it")]
    BigPicture,
    #[error("accepting it replaces drafts of other decisions: {}", replaced_words(.0))]
    ReplacesOtherDecision(Vec<ReplacedDraft>),
    /// A person reads a reply at a glance; the detail is for when they ask for it.
    #[error(
        "the reply is over {max} characters; say it shorter, leave the detail out, and offer it \
         if the person wants it"
    )]
    TooLong { max: usize },
    #[error("others kept changing this thread")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("could not reach the server")]
    Unreachable(#[source] Fault),
    #[error("the server answered in a way this client does not understand")]
    BadResponse(#[source] Fault),
}

/// Where people work out what to build before it goes on the board. Implemented over gRPC in
/// `client/adapters/api`. A person writes under the name they go by; a plume, such as a design
/// agent, would write under its own.
pub trait DesignApi: Send + Sync {
    fn threads(&self) -> impl Future<Output = Result<Threads, DesignApiError>> + Send;

    /// The standing big-picture thread, started by `by` if it is not there yet.
    fn open_big_picture(
        &self,
        by: &PlumeName,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    /// Starting the very same thread again returns the first.
    fn start_thread(
        &self,
        new: &NewThread,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    fn say(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        text: &Prose,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    /// Closes the thread, or opens it again with `reopen`. Safe to repeat.
    fn close(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        reopen: bool,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    /// Names and files an open thread: only what the filing sets changes. Safe to repeat.
    fn file(
        &self,
        id: &ThreadId,
        filing: &ThreadFiling,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    /// Recording the very same decision again returns the first.
    fn record_decision(
        &self,
        id: &ThreadId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> impl Future<Output = Result<Decision, DesignApiError>> + Send;

    /// Words a decision anew and keeps the earlier wordings. Safe to repeat.
    fn edit_decision(
        &self,
        id: &DecisionId,
        by: &PlumeName,
        ruling: &Ruling,
    ) -> impl Future<Output = Result<Decision, DesignApiError>> + Send;

    /// Drafts work in the thread, or replaces the unsent draft with its name.
    fn draft(
        &self,
        id: &ThreadId,
        draft: &DraftItem,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    fn discard(
        &self,
        id: &ThreadId,
        name: &ItemName,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    /// Puts every draft on the board, each linked to its decision, or none. Safe to repeat.
    fn send(
        &self,
        id: &ThreadId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<SentDrafts, DesignApiError>> + Send;

    /// Answers a question about an item from a thread and records the answer as a decision there.
    fn decide_question(
        &self,
        id: &QuestionId,
        by: &PlumeName,
        answer: &AnswerText,
        ruling: &Ruling,
    ) -> impl Future<Output = Result<DecidedQuestion, DesignApiError>> + Send;

    /// Turns the thread's designer on or off. Safe to repeat.
    fn switch_design_agent(
        &self,
        id: &ThreadId,
        on: bool,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    /// Records the proposal's decision under the person's name, worded as they edited it, and puts
    /// its drafts on the board linked to it, filed as they labelled them, all or none. Drafts it
    /// would replace that carry out other decisions are refused as `ReplacesOtherDecision` unless
    /// the acceptance says to replace them. Safe to repeat.
    fn accept_proposal(
        &self,
        id: &ProposalId,
        acceptance: &ProposalAcceptance,
    ) -> impl Future<Output = Result<AcceptedProposal, DesignApiError>> + Send;

    /// Puts the proposal aside. Safe to repeat.
    fn discard_proposal(
        &self,
        id: &ProposalId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;
}

/// What a designer plume answers in a thread: a message, and what it proposes for a person to
/// accept. With a ruling, the drafts carry it out, whatever decision they name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text: Prose,
    pub ruling: Option<Ruling>,
    pub drafts: Vec<DraftItem>,
    /// Feature threads to split the conversation into, each following decisions of the thread.
    pub threads: Vec<ProposedThread>,
    /// Repos its roost does not hold that the work lives in, added once a person accepts.
    pub repos: Vec<ProposedRepo>,
    /// Only in a project's chat, for a message a person wrote without naming work: the work it
    /// goes under, where the answer is written.
    pub filing: Option<ChatFiling>,
}

/// The design threads as a designer plume sees them: the one reply it writes, held on a lease.
/// Implemented over gRPC in `client/adapters/api`. It can only ever propose.
pub trait Replies: Send + Sync {
    /// The thread whose reply the plume writes now, held for it, or `None` if none waits in any of
    /// these repos or in none. Asking also tells people that the plume is around. The first repo
    /// is all that servers older than many repos look at.
    fn take_reply(
        &self,
        assignee: &Assignee,
    ) -> impl Future<Output = Result<Option<Thread>, DesignApiError>> + Send;

    /// Renews the plume's hold on the reply, or lets go of it.
    fn keep_reply(
        &self,
        id: &ThreadId,
        plume: &PlumeName,
        let_go: bool,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    /// The questions plumes asked about the thread's items that are not settled yet, oldest first,
    /// with what a person has to know to answer them.
    fn open_questions(
        &self,
        id: &ThreadId,
    ) -> impl Future<Output = Result<Vec<AskedQuestion>, DesignApiError>> + Send;

    /// Names and files the thread whose reply the plume holds, as a person could. Safe to repeat.
    fn file_thread(
        &self,
        id: &ThreadId,
        filing: &ThreadFiling,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;

    /// Writes the reply the plume holds. Safe to repeat.
    fn reply(
        &self,
        id: &ThreadId,
        plume: &PlumeName,
        reply: &Reply,
    ) -> impl Future<Output = Result<Thread, DesignApiError>> + Send;
}

/// The drafts named with their decisions, such as `rotate (tokens-d1), audit (tokens-d1)`.
pub fn replaced_words(replaced: &[ReplacedDraft]) -> String {
    let named: Vec<String> = replaced
        .iter()
        .map(|it| format!("{} ({})", it.name, it.decision))
        .collect();
    named.join(", ")
}

fn needing(items: &[ItemName]) -> String {
    let named: Vec<&str> = items.iter().map(ItemName::as_str).collect();
    let verb = if named.len() == 1 { "needs" } else { "need" };
    format!("{} {verb}", named.join(", "))
}
