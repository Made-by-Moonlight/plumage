use std::future::Future;

use plumage_client_domain::{AskedQuestion, Brief, Card, CheckRun, ItemDetail, Links};
use plumage_kernel::{
    AnswerText, BranchName, CommitId, Fault, ItemName, PlumeName, Prose, Question, QuestionId,
    ReleaseReason, Remark, RepoName, Statement, Tag, Title, UnixMillis, Verdict,
};

/// The board as the server last saw it, with the server's own clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub now: UnixMillis,
    pub cards: Vec<Card>,
}

/// A new item to put on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: ItemName,
    pub title: Title,
    /// The work item this checks; `None` makes it a work item.
    pub verifies: Option<ItemName>,
    pub tags: Vec<Tag>,
    /// The server refuses work whose brief has no outcome.
    pub brief: Brief,
    pub links: Links,
}

/// The plume to assign an item to, and what it can work on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignee {
    pub plume: PlumeName,
    /// Only items in this repo are offered.
    pub repo: RepoName,
    /// Items sharing any of these come first.
    pub tags: Vec<Tag>,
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
    #[error("a plume cannot verify work it built")]
    OwnWork,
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
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("the claim lapsed before it was renewed")]
    LeaseExpired,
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

/// The board server. Implemented over gRPC in `client/adapters/api`.
pub trait BoardApi: Send + Sync {
    fn snapshot(&self) -> impl Future<Output = Result<Snapshot, BoardApiError>> + Send;

    fn detail(
        &self,
        name: &ItemName,
    ) -> impl Future<Output = Result<ItemDetail, BoardApiError>> + Send;

    fn add(&self, draft: &Draft) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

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

    /// Says how the checks of submitted work went, one run for each check the item names.
    /// `commit` must be the one submitted last. The first report on a submission stands, so
    /// repeating it is safe.
    fn report_checks(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        commit: Option<&CommitId>,
        runs: &[CheckRun],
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
}
