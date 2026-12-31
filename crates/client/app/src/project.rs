use std::future::Future;

use plumage_client_domain::AskedQuestion;

use crate::Assignee;
use plumage_kernel::{
    AerieAct, AerieKind, AerieSwitches, BuiltDifferently, ChatFiling, ChatImage, ChatMessage,
    Decision, DesignPreview, DesignVersion, DraftItem, Fault, FeatureItem, GateChange, GateRecord,
    IdeaHost, IdeaLevel, ItemName, KeptDesign, Line, MergeGates, PlumeName, Previewed, Project,
    ProjectId, ProposalId, Prose, Question, QuestionId, Ruling, Settlement, SignOff, Spec,
    SpecCause, SpecLine, SpecLineId, Suspension, Title, Told, TrackerName, UnixMillis, Work,
    WorkId, WorkIdeas, WorkRef, WorkWait, WorkWaits,
};

/// A piece of work that is not done, with the question of a plume that waits on a person for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWork {
    pub work: Work,
    pub asked: Vec<AskedQuestion>,
    /// The messages of the thread after the one that started it.
    pub replies: u32,
    /// The last of the replies; not set while there are none.
    pub latest_reply: Option<ChatMessage>,
    /// The designer holding this work to write a reply now; not set when none does.
    pub designer: Option<PlumeName>,
    /// The latest version of each design made in this thread that waits for a person to sign it
    /// off.
    pub awaiting_sign_off: Vec<DesignVersion>,
}

/// What a person sees of a project: its open work with the questions waiting, and its chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectView {
    pub now: UnixMillis,
    pub project: Project,
    /// In the order the work was added.
    pub open: Vec<OpenWork>,
    /// Oldest first; of one piece of work when the view was filtered by it.
    pub messages: Vec<ChatMessage>,
    /// The decisions, proposals and sent items of each piece of work that has any.
    pub ideas: Vec<WorkIdeas>,
}

/// What a designer proposes in an answer in a work's chat, for a person to accept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Proposing {
    pub ruling: Option<Ruling>,
    /// With a ruling, each carries it out whatever decision it names.
    pub drafts: Vec<DraftItem>,
}

/// What accepting a proposal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    /// The decision it recorded. None if it proposed none, or an earlier accept recorded it.
    pub decision: Option<Decision>,
    /// The items it put on the board; none if an earlier accept already had.
    pub items: Vec<ItemName>,
}

/// A project with the work of it that is not done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectOpen {
    pub project: Project,
    /// In the order the work was added.
    pub open: Vec<OpenWork>,
}

/// Every project with its open work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectList {
    pub now: UnixMillis,
    /// Ordered by id.
    pub projects: Vec<ProjectOpen>,
}

/// What archiving did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Archival {
    /// All of the work was put away.
    Done,
    /// A plume waits on a person for each of these, so nothing was put away. Archive again, saying
    /// so is meant, to archive them anyway.
    Waiting(Vec<WorkId>),
}

/// One line about a piece of work a designer is not answering in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherWork {
    pub id: WorkId,
    pub label: Title,
}

/// What a designer needs to answer in one piece of work: its decisions, messages, items and open
/// questions, and a line for each other piece of work that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkBrief {
    pub project: Project,
    pub work: Work,
    /// In the order they were recorded.
    pub decisions: Vec<Decision>,
    /// Oldest first.
    pub messages: Vec<ChatMessage>,
    /// The board items sent from the work, with where each stands.
    pub items: Vec<FeatureItem>,
    /// The questions about those items that are not settled, and the one the work waits on.
    pub questions: Vec<Question>,
    /// In the order the work was added.
    pub others: Vec<OtherWork>,
}

impl WorkBrief {
    /// Whether the last message is the rule's that wakes Aerie, not a person's.
    pub fn woken_by_rule(&self) -> bool {
        self.messages
            .last()
            .is_some_and(|last| last.by.as_str() == plumage_kernel::AERIE_WAKER)
    }
}

/// An idea from an issue, as a person sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdeaView {
    pub number: u64,
    pub level: IdeaLevel,
    /// The title of the text a person wrote or approved; empty while there is none.
    pub title: String,
    /// The text now is not one a person wrote or approved, so nothing of it is acted on.
    pub held: bool,
    pub work: Option<WorkId>,
    pub told: Told,
    pub blocked_by: Vec<u64>,
    pub url: String,
}

/// Where a project's ideas come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdeaSourceView {
    pub host: IdeaHost,
    pub owner: TrackerName,
    pub repo: TrackerName,
    pub people: Vec<TrackerName>,
    pub connected_at: UnixMillis,
}

/// Where a project's ideas come from, if anywhere, and the ideas it has, by issue number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectIdeas {
    pub source: Option<IdeaSourceView>,
    pub ideas: Vec<IdeaView>,
}

/// Every answer the project part of the server can give, named by its `ErrorReason`.
#[derive(Debug, thiserror::Error)]
pub enum ProjectApiError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("the work has no proposal with this id")]
    ProposalNotFound,
    #[error("{by} already {} this proposal", if *.accepted { "took" } else { "put aside" })]
    ProposalHandled { by: PlumeName, accepted: bool },
    /// Something in the proposal has to change: a name on the board, an unknown need, no repo.
    #[error("the proposal was refused: {0}")]
    ProposalRefused(String),
    #[error("{by} is a designer or a plume; only a person may do this")]
    NotAPerson { by: PlumeName },
    /// The links would make a feature wait on itself, straight or through others; the message
    /// names the features of the loop.
    #[error("{0}")]
    WorkWaitLoop(String),
    #[error("others kept writing in the chat; try again")]
    Contended,
    #[error("the work is not held by this designer: {}", .by.as_ref().map_or_else(|| "nobody holds it".to_owned(), |by| format!("{by} answers in it")))]
    NotHeld { by: Option<PlumeName> },
    #[error("a person turned off {} for this project, so Aerie may not do it by itself", .kind.title())]
    AerieTurnedOff { kind: AerieKind },
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error(
        "the brain refused what the removal keeps, or has no repo with merged work to keep it under; nothing was removed"
    )]
    BrainRefused,
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server is older than the project service")]
    Unimplemented,
    #[error("could not reach the server")]
    Unreachable(#[source] Fault),
    #[error("the server answered in a way this client does not understand")]
    BadResponse(#[source] Fault),
}

/// The project service on the server: one chat for each project, every message filed under a piece
/// of its work. Implemented over gRPC in `client/adapters/api`.
pub trait ProjectApi: Send + Sync {
    /// The project's open work with the questions waiting, and its chat, whole or of one piece of
    /// work. Archived work and its messages are left out unless `archived` asks for them.
    fn read_project(
        &self,
        project: &ProjectId,
        only: Option<&WorkId>,
        archived: bool,
    ) -> impl Future<Output = Result<ProjectView, ProjectApiError>> + Send;

    /// Says something in the project's chat, filed under `work`, with the pictures attached. Without work, it starts a new
    /// thread, and the designer answers there and gives it a title.
    fn say_in_project(
        &self,
        project: &ProjectId,
        work: Option<&WorkId>,
        by: &PlumeName,
        text: &Prose,
        images: &[ChatImage],
    ) -> impl Future<Output = Result<ChatMessage, ProjectApiError>> + Send;

    /// Says something in the thread of `work`, answering `question` when it still waits there and
    /// the oldest question that waits there when none is named. Stores that cannot tell questions
    /// apart say it as `say_in_project` does.
    fn reply_in_project(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        text: &Prose,
        images: &[ChatImage],
        _question: Option<&QuestionId>,
    ) -> impl Future<Output = Result<ChatMessage, ProjectApiError>> + Send {
        self.say_in_project(project, Some(work), by, text, images)
    }

    /// Every project with its open work and the questions waiting on a person for it. Archived work
    /// is left out unless `archived` asks for it.
    fn list_projects(
        &self,
        archived: bool,
    ) -> impl Future<Output = Result<ProjectList, ProjectApiError>> + Send;

    /// Puts work away, all or none, keeping its messages and decisions. Work a plume waits on a
    /// person for is named and nothing is put away, unless `anyway` is set.
    fn archive_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
        anyway: bool,
    ) -> impl Future<Output = Result<Archival, ProjectApiError>> + Send;

    /// Joins the thread `from` into the thread `into`: all of its messages, decisions, proposals
    /// and items move over in time order, and `from` is gone.
    fn join_work(
        &self,
        project: &ProjectId,
        from: &WorkId,
        into: &WorkId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Brings archived work back, all or none, as it was.
    fn restore_work(
        &self,
        project: &ProjectId,
        work: &[WorkId],
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Starts a project; its id is made from the title.
    fn start_project(
        &self,
        title: &Title,
    ) -> impl Future<Output = Result<Project, ProjectApiError>> + Send;

    /// Removes the work with its messages once a summary of it is in the brain. The server chooses
    /// where and as whom that is written.
    fn remove_work(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Removes the project once its decisions and a summary of it are in the brain.
    fn remove_project(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Gives the designer the one piece of work it answers in now, held on a lease: the one it
    /// holds, or else the one that waited longest. None if nothing waits.
    fn take_chat_reply(
        &self,
        designer: &Assignee,
    ) -> impl Future<Output = Result<Option<WorkBrief>, ProjectApiError>> + Send;

    /// Renews the designer's hold on the work, or lets go of it so that another designer may take
    /// it.
    fn keep_chat_reply(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        let_go: bool,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// The designer that holds the work answers in its chat, which clears the mark that the work
    /// waits for the designer. A thread without a title is first given the title `filing` names, and the
    /// answer goes there. What it proposes is kept for a person to accept.
    fn answer_chat_reply(
        &self,
        project: &ProjectId,
        work: &WorkId,
        plume: &PlumeName,
        text: &Prose,
        filing: Option<&ChatFiling>,
        proposing: &Proposing,
    ) -> impl Future<Output = Result<ChatMessage, ProjectApiError>> + Send;

    /// A person takes what a designer proposed: its decision is recorded under their name and its
    /// drafts go on the board linked to it, all or none. Taking it again changes nothing.
    fn accept_chat_proposal(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<Accepted, ProjectApiError>> + Send;

    /// A person puts aside what a designer proposed. Doing it again changes nothing.
    fn discard_chat_proposal(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// What a designer needs to answer in one piece of work, without taking it.
    fn read_work_brief(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<WorkBrief, ProjectApiError>> + Send;

    /// Every version of every design of the project, by name and then version.
    fn list_designs(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<DesignVersion>, ProjectApiError>> + Send;

    /// One version of a design with its page, exactly as it was kept.
    fn read_design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> impl Future<Output = Result<KeptDesign, ProjectApiError>> + Send;

    /// The versions of the project's designs that have a preview, picture or failure.
    fn list_previewed(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<Previewed>, ProjectApiError>> + Send;

    /// What was made of one version of a design: its picture, or why there is none.
    fn read_design_preview(
        &self,
        project: &ProjectId,
        name: &Line,
        version: u32,
    ) -> impl Future<Output = Result<DesignPreview, ProjectApiError>> + Send;

    /// Keeps what was made of one version of a design: its picture, or why there is none. Keeping
    /// another for the same version replaces it.
    fn keep_design_preview(
        &self,
        project: &ProjectId,
        preview: &DesignPreview,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// `by` signs off one version of a design, or its latest if `version` is not given, in place of
    /// the version signed off before. Refused with `NotAPerson` unless `by` is a person.
    fn sign_off_design(
        &self,
        project: &ProjectId,
        name: &Line,
        version: Option<u32>,
        by: &PlumeName,
    ) -> impl Future<Output = Result<SignOff, ProjectApiError>> + Send;

    /// The sign-off of each design of the project that has one.
    fn list_sign_offs(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<Vec<SignOff>, ProjectApiError>> + Send;

    /// Adds a line to the work's spec, saying what caused it. Refused with `InvalidFields` if the
    /// cause does not exist.
    fn write_spec_line(
        &self,
        project: &ProjectId,
        work: &WorkId,
        by: &PlumeName,
        text: &Line,
        cause: &SpecCause,
    ) -> impl Future<Output = Result<SpecLine, ProjectApiError>> + Send;

    /// Rewrites a spec line because an answer or a failed check changed what is built. The old
    /// wording is kept and the new one links its cause.
    fn rewrite_spec_line(
        &self,
        project: &ProjectId,
        line: &SpecLineId,
        by: &PlumeName,
        text: &Line,
        cause: &SpecCause,
    ) -> impl Future<Output = Result<SpecLine, ProjectApiError>> + Send;

    /// The work's spec as it is now, with who gave each answer behind a rewrite and what was built
    /// differently. Work from before specs were kept has no lines.
    fn read_spec(
        &self,
        project: &ProjectId,
        work: &WorkId,
    ) -> impl Future<Output = Result<Spec, ProjectApiError>> + Send;

    /// A plume says it built `line` differently. It is kept with the decision that agreed to it or
    /// the question the plume asked about it.
    fn report_built_differently(
        &self,
        project: &ProjectId,
        item: &ItemName,
        by: &PlumeName,
        line: &SpecLineId,
        how: &Line,
        settled: &Settlement,
    ) -> impl Future<Output = Result<BuiltDifferently, ProjectApiError>> + Send;

    /// Says that the feature `wait.work` waits for `wait.needs` to merge first, in the same
    /// project or another. Refused with `WorkWaitLoop` if that would make a feature wait on
    /// itself. Saying it again changes nothing.
    fn add_work_wait(
        &self,
        wait: &WorkWait,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Says that a feature no longer waits for another. Refused with `InvalidFields` if it did
    /// not.
    fn remove_work_wait(
        &self,
        wait: &WorkWait,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Names the GitHub repo or GitLab project the project's ideas come from and the people whose issues and labels
    /// count there. Issues open now come in as Keep. Refused with `NotAPerson` for a plume or a
    /// designer, and with `InvalidFields` for no people.
    fn connect_ideas(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        host: IdeaHost,
        owner: &TrackerName,
        repo: &TrackerName,
        people: &[TrackerName],
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Stops the project taking ideas in. Refused with `InvalidFields` if it took none.
    fn disconnect_ideas(
        &self,
        by: &PlumeName,
        project: &ProjectId,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Sets how far an idea goes. Refused with `InvalidFields` for an issue that is no idea of the
    /// project.
    fn set_idea_level(
        &self,
        by: &PlumeName,
        project: &ProjectId,
        number: u64,
        level: IdeaLevel,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// Where the project's ideas come from and the ideas it has.
    fn read_ideas(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<ProjectIdeas, ProjectApiError>> + Send;

    /// What a feature waits on and what waits on it, in any project.
    fn read_work_waits(
        &self,
        feature: &WorkRef,
    ) -> impl Future<Output = Result<WorkWaits, ProjectApiError>> + Send;

    /// The project's merge gates in order, with every change made to them.
    fn merge_gates(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<ProjectGates, ProjectApiError>> + Send;

    /// Makes one change to the project's gates for `by`, and keeps who made it and when. Refused
    /// with `NotAPerson` for a plume, and with `InvalidFields` for a change the gates' rules
    /// forbid, such as removing one of the first three.
    fn change_merge_gates(
        &self,
        project: &ProjectId,
        change: GateChange,
        by: &PlumeName,
    ) -> impl Future<Output = Result<ProjectGates, ProjectApiError>> + Send;

    /// Puts the project aside for `by`, so that no plume takes work of it. What is being done is
    /// handed in first, unless `ends_sessions`. Refused with `NotAPerson` for a plume.
    fn suspend_project(
        &self,
        project: &ProjectId,
        by: &PlumeName,
        ends_sessions: bool,
    ) -> impl Future<Output = Result<Suspended, ProjectApiError>> + Send;

    /// Takes the project up again. Returns the suspension that ended, or `None` if there was none.
    fn unsuspend_project(
        &self,
        project: &ProjectId,
        by: &PlumeName,
    ) -> impl Future<Output = Result<Option<Suspension>, ProjectApiError>> + Send;

    /// What Aerie did by itself in the project, newest first, with the kinds a person turned off.
    fn read_aerie(
        &self,
        project: &ProjectId,
    ) -> impl Future<Output = Result<ProjectAerie, ProjectApiError>> + Send;

    /// Turns one kind of what Aerie does by itself off for the project, or allows it again, for
    /// `by`. Refused with `NotAPerson` for a plume or a designer.
    fn set_aerie_allowed(
        &self,
        project: &ProjectId,
        kind: AerieKind,
        allowed: bool,
        by: &PlumeName,
    ) -> impl Future<Output = Result<AerieSwitches, ProjectApiError>> + Send;

    /// Sets how many sessions of Aerie the project allows in a day, for `by`; zero allows none.
    /// Refused with `NotAPerson` for a plume or a designer. Gives the limit now set.
    fn set_aerie_limit(
        &self,
        project: &ProjectId,
        wakes_a_day: u32,
        by: &PlumeName,
    ) -> impl Future<Output = Result<u32, ProjectApiError>> + Send;

    /// Keeps what Aerie did by itself. Refused with `AerieTurnedOff` when a person turned that kind
    /// off for the project.
    fn record_aerie_act(
        &self,
        project: &ProjectId,
        act: &AerieAct,
    ) -> impl Future<Output = Result<(), ProjectApiError>> + Send;

    /// The gates an item must pass: those of the project whose chat sent it, or the standard five.
    fn item_merge_gates(
        &self,
        item: &ItemName,
    ) -> impl Future<Output = Result<MergeGates, ProjectApiError>> + Send;
}

/// A project's suspension, and whether it began with this request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suspended {
    pub suspension: Suspension,
    pub began: bool,
}

/// What Aerie did by itself in a project, newest first, and the kinds a person turned off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectAerie {
    pub switches: AerieSwitches,
    pub acts: Vec<AerieAct>,
}

/// A project's gates and every change made to them, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectGates {
    pub gates: MergeGates,
    pub changes: Vec<GateRecord>,
}
