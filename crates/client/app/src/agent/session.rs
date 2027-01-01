use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use plumage_client_domain::{CardState, ItemDetail};
use plumage_kernel::{
    BrainEntry, BranchName, ChatFiling, CommitId, Craft, Decision, DesignWait, EntryName, ItemName,
    KeptDesign, Line, PlumeName, Prose, Question, QuestionId, ReleaseReason, Remark, RepoName,
    Results, ResultsError, Settled, Settling, Stage as QuestionStage, Statement, Tag, UnixMillis,
    Verdict, WorkId,
};

use super::assignment::{Assignment, Beginning, Finished, Job, Parent, ReadCheckout, SignedDesign};
use super::chat::ChatJob;
use super::wording;
use crate::crossing;
use crate::{
    ActOnClaimError, AddItemError, AskQuestionError, Asking, AssignItemError, Assigned, Assignee,
    BoardActions, BoardApi, BoardApiError, BrainApi, BrainApiError, BrainBriefQuery, BriefBrain,
    CheckoutError, ClaimAction, Clock, DesignOrder, Draft, Freshness, JudgeItemError, Judgement,
    Leftovers, LoadBoardError, Needed, Opening, Place, PrepareError, Prepared, ProgramFinder,
    ProgressNote, Proposing, ReachError, ReadOrder, RepoSource, ReportStatusError, ResumeError,
    ReviewError, ReviewOrder, SaveError, SaveProgressError, SavedKind, SavedWork, ShowItemError,
    SplitItemError, Splitting, StartFrom, StatusSaid, Submission, SubmitItemError, WaitingOnPerson,
    WithdrawQuestionError, WorkBrief, WorkOrder, Workspaces, full_reason,
};

/// The plume a session is for, the repo it works in, and every repo its roost has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub plume: PlumeName,
    pub tags: Vec<Tag>,
    /// The repo of the item the roost took for the plume, which the workspace holds.
    pub repo: RepoSource,
    /// Where items may come from, and what they may read.
    pub repos: Vec<RepoSource>,
    /// The model this plume runs on, recorded in brain commits when known.
    pub model: Option<Line>,
    /// What the plume works with, recorded on every item it is given.
    pub craft: Option<Craft>,
}

impl Seat {
    pub(super) fn assignee(&self) -> Assignee {
        Assignee {
            plume: self.plume.clone(),
            repos: self.repos.iter().map(|one| one.name.clone()).collect(),
            tags: self.tags.clone(),
            craft: self.craft.clone(),
        }
    }
}

/// How a session stands, for whoever runs it.
#[derive(Debug, Clone)]
pub enum Standing {
    /// `whoami` was never called.
    NothingAsked,
    /// `whoami` was called, but the server could not be used.
    Unanswered {
        why: String,
    },
    NoWork,
    Working {
        item: ItemName,
        /// Set when the server could not be used for the agent's last call, so a turn that ends
        /// now is not the agent's doing.
        unheard: Option<String>,
        /// Set when the last thing the agent did was to save a handoff, so that it may stop.
        handed_off: bool,
    },
    /// The plume still holds the item, which still has to be checked.
    Submitted {
        item: ItemName,
        summary: Prose,
    },
    /// The verification is done and the plume holds nothing any more.
    Judged {
        item: ItemName,
        verdict: Verdict,
    },
    /// The agent could not do the item and gave it back.
    GaveUp {
        item: ItemName,
        why: Prose,
    },
    /// The item was broken into smaller ones. It is no longer the plume's, and waits for them.
    Split {
        item: ItemName,
        parts: Vec<ItemName>,
    },
    /// A person has to decide something. The item is no longer the plume's, and waits.
    Asked {
        item: ItemName,
        question: QuestionId,
    },
    /// The agent was told to stop before it started.
    WorkspaceFailed {
        item: ItemName,
        problem: Arc<WorkspaceProblem>,
        /// Set when giving the item back failed too, so the plume may hold it until its claim
        /// lapses.
        not_released: Option<Arc<ActOnClaimError>>,
        /// Set when the problem could not be added to the item's progress log.
        not_logged: Option<Arc<SaveProgressError>>,
    },
    /// The item's files could not be fetched. Nothing is wrong with the item, so the plume keeps
    /// it, and any work on it, for another session.
    RemoteUnreachable {
        item: ItemName,
        why: String,
    },
    /// The server said the plume no longer holds the item.
    ClaimLost {
        item: ItemName,
    },
    /// A designer's agent was given the work it answers in and has not answered yet.
    Chatting {
        work: WorkId,
    },
    /// The designer's answer is written down, for the roost to put in the work's chat.
    Answered {
        work: WorkId,
        text: Prose,
        /// Where a message written without naming work goes, before the answer is written there.
        filing: Option<ChatFiling>,
        proposing: Box<Proposing>,
        /// What the person decided, settled when the answer is written.
        settling: Option<Box<Settling>>,
    },
}

/// A workspace for an item could not be made ready.
#[derive(Debug, thiserror::Error)]
pub enum WorkspaceProblem {
    #[error("the workspace could not be handed back")]
    NotResumed(#[source] ResumeError),
    #[error("the workspace could not be prepared")]
    NotPrepared(#[source] PrepareError),
    #[error("the commit to verify could not be checked out")]
    NotReviewable(#[source] ReviewError),
    #[error("the work to verify has no final commit")]
    NothingToReview,
    /// The roost made the workspace ready for another repo.
    #[error("the item is in {repo}, and this session's workspace holds {holds}")]
    OtherRepo { repo: RepoName, holds: RepoName },
    #[error("this roost has no repo {0} to read")]
    UnknownRepo(RepoName),
    #[error("{repo} could not be checked out to read")]
    NotReadable {
        repo: RepoName,
        #[source]
        source: CheckoutError,
    },
    #[error("no version of the design {} of {} is signed off", .0.name, .0.project)]
    DesignNotSigned(DesignWait),
    #[error("the signed-off design could not be read")]
    DesignNotReadable(#[source] BoardApiError),
    #[error("the signed-off design could not be put beside the work")]
    DesignNotPut(#[source] CheckoutError),
}

impl WorkspaceProblem {
    /// Why the item's files could not be fetched, if that is all that was in the way.
    pub fn unreachable_remote(&self) -> Option<&str> {
        match self {
            Self::NotPrepared(
                PrepareError::RemoteUnreachable(why) | PrepareError::LargeFiles(why),
            )
            | Self::NotReviewable(
                ReviewError::RemoteUnreachable(why) | ReviewError::LargeFiles(why),
            )
            | Self::NotReadable {
                source: CheckoutError::RemoteUnreachable(why) | CheckoutError::LargeFiles(why),
                ..
            } => Some(why),
            Self::NotPrepared(_)
            | Self::NotReviewable(_)
            | Self::NotResumed(_)
            | Self::NotReadable { .. }
            | Self::NothingToReview
            | Self::OtherRepo { .. }
            | Self::UnknownRepo(_)
            | Self::DesignNotSigned(_)
            | Self::DesignNotReadable(_)
            | Self::DesignNotPut(_) => None,
        }
    }

    /// Why a person has to look at the workspace before the plume can use it again.
    pub fn damage(&self) -> Option<&str> {
        match self {
            Self::NotResumed(ResumeError::Damaged(what))
            | Self::NotPrepared(PrepareError::NotSaved(SaveError::Damaged(what)))
            | Self::NotReviewable(ReviewError::NotSaved(SaveError::Damaged(what))) => Some(what),
            Self::NotResumed(_)
            | Self::NotPrepared(_)
            | Self::NotReviewable(_)
            | Self::NothingToReview
            | Self::OtherRepo { .. }
            | Self::UnknownRepo(_)
            | Self::NotReadable { .. }
            | Self::DesignNotSigned(_)
            | Self::DesignNotReadable(_)
            | Self::DesignNotPut(_) => None,
        }
    }
}

/// A session cannot start.
#[derive(Debug, thiserror::Error)]
pub enum OpenSessionError {
    #[error("could not find out what the plume holds")]
    Board(#[source] LoadBoardError),
    #[error("the folder to start in could not be made ready")]
    Workspace(#[source] PrepareError),
}

/// The answer to `whoami`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whoami {
    Assigned(Box<Assignment>),
    NoWork,
    WorkspaceFailed(ItemName),
    /// The plume keeps the item, but this session cannot work on it.
    RemoteUnreachable(ItemName),
    /// The session's one item is behind it.
    Done,
    /// The plume is the designer of a piece of work and answers in its chat.
    Chat(Box<ChatJob>),
}

/// `whoami` has no answer yet. Asking again is safe.
#[derive(Debug, thiserror::Error)]
pub enum WhoamiError {
    #[error("the board could not say which item is yours")]
    Assigning(#[source] AssignItemError),
    #[error("your claim could not be renewed")]
    Renewing(#[source] ActOnClaimError),
    #[error("your item could not be read")]
    Reading(#[source] ShowItemError),
    #[error("the brain could not be read")]
    Brain(#[source] BrainApiError),
}

/// Notes for whoever works on the item next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handoff {
    pub done: Prose,
    pub learned: Option<Prose>,
    pub left: Option<Prose>,
}

/// A builder's answer for one point its work will be judged on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PointAnswer {
    /// The point's number in the list `The verifier will judge`, counted from 1.
    pub point: usize,
    /// How the work meets it.
    pub met: Prose,
    /// The test that shows it, or why there is none.
    pub test: Prose,
}

/// How an agent breaks its item into smaller work items, and what it leaves for whoever carries on
/// with the item once they are done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Division {
    pub parts: Vec<Draft>,
    pub note: Handoff,
}

/// What an agent wants a person to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inquiry {
    pub statement: Statement,
    pub so_far: Option<Prose>,
}

/// What happened to the files when a note was saved.
#[derive(Debug)]
pub enum FilesKept {
    On(BranchName),
    /// There was nothing that is not already kept elsewhere.
    NothingNew,
    /// They are still in the workspace only.
    Failed(SaveError),
    /// A verifier's files are never kept.
    ThrownAway,
}

/// A handoff note was not saved.
#[derive(Debug, thiserror::Error)]
pub enum SaveHandoffError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's item is behind it")]
    SessionOver,
    #[error("the plume no longer holds the item")]
    ClaimLost,
    #[error("the note was not saved")]
    NotSaved(#[source] SaveProgressError),
}

/// A status was not kept.
#[derive(Debug, thiserror::Error)]
pub enum SayStatusError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's item is behind it")]
    SessionOver,
    #[error("the plume no longer holds the item")]
    ClaimLost,
    #[error("the status was not kept")]
    NotKept(#[source] ReportStatusError),
}

/// Work was not submitted.
#[derive(Debug, thiserror::Error)]
pub enum SubmitWorkError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's item is behind it")]
    SessionOver,
    #[error("the plume no longer holds the item")]
    ClaimLost,
    #[error("the files could not be saved")]
    FilesNotSaved(#[source] SaveError),
    /// What is on the disk may be half of a merge, which nobody can check.
    #[error("a merge is still open in the workspace")]
    MergeOpen,
    /// The files may not belong to the work, and the plume did not say that they do.
    #[error("{} files are not committed", files.len())]
    Uncommitted { files: Vec<String> },
    /// The default branch changed files that the work changes too, and the work does not have
    /// them yet, so merging the work there would conflict.
    #[error("the default branch changed {} of the files you changed", files.len())]
    MainMoved {
        files: Vec<String>,
        default: CommitId,
    },
    /// The final commit changes nothing over where the work branched from the default branch.
    #[error("the work changes nothing over the default branch")]
    NothingChanged,
    #[error("what the default branch changed could not be read")]
    NotReached(#[source] ReachError),
    #[error("a verifier submits a verdict: pass or fail")]
    VerdictMissing,
    #[error("a builder has no verdict to give")]
    VerdictNotYours,
    /// A person still has to decide, so what was built is a guess.
    #[error("{question} is still open")]
    QuestionOpen { question: QuestionId },
    #[error("the submission was not recorded")]
    NotRecorded(#[source] SubmitItemError),
    #[error("the verdict was not recorded")]
    NotJudged(#[source] JudgeItemError),
    /// Trying again will not help.
    #[error("the verdict was refused")]
    VerdictRefused(#[source] JudgeItemError),
    /// The item has points the verifier will judge, and the builder gave no answer for some.
    #[error("{} points to be judged have no answer", points.len())]
    PointsMissing { points: Vec<(usize, Line)> },
    /// A verifier's results leave a point out, give one that is not there, or say otherwise than
    /// the verdict. Nothing is lost: it may submit again.
    #[error("{0}")]
    ResultsRefused(ResultsError),
    /// The work names no checks, so none of those its repo expects ever ran on it.
    #[error("the work ran none of its repo's checks, so it cannot pass")]
    Unchecked,
}

/// A question was not put to a person.
#[derive(Debug, thiserror::Error)]
pub enum AskPersonError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's item is behind it")]
    SessionOver,
    #[error("the plume no longer holds the item")]
    ClaimLost,
    /// Whoever carries on with the answer would have to start over.
    #[error("the files could not be saved")]
    FilesNotSaved(#[source] SaveError),
    /// The question that was to be explained needs nothing more.
    #[error("{by} settled the question meanwhile")]
    Settled { by: PlumeName },
    /// A person reads it at a glance, so it has to be said shorter, with the detail left for
    /// when they want more context.
    #[error("the question and why it matters are over {max} characters together")]
    TooLong { max: usize },
    #[error("the question was not recorded")]
    NotAsked(#[source] AskQuestionError),
}

/// An item was not split.
#[derive(Debug, thiserror::Error)]
pub enum SplitWorkError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's item is behind it")]
    SessionOver,
    #[error("a verifier judges the work it was given and splits nothing")]
    Verifier,
    #[error("the plume no longer holds the item")]
    ClaimLost,
    /// Whoever carries on with the item would have to start over.
    #[error("the files could not be saved")]
    FilesNotSaved(#[source] SaveError),
    /// Nothing changed on the board. The parts have to change before they are sent again.
    #[error("the split was refused")]
    Refused(#[source] SplitItemError),
    #[error("the split was not recorded")]
    NotSplit(#[source] SplitItemError),
}

/// An item was not suggested.
#[derive(Debug, thiserror::Error)]
pub enum SuggestWorkError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's item is behind it")]
    SessionOver,
    /// What was suggested has to change before it is sent again.
    #[error("the suggestion was refused")]
    Refused(#[source] AddItemError),
    #[error("the suggestion was not recorded")]
    NotSuggested(#[source] AddItemError),
}

/// A question was not taken back.
#[derive(Debug, thiserror::Error)]
pub enum WithdrawError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's item is behind it")]
    SessionOver,
    #[error("this session has no question to explain")]
    NothingToExplain,
    #[error("the plume no longer holds the item")]
    ClaimLost,
    #[error("{by} settled the question meanwhile")]
    Settled { by: PlumeName },
    #[error("that the question needs no answer was not recorded")]
    NotWithdrawn(#[source] WithdrawQuestionError),
}

/// An item was not given back.
#[derive(Debug, thiserror::Error)]
pub enum GiveBackError {
    #[error("this session has no item yet")]
    NoItemYet,
    #[error("this session's item is behind it")]
    SessionOver,
    #[error("the plume no longer holds the item")]
    ClaimLost,
    #[error("the reason was not saved")]
    ReasonNotSaved(#[source] SaveProgressError),
    #[error("the item was not given back")]
    NotReleased(#[source] ActOnClaimError),
}

#[derive(Debug)]
pub(super) enum Stage {
    Waiting(Standing),
    Working {
        assignment: Box<Assignment>,
        unheard: Option<String>,
        handed_off: bool,
    },
    Over(Standing),
}

const MOST_EARLIER_WORK: usize = 5;
const MOST_REWORKS: u32 = 16;
const BRIEF_BRAIN_LIMIT: usize = 12;

enum NoItem {
    Yet,
    Anymore,
}

/// Notices when the plume has said nothing about how it is going for longer than a limit.
pub(super) struct StatusWatch {
    now: Arc<dyn Fn() -> UnixMillis + Send + Sync>,
    limit: Duration,
    last_said: Option<UnixMillis>,
}

impl fmt::Debug for StatusWatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StatusWatch")
            .field("limit", &self.limit)
            .field("last_said", &self.last_said)
            .finish_non_exhaustive()
    }
}

impl StatusWatch {
    pub(super) fn said(&mut self) {
        self.last_said = Some((self.now)());
    }

    /// How long ago the status was said, when that is past the limit. Asking again starts the
    /// wait over, so the plume is reminded once per limit and not on every call.
    pub(super) fn stale_for(&mut self) -> Option<Duration> {
        let now = (self.now)();
        let age = now.since(self.last_said?);
        (age > self.limit).then(|| {
            self.last_said = Some(now);
            age
        })
    }
}

/// One agent session of one plume, which works on at most one item.
///
/// Every call takes the session exclusively, so two tool calls that arrive together are answered
/// one after the other and the second sees what the first did. Run each call to its end: one that
/// is dropped halfway may have changed the board without the session knowing.
#[derive(Debug)]
pub struct AgentSession<B, W> {
    pub(super) board: B,
    pub(super) workspaces: W,
    pub(super) seat: Seat,
    folder: PathBuf,
    pub(super) stage: Stage,
    unrecorded: Vec<Leftovers>,
    /// Set for a designer's session that answers in the chat of one piece of work.
    pub(super) chatting: Option<Box<WorkBrief>>,
    pub(super) known: String,
    /// What waits on the person about the items of the thread a designer answers in.
    pub(super) waiting: Vec<WaitingOnPerson>,
    /// How current the folder a designer reads is.
    pub(super) freshness: Freshness,
    /// Tells a command a designer proposes as a check from a sentence. Unset, nothing is refused.
    pub(super) programs: Option<Arc<dyn ProgramFinder>>,
    pub(super) watch: Option<StatusWatch>,
    /// Brain entries shown to or written by this session, kept as bases for later edits.
    pub(super) seen_entries: BTreeMap<EntryName, BrainEntry>,
}

impl<B: BoardApi, W: Workspaces> AgentSession<B, W> {
    /// Makes the plume's folder ready for a harness to start in. Work on an item the plume still
    /// holds is left in it.
    pub async fn open(board: B, workspaces: W, seat: Seat) -> Result<Self, OpenSessionError> {
        let view = BoardActions { api: &board }
            .load()
            .await
            .map_err(OpenSessionError::Board)?;
        let holding = view
            .columns
            .into_iter()
            .flat_map(|column| column.cards)
            .find(|card| {
                matches!(&card.state, CardState::Claimed { plume, .. } if *plume == seat.plume)
            })
            .map(|card| card.name);
        let opening = Opening {
            plume: seat.plume.clone(),
            repo: seat.repo.clone(),
            holding,
        };
        let folder = workspaces
            .open(&opening)
            .await
            .map_err(OpenSessionError::Workspace)?;
        Ok(Self {
            board,
            workspaces,
            seat,
            folder,
            stage: Stage::Waiting(Standing::NothingAsked),
            unrecorded: Vec::new(),
            chatting: None,
            freshness: Freshness::Latest,
            programs: None,
            watch: None,
            seen_entries: BTreeMap::new(),
            known: String::new(),
            waiting: Vec::new(),
        })
    }

    /// A designer's session, which answers in the chat of one piece of work. Its folder is a fresh
    /// checkout to read, made beforehand, which nothing is kept from.
    pub fn chatting(
        board: B,
        workspaces: W,
        seat: Seat,
        folder: PathBuf,
        brief: WorkBrief,
    ) -> Self {
        Self {
            board,
            workspaces,
            seat,
            folder,
            stage: Stage::Waiting(Standing::NothingAsked),
            unrecorded: Vec::new(),
            chatting: Some(Box::new(brief)),
            freshness: Freshness::Latest,
            programs: None,
            watch: None,
            seen_entries: BTreeMap::new(),
            known: String::new(),
            waiting: Vec::new(),
        }
    }

    /// Gives a designer's session what waits on the person about the items of its thread: each
    /// question, approval or work builders gave back, with what the builders handed over.
    #[must_use]
    pub fn waiting_on_person(mut self, waiting: Vec<WaitingOnPerson>) -> Self {
        self.waiting = waiting;
        self
    }

    /// Gives a designer's session what Plumage knows that fits the message and the project.
    #[must_use]
    pub fn knowing(mut self, known: String) -> Self {
        self.known = known;
        self
    }

    /// Records the brain entries a designer was told of, so that a fact it writes under one of
    /// their names replaces that entry instead of being merged with it.
    #[must_use]
    pub fn seeing(mut self, entries: Vec<BrainEntry>) -> Self {
        for entry in entries {
            self.seen_entries.insert(entry.name.clone(), entry);
        }
        self
    }

    /// Tells a designer's session that its folder is not the latest default branch.
    #[must_use]
    pub fn reading(mut self, freshness: Freshness) -> Self {
        self.freshness = freshness;
        self
    }

    /// Has a designer's proposed checks refused when they name no program these find.
    #[must_use]
    pub fn checking_with(mut self, programs: Arc<dyn ProgramFinder>) -> Self {
        self.programs = Some(programs);
        self
    }

    /// Has answers carry a reminder to call `status` once the last one is older than `limit`.
    /// Nothing is said while the plume has not given a status at all.
    #[must_use]
    pub fn reminding_after(mut self, clock: impl Clock + 'static, limit: Duration) -> Self {
        self.watch = Some(StatusWatch {
            now: Arc::new(move || clock.now()),
            limit,
            last_said: None,
        });
        self
    }

    /// Where to start the harness. The item's files appear here when it calls `whoami`.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn standing(&self) -> Standing {
        match &self.stage {
            Stage::Waiting(standing) | Stage::Over(standing) => standing.clone(),
            Stage::Working {
                assignment,
                unheard,
                handed_off,
            } => Standing::Working {
                item: assignment.item.card.name.clone(),
                unheard: unheard.clone(),
                handed_off: *handed_off,
            },
        }
    }

    /// Work found in the workspace that could not be noted on the item it came from, mostly
    /// because the plume no longer holds that item. Show it to a person.
    pub fn unrecorded_leftovers(&self) -> &[Leftovers] {
        &self.unrecorded
    }

    /// Gives the agent its item, claiming one if the plume holds none, with its files in place.
    pub async fn whoami(&mut self) -> Result<Whoami, WhoamiError>
    where
        B: BrainApi,
    {
        match &self.stage {
            Stage::Over(_) => Ok(Whoami::Done),
            Stage::Working { assignment, .. } => {
                let item_name = assignment.item.card.name.clone();
                let read = BoardActions { api: &self.board }
                    .show(&item_name)
                    .await
                    .map_err(WhoamiError::Reading);
                let fresh_item = match read {
                    Ok(item) => item,
                    Err(error) => {
                        if let Stage::Working {
                            unheard,
                            handed_off,
                            ..
                        } = &mut self.stage
                        {
                            *handed_off = false;
                            *unheard = Some(full_reason(&error));
                        }
                        return Err(error);
                    }
                };
                let query = match &self.stage {
                    Stage::Working { assignment, .. } => match &assignment.job {
                        Job::Verify { work, .. } => {
                            brief_query(&fresh_item, Some(work), &self.seat.repo.name)
                        }
                        Job::Build { .. } => brief_query(&fresh_item, None, &self.seat.repo.name),
                    },
                    Stage::Waiting(_) | Stage::Over(_) => {
                        brief_query(&fresh_item, None, &self.seat.repo.name)
                    }
                };
                let brain = self.read_brief_brain(&query).await?;
                let crossings =
                    crossing::around(&self.board, &self.workspaces, &self.place(), &fresh_item)
                        .await;
                if let Stage::Working {
                    assignment,
                    unheard,
                    handed_off,
                } = &mut self.stage
                {
                    *handed_off = false;
                    *unheard = None;
                    assignment.item = fresh_item;
                    let item = &assignment.item;
                    assignment
                        .answered
                        .retain(|known| known.item != item.card.name);
                    assignment.answered.extend(answered_in(&item.questions));
                    if let Some(decision) = &item.decision {
                        assignment.decision = Some(decision.clone());
                    }
                    assignment.brain = brain;
                    assignment.crossings = crossings;
                    if let Job::Build {
                        beginning,
                        conflicts,
                        unmerged,
                        ..
                    } = &mut assignment.job
                    {
                        match beginning {
                            Beginning::WithoutSavedWork(_) => {}
                            Beginning::Fresh
                            | Beginning::Resumed
                            | Beginning::Continued(_)
                            | Beginning::Reworking(_) => {
                                *beginning = Beginning::Resumed;
                            }
                        }
                        conflicts.clear();
                        unmerged.clear();
                    }
                    return Ok(Whoami::Assigned(assignment.clone()));
                }
                Ok(Whoami::Done)
            }
            Stage::Waiting(_) => {
                let taken = self.take_item().await;
                if let Err(error) = &taken {
                    self.stage = Stage::Waiting(Standing::Unanswered {
                        why: full_reason(error),
                    });
                }
                taken
            }
        }
    }

    async fn read_brief_brain(&mut self, query: &BrainBriefQuery) -> Result<BriefBrain, WhoamiError>
    where
        B: BrainApi,
    {
        match self.board.brief_brain(query).await {
            Ok(brain) => {
                for matched in &brain.entries {
                    self.seen_entries
                        .insert(matched.entry.name.clone(), matched.entry.clone());
                }
                Ok(brain)
            }
            Err(BrainApiError::Unimplemented) => Ok(BriefBrain::default()),
            Err(error) => Err(WhoamiError::Brain(error)),
        }
    }

    async fn take_item(&mut self) -> Result<Whoami, WhoamiError>
    where
        B: BrainApi,
    {
        let assignee = self.seat.assignee();
        let card = BoardActions { api: &self.board }
            .assign_item(&assignee)
            .await
            .map_err(WhoamiError::Assigning)?;
        let Some(Assigned { card, issues }) = card else {
            self.stage = Stage::Waiting(Standing::NoWork);
            return Ok(Whoami::NoWork);
        };
        self.renew(&card.name).await?;
        let item = self.read(&card.name).await?;
        let parent = match &item.links.parent {
            Some(parent) => Some(Parent::of(self.read(parent).await?)),
            None => None,
        };
        let mut finished = Vec::new();
        let mut needs = Vec::new();
        for needed in &item.links.needs {
            let needed = self.read(needed).await?;
            let latest = self.latest_rework(&needed).await?;
            needs.extend(self.needed_here(&item, latest.as_ref().unwrap_or(&needed)));
            finished.extend(Finished::of(needed));
        }
        let (answered, decision) = self.answers_about(&item).await?;
        let (ready, to_read, awaited) = match &item.card.verifies {
            Some(work) => {
                let work = self.read(work).await?;
                let to_read = repos_to_read(&item, Some(&work), &self.seat.repos);
                let awaited = work.links.design.clone();
                (self.set_up_review(&item, work).await, to_read, awaited)
            }
            None => (
                self.set_up_work(&item, &needs).await,
                repos_to_read(&item, None, &self.seat.repos),
                item.links.design.clone(),
            ),
        };
        let ready = match ready {
            Ok(job) => self
                .open_beside(&to_read, awaited.as_ref())
                .await
                .map(|(reads, design)| (job, reads, design)),
            Err(problem) => Err(problem),
        };
        let (job, beside, design) = match ready {
            Ok(ready) => ready,
            Err(problem) => {
                return Ok(match problem.unreachable_remote() {
                    Some(why) => {
                        let (item, why) = (card.name.clone(), why.to_owned());
                        self.stage = Stage::Over(Standing::RemoteUnreachable { item, why });
                        Whoami::RemoteUnreachable(card.name)
                    }
                    None => self.give_back(card.name, problem).await,
                });
            }
        };
        self.renew(&card.name).await?;
        let crossings = crossing::around(&self.board, &self.workspaces, &self.place(), &item).await;
        let query = match &job {
            Job::Verify { work, .. } => brief_query(&item, Some(work), &self.seat.repo.name),
            Job::Build { .. } => brief_query(&item, None, &self.seat.repo.name),
        };
        let brain = self.read_brief_brain(&query).await?;
        let assignment = Box::new(Assignment {
            plume: self.seat.plume.clone(),
            workspace: self.folder.clone(),
            item,
            parent,
            finished,
            answered,
            decision,
            issues,
            job,
            reads: beside,
            design,
            crossings,
            brain,
        });
        self.stage = Stage::Working {
            assignment: assignment.clone(),
            unheard: None,
            handed_off: false,
        };
        Ok(Whoami::Assigned(assignment))
    }

    async fn answers_about(
        &self,
        item: &ItemDetail,
    ) -> Result<(Vec<Question>, Option<Decision>), WhoamiError> {
        let mut decision = item.decision.clone();
        let mut behind = Vec::new();
        let mut next = item.card.verifies.clone().or(item.links.reworks.clone());
        while let Some(name) = next
            && behind.len() < MOST_EARLIER_WORK
        {
            let work = self.read(&name).await?;
            decision = decision.or(work.decision);
            behind.push(work.questions);
            next = work.card.verifies.or(work.links.reworks);
        }
        let mut asked = behind.into_iter().rev().flatten().collect::<Vec<_>>();
        asked.extend(item.questions.iter().cloned());
        Ok((answered_in(&asked).collect(), decision))
    }

    async fn renew(&self, item: &ItemName) -> Result<(), WhoamiError> {
        BoardActions { api: &self.board }
            .act(item, &self.seat.plume, ClaimAction::Renew)
            .await
            .map(|_renewed| ())
            .map_err(WhoamiError::Renewing)
    }

    async fn read(&self, item: &ItemName) -> Result<ItemDetail, WhoamiError> {
        BoardActions { api: &self.board }
            .show(item)
            .await
            .map_err(WhoamiError::Reading)
    }

    async fn give_back(&mut self, item: ItemName, problem: WorkspaceProblem) -> Whoami {
        let why = wording::gave_back(&full_reason(&problem));
        let logged = match why {
            Some(why) => self.log(&item, why, None).await,
            None => Ok(()),
        };
        let release = ClaimAction::Release(ReleaseReason::WorkspaceFailed);
        let released = BoardActions { api: &self.board }
            .act(&item, &self.seat.plume, release)
            .await;
        self.stage = Stage::Over(Standing::WorkspaceFailed {
            item: item.clone(),
            problem: Arc::new(problem),
            not_released: released.err().map(Arc::new),
            not_logged: logged.err().map(Arc::new),
        });
        Whoami::WorkspaceFailed(item)
    }

    async fn set_up_review(
        &mut self,
        item: &ItemDetail,
        work: ItemDetail,
    ) -> Result<Job, WorkspaceProblem> {
        let submitted = work.result.as_ref();
        let commit = item
            .brief
            .base_commit
            .clone()
            .or_else(|| submitted.and_then(|result| result.final_commit.clone()))
            .ok_or(WorkspaceProblem::NothingToReview)?;
        self.in_seat_repo(item.brief.repo.as_ref().or(work.brief.repo.as_ref()))?;
        let order = ReviewOrder {
            plume: self.seat.plume.clone(),
            repo: self.seat.repo.clone(),
            item: item.card.name.clone(),
            commit: commit.clone(),
        };
        let review = self
            .workspaces
            .open_review(&order)
            .await
            .map_err(WorkspaceProblem::NotReviewable)?;
        self.note_leftovers(review.leftovers, item).await;
        let checked = work
            .result
            .as_ref()
            .filter(|result| result.final_commit.as_ref() == Some(&commit))
            .and_then(|result| result.checked.clone());
        Ok(Job::Verify {
            commit,
            work: Box::new(work),
            checked,
            repo_checks: self.seat.repo.checks.clone(),
        })
    }

    /// The last finished item that put the work right, following reworks of reworks. Reworks are
    /// found by their names, `x-rework-1` and on, as the board gives them.
    async fn latest_rework(&self, work: &ItemDetail) -> Result<Option<ItemDetail>, WhoamiError> {
        let mut chain = vec![work.card.name.clone()];
        let mut latest = None;
        for number in 1..=MOST_REWORKS {
            let name = ItemName::for_rework(&work.card.name, number);
            let rework = match (BoardActions { api: &self.board }).show(&name).await {
                Ok(rework) => rework,
                Err(ShowItemError::NotFound) => break,
                Err(
                    error @ (ShowItemError::InvalidFields(_)
                    | ShowItemError::ServerUnreachable(_)
                    | ShowItemError::BoardUnavailable
                    | ShowItemError::ServerMisbehaved(_)),
                ) => return Err(WhoamiError::Reading(error)),
            };
            if !rework
                .links
                .reworks
                .as_ref()
                .is_some_and(|of| chain.contains(of))
            {
                continue;
            }
            chain.push(rework.card.name.clone());
            let finished = rework
                .result
                .as_ref()
                .is_some_and(|result| result.final_commit.is_some());
            if finished && matches!(rework.card.state, CardState::Done { .. }) {
                latest = Some(rework);
            }
        }
        Ok(latest)
    }

    /// The finished commit of a needed item, if it is in the same repo as the item.
    fn needed_here(&self, item: &ItemDetail, needed: &ItemDetail) -> Option<Needed> {
        let repo_of = |one: &ItemDetail| one.brief.repo.clone();
        let here = repo_of(item).unwrap_or_else(|| self.seat.repo.name.clone());
        if repo_of(needed).unwrap_or_else(|| self.seat.repo.name.clone()) != here {
            return None;
        }
        let commit = match needed.card.state {
            CardState::Done { .. } => needed.result.as_ref()?.final_commit.clone()?,
            CardState::Open | CardState::Waiting(_) | CardState::Claimed { .. } => return None,
        };
        Some(Needed {
            item: needed.card.name.clone(),
            commit,
        })
    }

    async fn set_up_work(
        &mut self,
        item: &ItemDetail,
        needs: &[Needed],
    ) -> Result<Job, WorkspaceProblem> {
        self.in_seat_repo(item.brief.repo.as_ref())?;
        let resumed = self.workspaces.resume(&self.place(), &item.card.name).await;
        match resumed {
            Ok(resumed) => {
                self.note_leftovers(resumed.leftovers, item).await;
                Ok(Job::Build {
                    branch: resumed.branch,
                    beginning: Beginning::Resumed,
                    conflicts: Vec::new(),
                    unmerged: Vec::new(),
                })
            }
            Err(ResumeError::NotHeld { .. }) => {
                let (prepared, beginning) = self
                    .prepare(item, needs)
                    .await
                    .map_err(WorkspaceProblem::NotPrepared)?;
                self.note_leftovers(prepared.leftovers, item).await;
                Ok(Job::Build {
                    branch: prepared.branch,
                    beginning,
                    conflicts: prepared.conflicts,
                    unmerged: prepared.unmerged,
                })
            }
            Err(
                error @ (ResumeError::InUse(_)
                | ResumeError::Busy
                | ResumeError::Damaged(_)
                | ResumeError::Unavailable(_)),
            ) => Err(WorkspaceProblem::NotResumed(error)),
        }
    }

    /// An item that names no repo is worked on in the seat's.
    fn in_seat_repo(&self, repo: Option<&RepoName>) -> Result<(), WorkspaceProblem> {
        match repo {
            Some(repo) if *repo != self.seat.repo.name => Err(WorkspaceProblem::OtherRepo {
                repo: repo.clone(),
                holds: self.seat.repo.name.clone(),
            }),
            Some(_) | None => Ok(()),
        }
    }

    async fn open_beside(
        &self,
        repos: &[RepoName],
        awaited: Option<&DesignWait>,
    ) -> Result<(Vec<ReadCheckout>, Option<SignedDesign>), WorkspaceProblem> {
        let reads = self.open_reads(repos).await?;
        let Some(wait) = awaited else {
            return Ok((reads, None));
        };
        let kept = self
            .board
            .signed_design(wait)
            .await
            .map_err(WorkspaceProblem::DesignNotReadable)?
            .ok_or_else(|| WorkspaceProblem::DesignNotSigned(wait.clone()))?;
        let design = self.put_signed(wait, kept).await?;
        Ok((reads, Some(design)))
    }

    pub(super) async fn put_signed(
        &self,
        wait: &DesignWait,
        kept: KeptDesign,
    ) -> Result<SignedDesign, WorkspaceProblem> {
        let order = DesignOrder {
            plume: self.seat.plume.clone(),
            beside: self.seat.repo.name.clone(),
            design: kept.clone(),
        };
        let path = self
            .workspaces
            .put_design(&order)
            .await
            .map_err(WorkspaceProblem::DesignNotPut)?;
        Ok(SignedDesign {
            project: wait.project.clone(),
            name: kept.version.name,
            version: kept.version.version,
            path,
        })
    }

    async fn open_reads(&self, repos: &[RepoName]) -> Result<Vec<ReadCheckout>, WorkspaceProblem> {
        let mut reads = Vec::new();
        for repo in repos {
            let source = self.seat.repos.iter().find(|one| one.name == *repo);
            let source = source.ok_or_else(|| WorkspaceProblem::UnknownRepo(repo.clone()))?;
            let order = ReadOrder {
                plume: self.seat.plume.clone(),
                beside: self.seat.repo.name.clone(),
                repo: source.clone(),
            };
            let path = self.workspaces.open_read(&order).await.map_err(|source| {
                WorkspaceProblem::NotReadable {
                    repo: repo.clone(),
                    source,
                }
            })?;
            reads.push(ReadCheckout {
                repo: repo.clone(),
                path,
            });
        }
        Ok(reads)
    }

    async fn prepare(
        &self,
        item: &ItemDetail,
        needs: &[Needed],
    ) -> Result<(Prepared, Beginning), PrepareError> {
        let name = &item.card.name;
        let logged = item
            .progress
            .iter()
            .rev()
            .find_map(|entry| entry.branch.clone().map(|branch| (branch, &entry.plume)));
        let (prepared, beginning) = match &logged {
            None => match failed_commit(item) {
                Some(commit) => (
                    self.prepare_from(name, StartFrom::Commit(commit.clone()), needs)
                        .await?,
                    Beginning::Reworking(commit.clone()),
                ),
                None => (
                    self.prepare_from(name, StartFrom::DefaultBranch, needs)
                        .await?,
                    Beginning::Fresh,
                ),
            },
            Some((branch, _)) => {
                let continued = self
                    .prepare_from(name, StartFrom::Saved(branch.clone()), needs)
                    .await;
                match continued {
                    Ok(prepared) => (prepared, Beginning::Continued(branch.clone())),
                    Err(PrepareError::UnknownBranch(_)) => (
                        self.prepare_from(name, StartFrom::DefaultBranch, needs)
                            .await?,
                        Beginning::WithoutSavedWork(branch.clone()),
                    ),
                    Err(
                        error @ (PrepareError::NotSaved(_)
                        | PrepareError::RemoteUnreachable(_)
                        | PrepareError::LargeFiles(_)
                        | PrepareError::NoDefaultBranch
                        | PrepareError::UnknownCommit(_)
                        | PrepareError::Busy
                        | PrepareError::Unavailable(_)),
                    ) => return Err(error),
                }
            }
        };
        let newer_work = match (&beginning, &logged) {
            (Beginning::Continued(_), Some((_, by))) if **by != self.seat.plume => None,
            _ if !prepared.conflicts.is_empty() => None,
            (
                Beginning::Fresh
                | Beginning::Resumed
                | Beginning::Continued(_)
                | Beginning::Reworking(_)
                | Beginning::WithoutSavedWork(_),
                _,
            ) => own_work(&prepared.leftovers, name),
        };
        match newer_work {
            Some(branch) if Beginning::Continued(branch.clone()) != beginning => Ok((
                self.prepare_from(name, StartFrom::Saved(branch.clone()), needs)
                    .await?,
                Beginning::Continued(branch),
            )),
            Some(_) | None => Ok((prepared, beginning)),
        }
    }

    async fn prepare_from(
        &self,
        item: &ItemName,
        start: StartFrom,
        needs: &[Needed],
    ) -> Result<Prepared, PrepareError> {
        let order = WorkOrder {
            plume: self.seat.plume.clone(),
            repo: self.seat.repo.clone(),
            item: item.clone(),
            start,
            needs: needs.to_vec(),
        };
        self.workspaces.prepare(&order).await
    }

    async fn note_leftovers(&mut self, found: Vec<Leftovers>, item: &ItemDetail) {
        for leftovers in found {
            let note = wording::leftovers_note(&leftovers, &self.seat.plume);
            let recorded = match note {
                Some(note) if leftovers.item == item.card.name && is_logged(item, &note) => true,
                Some(note) => BoardActions { api: &self.board }
                    .save_progress(&leftovers.item, &self.seat.plume, &note)
                    .await
                    .is_ok(),
                None => false,
            };
            if !recorded && !self.unrecorded.contains(&leftovers) {
                self.unrecorded.push(leftovers);
            }
        }
    }

    pub(super) fn place(&self) -> Place {
        Place {
            plume: self.seat.plume.clone(),
            repo: self.seat.repo.name.clone(),
        }
    }

    fn assignment(&self) -> Result<&Assignment, NoItem> {
        match &self.stage {
            Stage::Working { assignment, .. } => Ok(assignment),
            Stage::Waiting(_) => Err(NoItem::Yet),
            Stage::Over(_) => Err(NoItem::Anymore),
        }
    }

    fn heard(&mut self, failure: Option<&(impl Error + 'static)>) {
        if let Stage::Working {
            unheard,
            handed_off,
            ..
        } = &mut self.stage
        {
            *unheard = failure.map(|error| full_reason(error));
            *handed_off = false;
        }
    }

    async fn keep_files(&self, job: &Job) -> (Option<SavedWork>, FilesKept) {
        match job {
            Job::Verify { .. } => (None, FilesKept::ThrownAway),
            Job::Build { .. } => match self.workspaces.save(&self.place()).await {
                Ok(saved) => match saved.leftovers.as_ref().and_then(work_in) {
                    Some(work) => (Some(work.clone()), FilesKept::On(work.branch.clone())),
                    None => (None, FilesKept::NothingNew),
                },
                Err(error) => (None, FilesKept::Failed(error)),
            },
        }
    }

    /// Adds a note to the item's progress log, and saves the files on a branch that a later
    /// session of any plume on this machine starts from. The plume keeps the item.
    pub async fn save_handoff(&mut self, handoff: Handoff) -> Result<FilesKept, SaveHandoffError> {
        let assignment = self.assignment().map_err(|missing| match missing {
            NoItem::Yet => SaveHandoffError::NoItemYet,
            NoItem::Anymore => SaveHandoffError::SessionOver,
        })?;
        let item = assignment.item.card.name.clone();
        let (work, files) = self.keep_files(&assignment.job).await;
        let logged = self.log(&item, handoff, work).await;
        self.heard(
            logged
                .as_ref()
                .err()
                .filter(|error| server_failed_a_note(error)),
        );
        match logged {
            Ok(()) => {
                if let Stage::Working { handed_off, .. } = &mut self.stage {
                    *handed_off = true;
                }
                Ok(files)
            }
            Err(error) if is_lost_to_a_note(&error) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(SaveHandoffError::ClaimLost)
            }
            Err(error) => Err(SaveHandoffError::NotSaved(error)),
        }
    }

    /// Tells the board how the work is going. It is kept apart from the progress log, nothing
    /// is saved to a branch, and the claim is not renewed by it.
    pub async fn say_status(&mut self, said: StatusSaid) -> Result<(), SayStatusError> {
        let assignment = self.assignment().map_err(|missing| match missing {
            NoItem::Yet => SayStatusError::NoItemYet,
            NoItem::Anymore => SayStatusError::SessionOver,
        })?;
        let item = assignment.item.card.name.clone();
        let reported = BoardActions { api: &self.board }
            .report_status(&item, &self.seat.plume, &said)
            .await;
        match reported {
            Ok(()) => {
                if let Some(watch) = &mut self.watch {
                    watch.said();
                }
                Ok(())
            }
            Err(
                ReportStatusError::NotFound
                | ReportStatusError::NotClaimed
                | ReportStatusError::ClaimedByOther { .. }
                | ReportStatusError::LeaseExpired
                | ReportStatusError::AlreadyDone,
            ) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(SayStatusError::ClaimLost)
            }
            Err(error) => Err(SayStatusError::NotKept(error)),
        }
    }

    async fn log(
        &self,
        item: &ItemName,
        handoff: Handoff,
        work: Option<SavedWork>,
    ) -> Result<(), SaveProgressError> {
        let (branch, commit) = work.map(|work| (work.branch, work.commit)).unzip();
        let note = ProgressNote {
            done: handoff.done,
            learned: handoff.learned,
            left: handoff.left,
            branch,
            commit,
        };
        BoardActions { api: &self.board }
            .save_progress(item, &self.seat.plume, &note)
            .await
    }

    /// Hands in the item. Work is recorded as offered and not done: the plume still holds it, so
    /// that what was submitted can be checked. A verifier's verdict closes the item at once, with
    /// the summary as its reasons.
    pub async fn submit(
        &mut self,
        summary: Prose,
        verdict: Option<Verdict>,
        subject: Option<&Line>,
    ) -> Result<(), SubmitWorkError> {
        self.submit_answering(summary, verdict, subject, None, &[])
            .await
    }

    /// Like [`submit`](Self::submit), and a builder may add the evidence that the default branch
    /// already makes the item's outcome true. Work that changes nothing is handed in with it, as
    /// the default branch's latest commit, and is checked and verified there like any other work.
    /// Without it, work that changes nothing is refused.
    pub async fn submit_or_deliver(
        &mut self,
        summary: Prose,
        verdict: Option<Verdict>,
        subject: Option<&Line>,
        evidence: Option<Prose>,
    ) -> Result<(), SubmitWorkError> {
        self.submit_answering(summary, verdict, subject, evidence, &[])
            .await
    }

    /// Like [`submit_or_deliver`](Self::submit_or_deliver), and a builder gives an answer for each point its work will
    /// be judged on, which goes to the verifier in the summary as claims to test. A builder who
    /// leaves a point out is refused, with the missing points named. An item with no points to judge
    /// needs no answers.
    pub async fn submit_answering(
        &mut self,
        summary: Prose,
        verdict: Option<Verdict>,
        subject: Option<&Line>,
        evidence: Option<Prose>,
        points: &[PointAnswer],
    ) -> Result<(), SubmitWorkError> {
        self.submit_with_results(summary, verdict, subject, evidence, points, None)
            .await
    }

    /// Like [`submit_answering`](Self::submit_answering), and a verifier gives a result for each
    /// point its verdict is about, and a fault that belongs to no point. A verifier who leaves a
    /// point out, or whose verdict is not the one the results make, is refused, with the points
    /// named. Work with no points to judge needs no results.
    pub async fn submit_with_results(
        &mut self,
        summary: Prose,
        verdict: Option<Verdict>,
        subject: Option<&Line>,
        evidence: Option<Prose>,
        points: &[PointAnswer],
        results: Option<Results>,
    ) -> Result<(), SubmitWorkError> {
        let assignment = self.assignment().map_err(|missing| match missing {
            NoItem::Yet => SubmitWorkError::NoItemYet,
            NoItem::Anymore => SubmitWorkError::SessionOver,
        })?;
        let item = assignment.item.card.name.clone();
        match (&assignment.job, verdict) {
            (
                Job::Verify {
                    work, repo_checks, ..
                },
                Some(Verdict::Pass),
            ) if work.brief.checks.is_empty() && !repo_checks.is_empty() => {
                Err(SubmitWorkError::Unchecked)
            }
            (Job::Verify { commit, work, .. }, Some(verdict)) => {
                let results = agreeing(&work.brief.judge, verdict, results)?;
                let judgement = Judgement {
                    verdict,
                    reasons: summary,
                    commit: Some(commit.clone()),
                    results,
                };
                self.judge(item, judgement).await
            }
            (Job::Verify { .. }, None) => Err(SubmitWorkError::VerdictMissing),
            (Job::Build { .. }, Some(_)) => Err(SubmitWorkError::VerdictNotYours),
            (Job::Build { .. }, None) => {
                let summary = answered(&assignment.item.brief.judge, summary, points)?;
                self.hand_in(item, summary, subject, evidence).await
            }
        }
    }

    async fn hand_in(
        &mut self,
        item: ItemName,
        summary: Prose,
        subject: Option<&Line>,
        evidence: Option<Prose>,
    ) -> Result<(), SubmitWorkError> {
        let captured = self.workspaces.save_submitted(&self.place(), subject).await;
        let captured = captured.map_err(SubmitWorkError::FilesNotSaved)?;
        if captured.merge_open {
            return Err(SubmitWorkError::MergeOpen);
        }
        if !captured.uncommitted.is_empty() {
            return Err(SubmitWorkError::Uncommitted {
                files: captured.uncommitted,
            });
        }
        let reach = self
            .workspaces
            .reach(&self.place(), Some(&self.seat.repo.remote))
            .await
            .map_err(SubmitWorkError::NotReached)?;
        let contested = reach.contested();
        match reach.default {
            Some(default) if !contested.is_empty() => {
                return Err(SubmitWorkError::MainMoved {
                    files: contested,
                    default,
                });
            }
            Some(_) | None => {}
        }
        let (summary, final_commit) = match (reach.default, reach.own.is_empty(), evidence) {
            (Some(default), true, Some(evidence)) => {
                (Prose::delivered_by_main(&summary, &evidence), Some(default))
            }
            (Some(_), true, None) => return Err(SubmitWorkError::NothingChanged),
            (Some(_) | None, false, Some(_) | None) | (None, true, Some(_) | None) => {
                (summary, captured.commit)
            }
        };
        let submission = Submission {
            summary: summary.clone(),
            final_commit,
        };
        let submitted = BoardActions { api: &self.board }
            .submit(&item, &self.seat.plume, &submission)
            .await;
        self.heard(
            submitted
                .as_ref()
                .err()
                .filter(|error| server_failed_a_submission(error)),
        );
        match submitted {
            Ok(()) => {
                self.stage = Stage::Over(Standing::Submitted { item, summary });
                Ok(())
            }
            Err(
                SubmitItemError::NotFound
                | SubmitItemError::NotClaimed
                | SubmitItemError::ClaimedByOther { .. }
                | SubmitItemError::LeaseExpired,
            ) => {
                if let Ok(saved) = self.workspaces.save(&self.place()).await
                    && let Some(leftovers) = saved.leftovers
                    && !self.unrecorded.contains(&leftovers)
                {
                    self.unrecorded.push(leftovers);
                }
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(SubmitWorkError::ClaimLost)
            }
            Err(SubmitItemError::AlreadyDone) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(SubmitWorkError::ClaimLost)
            }
            Err(SubmitItemError::QuestionOpen { question }) => {
                Err(SubmitWorkError::QuestionOpen { question })
            }
            Err(
                error @ (SubmitItemError::MissingVerdict
                | SubmitItemError::MissingCommit
                | SubmitItemError::Contended
                | SubmitItemError::InvalidFields(_)
                | SubmitItemError::ServerUnreachable(_)
                | SubmitItemError::BoardUnavailable
                | SubmitItemError::ServerMisbehaved(_)),
            ) => Err(SubmitWorkError::NotRecorded(error)),
        }
    }

    async fn judge(&mut self, item: ItemName, judgement: Judgement) -> Result<(), SubmitWorkError> {
        let judged = BoardActions { api: &self.board }
            .judge(&item, &self.seat.plume, &judgement)
            .await;
        self.heard(
            judged
                .as_ref()
                .err()
                .filter(|error| server_failed_a_verdict(error)),
        );
        match judged {
            Ok(_rework) => {
                let verdict = judgement.verdict;
                self.stage = Stage::Over(Standing::Judged { item, verdict });
                Ok(())
            }
            Err(
                JudgeItemError::NotFound
                | JudgeItemError::NotClaimed
                | JudgeItemError::ClaimedByOther { .. }
                | JudgeItemError::LeaseExpired
                | JudgeItemError::AlreadyDone,
            ) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(SubmitWorkError::ClaimLost)
            }
            Err(JudgeItemError::QuestionOpen { question }) => {
                Err(SubmitWorkError::QuestionOpen { question })
            }
            Err(
                error @ (JudgeItemError::VerdictOnWork
                | JudgeItemError::ResultsRefused(_)
                | JudgeItemError::WorkNotBuilt
                | JudgeItemError::OtherCommit),
            ) => Err(SubmitWorkError::VerdictRefused(error)),
            Err(
                error @ (JudgeItemError::Contended
                | JudgeItemError::InvalidFields(_)
                | JudgeItemError::ServerUnreachable(_)
                | JudgeItemError::BoardUnavailable
                | JudgeItemError::ServerMisbehaved(_)),
            ) => Err(SubmitWorkError::NotJudged(error)),
        }
    }

    /// Puts a question to a person, or explains the one the item has, and ends the session. The files are saved first, and without
    /// them nothing is asked, so that the plume that gets the item with the answer carries on.
    pub async fn ask(&mut self, inquiry: Inquiry) -> Result<QuestionId, AskPersonError> {
        let assignment = self.assignment().map_err(|missing| match missing {
            NoItem::Yet => AskPersonError::NoItemYet,
            NoItem::Anymore => AskPersonError::SessionOver,
        })?;
        let item = assignment.item.card.name.clone();
        let explains = assignment.item.card.to_explain.as_ref();
        let explains = explains.map(|question| question.id.clone());
        let (work, files) = self.keep_files(&assignment.job).await;
        if let FilesKept::Failed(why) = files {
            return Err(AskPersonError::FilesNotSaved(why));
        }
        let (branch, commit) = work.map(|work| (work.branch, work.commit)).unzip();
        let asking = Asking {
            statement: inquiry.statement,
            explains,
            so_far: inquiry.so_far,
            branch,
            commit,
        };
        let asked = BoardActions { api: &self.board }
            .ask(&item, &self.seat.plume, &asking)
            .await;
        self.heard(
            asked
                .as_ref()
                .err()
                .filter(|error| server_failed_a_question(error)),
        );
        match asked {
            Ok(asked) => {
                let question = asked.id.clone();
                self.stage = Stage::Over(Standing::Asked { item, question });
                Ok(asked.id)
            }
            Err(
                AskQuestionError::NotFound
                | AskQuestionError::NotClaimed
                | AskQuestionError::ClaimedByOther { .. }
                | AskQuestionError::LeaseExpired
                | AskQuestionError::AlreadyDone,
            ) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(AskPersonError::ClaimLost)
            }
            Err(AskQuestionError::AlreadyAnswered { by } | AskQuestionError::Withdrawn { by }) => {
                Err(AskPersonError::Settled { by })
            }
            Err(AskQuestionError::TooLong { max }) => Err(AskPersonError::TooLong { max }),
            Err(
                error @ (AskQuestionError::UnknownQuestion
                | AskQuestionError::Contended
                | AskQuestionError::InvalidFields(_)
                | AskQuestionError::ServerUnreachable(_)
                | AskQuestionError::BoardUnavailable
                | AskQuestionError::ServerMisbehaved(_)),
            ) => Err(AskPersonError::NotAsked(error)),
        }
    }

    /// Breaks the item into smaller work items and gives it back to wait for them, all in one step
    /// on the board. The files are saved first, and the note names where, so that whoever carries
    /// on with the item once its parts are done starts from them.
    pub async fn split(&mut self, division: Division) -> Result<Vec<ItemName>, SplitWorkError> {
        let assignment = self.assignment().map_err(|missing| match missing {
            NoItem::Yet => SplitWorkError::NoItemYet,
            NoItem::Anymore => SplitWorkError::SessionOver,
        })?;
        if matches!(assignment.job, Job::Verify { .. }) {
            return Err(SplitWorkError::Verifier);
        }
        let item = assignment.item.card.name.clone();
        let (work, files) = self.keep_files(&assignment.job).await;
        if let FilesKept::Failed(why) = files {
            return Err(SplitWorkError::FilesNotSaved(why));
        }
        let (branch, commit) = work.map(|work| (work.branch, work.commit)).unzip();
        let splitting = Splitting {
            parts: division.parts,
            note: ProgressNote {
                done: division.note.done,
                learned: division.note.learned,
                left: division.note.left,
                branch,
                commit,
            },
        };
        let split = BoardActions { api: &self.board }
            .split(&item, &self.seat.plume, &splitting)
            .await;
        self.heard(
            split
                .as_ref()
                .err()
                .filter(|error| server_failed_a_split(error)),
        );
        match split {
            Ok(made) => {
                let parts: Vec<ItemName> = made.parts.into_iter().map(|card| card.name).collect();
                self.stage = Stage::Over(Standing::Split {
                    item,
                    parts: parts.clone(),
                });
                Ok(parts)
            }
            Err(
                SplitItemError::NotFound
                | SplitItemError::NotClaimed
                | SplitItemError::ClaimedByOther { .. }
                | SplitItemError::LeaseExpired
                | SplitItemError::AlreadyDone,
            ) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(SplitWorkError::ClaimLost)
            }
            Err(
                error @ (SplitItemError::Refused(_)
                | SplitItemError::NameTaken
                | SplitItemError::UnknownLinkedItem(_)
                | SplitItemError::InvalidFields(_)),
            ) => Err(SplitWorkError::Refused(error)),
            Err(
                error @ (SplitItemError::Contended
                | SplitItemError::ServerUnreachable(_)
                | SplitItemError::BoardUnavailable
                | SplitItemError::ServerMisbehaved(_)),
            ) => Err(SplitWorkError::NotSplit(error)),
        }
    }

    /// Puts an item on the board that no plume takes until a person allows it. The plume keeps its
    /// own item and goes on with it.
    ///
    /// Left without a project, a suggestion in the item's own repo is in the item's project.
    pub async fn suggest(&mut self, mut draft: Draft) -> Result<ItemName, SuggestWorkError> {
        let assignment = self.assignment().map_err(|missing| match missing {
            NoItem::Yet => SuggestWorkError::NoItemYet,
            NoItem::Anymore => SuggestWorkError::SessionOver,
        })?;
        place_beside(&assignment.item, &mut draft);
        let suggested = BoardActions { api: &self.board }.suggest(&draft).await;
        self.heard(
            suggested
                .as_ref()
                .err()
                .filter(|error| server_failed_a_suggestion(error)),
        );
        match suggested {
            Ok(card) => Ok(card.name),
            Err(
                error @ (AddItemError::MissingOutcome
                | AddItemError::UnknownLinkedItem(_)
                | AddItemError::UnknownProject
                | AddItemError::BoundElsewhere { .. }
                | AddItemError::AlreadyExists
                | AddItemError::UnknownVerifiedItem
                | AddItemError::VerifiesAVerification
                | AddItemError::InvalidFields(_)),
            ) => Err(SuggestWorkError::Refused(error)),
            Err(
                error @ (AddItemError::ServerUnreachable(_)
                | AddItemError::BoardUnavailable
                | AddItemError::ServerMisbehaved(_)),
            ) => Err(SuggestWorkError::NotSuggested(error)),
        }
    }

    /// Says that nobody has to answer the question this session was to explain, and why. The plume
    /// keeps the item and goes on with it.
    pub async fn withdraw_question(&mut self, why: Remark) -> Result<QuestionId, WithdrawError> {
        let assignment = self.assignment().map_err(|missing| match missing {
            NoItem::Yet => WithdrawError::NoItemYet,
            NoItem::Anymore => WithdrawError::SessionOver,
        })?;
        let item = assignment.item.card.name.clone();
        let question = assignment.item.card.to_explain.as_ref();
        let id = question.ok_or(WithdrawError::NothingToExplain)?.id.clone();
        let withdrawn = BoardActions { api: &self.board }
            .withdraw_question(&id, &self.seat.plume, &why)
            .await;
        self.heard(
            withdrawn
                .as_ref()
                .err()
                .filter(|error| server_failed_a_withdrawal(error)),
        );
        match withdrawn {
            Ok(_settled) => {
                if let Stage::Working { assignment, .. } = &mut self.stage {
                    assignment.item.card.to_explain = None;
                }
                Ok(id)
            }
            Err(
                WithdrawQuestionError::NotClaimed
                | WithdrawQuestionError::ClaimedByOther { .. }
                | WithdrawQuestionError::LeaseExpired,
            ) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(WithdrawError::ClaimLost)
            }
            Err(
                WithdrawQuestionError::AlreadyAnswered { by }
                | WithdrawQuestionError::Withdrawn { by },
            ) => Err(WithdrawError::Settled { by }),
            Err(
                error @ (WithdrawQuestionError::NotFound
                | WithdrawQuestionError::Contended
                | WithdrawQuestionError::InvalidFields(_)
                | WithdrawQuestionError::ServerUnreachable(_)
                | WithdrawQuestionError::BoardUnavailable
                | WithdrawQuestionError::ServerMisbehaved(_)),
            ) => Err(WithdrawError::NotWithdrawn(error)),
        }
    }

    /// Gives the item up. The reason goes in its progress log, with a branch holding the files.
    pub async fn release(&mut self, why: Prose) -> Result<FilesKept, GiveBackError> {
        self.give_back_because(why, ReleaseReason::GaveUp).await
    }

    /// Gives the item back because what it builds on is not on the default branch, which is not
    /// giving it up.
    pub async fn release_base_missing(&mut self, why: Prose) -> Result<FilesKept, GiveBackError> {
        self.give_back_because(why, ReleaseReason::BaseMissing)
            .await
    }

    async fn give_back_because(
        &mut self,
        why: Prose,
        reason: ReleaseReason,
    ) -> Result<FilesKept, GiveBackError> {
        let assignment = self.assignment().map_err(|missing| match missing {
            NoItem::Yet => GiveBackError::NoItemYet,
            NoItem::Anymore => GiveBackError::SessionOver,
        })?;
        let item = assignment.item.card.name.clone();
        let (work, files) = self.keep_files(&assignment.job).await;
        let logged = self.log(&item, wording::giving_up(&why), work).await;
        self.heard(
            logged
                .as_ref()
                .err()
                .filter(|error| server_failed_a_note(error)),
        );
        match logged {
            Ok(()) => {}
            Err(error) if is_lost_to_a_note(&error) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                return Err(GiveBackError::ClaimLost);
            }
            Err(error) => return Err(GiveBackError::ReasonNotSaved(error)),
        }
        let release = ClaimAction::Release(reason);
        let released = BoardActions { api: &self.board }
            .act(&item, &self.seat.plume, release)
            .await;
        self.heard(
            released
                .as_ref()
                .err()
                .filter(|error| server_failed_an_act(error)),
        );
        match released {
            Ok(_) => {
                self.stage = Stage::Over(Standing::GaveUp { item, why });
                Ok(files)
            }
            Err(
                ActOnClaimError::NotFound
                | ActOnClaimError::NotClaimed
                | ActOnClaimError::ClaimedByOther { .. }
                | ActOnClaimError::LeaseExpired
                | ActOnClaimError::AlreadyDone,
            ) => {
                self.stage = Stage::Over(Standing::ClaimLost { item });
                Err(GiveBackError::ClaimLost)
            }
            Err(
                error @ (ActOnClaimError::Contended
                | ActOnClaimError::InvalidFields(_)
                | ActOnClaimError::ServerUnreachable(_)
                | ActOnClaimError::BoardUnavailable
                | ActOnClaimError::ServerMisbehaved(_)),
            ) => Err(GiveBackError::NotReleased(error)),
        }
    }
}

/// The repos the item reads and, for a verification, those the work it verifies was built from
/// that the roost has.
fn repos_to_read(
    item: &ItemDetail,
    work: Option<&ItemDetail>,
    known: &[RepoSource],
) -> Vec<RepoName> {
    let mut repos = item.brief.reads.clone();
    for repo in work.iter().flat_map(|work| &work.brief.reads) {
        if !repos.contains(repo) && known.iter().any(|one| one.name == *repo) {
            repos.push(repo.clone());
        }
    }
    repos
}

fn agreeing(
    judged: &[Line],
    verdict: Verdict,
    results: Option<Results>,
) -> Result<Option<Results>, SubmitWorkError> {
    let Some(results) = results else {
        let missing: Vec<usize> = (1..=judged.len()).collect();
        return if missing.is_empty() {
            Ok(None)
        } else {
            Err(SubmitWorkError::ResultsRefused(
                ResultsError::PointsMissing { missing },
            ))
        };
    };
    results
        .agree(judged.len(), verdict)
        .map_err(SubmitWorkError::ResultsRefused)?;
    Ok(Some(results))
}

fn answered(
    judged: &[Line],
    summary: Prose,
    points: &[PointAnswer],
) -> Result<Prose, SubmitWorkError> {
    let missing: Vec<(usize, Line)> = judged
        .iter()
        .enumerate()
        .map(|(index, point)| (index + 1, point.clone()))
        .filter(|(number, _)| !points.iter().any(|answer| answer.point == *number))
        .collect();
    if !missing.is_empty() {
        return Err(SubmitWorkError::PointsMissing { points: missing });
    }
    if judged.is_empty() {
        return Ok(summary);
    }
    let given: Vec<(&Line, &Prose, &Prose)> = judged
        .iter()
        .enumerate()
        .filter_map(|(index, point)| {
            let answer = points.iter().find(|answer| answer.point == index + 1)?;
            Some((point, &answer.met, &answer.test))
        })
        .collect();
    Ok(Prose::answered_point_by_point(&summary, &given))
}

fn failed_commit(item: &ItemDetail) -> Option<&CommitId> {
    item.links
        .reworks
        .as_ref()
        .and(item.brief.base_commit.as_ref())
}

fn work_in(leftovers: &Leftovers) -> Option<&SavedWork> {
    leftovers
        .saved
        .iter()
        .find(|saved| saved.kind == SavedKind::Work)
}

fn own_work(leftovers: &[Leftovers], item: &ItemName) -> Option<BranchName> {
    leftovers
        .iter()
        .rev()
        .filter(|left| left.item == *item)
        .find_map(work_in)
        .map(|work| work.branch.clone())
}

fn is_logged(item: &ItemDetail, note: &ProgressNote) -> bool {
    item.progress.iter().any(|entry| {
        entry.done == note.done
            && entry.left == note.left
            && entry.branch == note.branch
            && entry.commit == note.commit
    })
}

fn is_lost_to_a_note(error: &SaveProgressError) -> bool {
    match error {
        SaveProgressError::NotFound
        | SaveProgressError::NotClaimed
        | SaveProgressError::ClaimedByOther { .. }
        | SaveProgressError::LeaseExpired
        | SaveProgressError::AlreadyDone => true,
        SaveProgressError::Contended
        | SaveProgressError::InvalidFields(_)
        | SaveProgressError::ServerUnreachable(_)
        | SaveProgressError::BoardUnavailable
        | SaveProgressError::ServerMisbehaved(_) => false,
    }
}

fn server_failed_a_note(error: &SaveProgressError) -> bool {
    match error {
        SaveProgressError::Contended
        | SaveProgressError::ServerUnreachable(_)
        | SaveProgressError::BoardUnavailable
        | SaveProgressError::ServerMisbehaved(_) => true,
        SaveProgressError::NotFound
        | SaveProgressError::NotClaimed
        | SaveProgressError::ClaimedByOther { .. }
        | SaveProgressError::LeaseExpired
        | SaveProgressError::AlreadyDone
        | SaveProgressError::InvalidFields(_) => false,
    }
}

fn server_failed_a_submission(error: &SubmitItemError) -> bool {
    match error {
        SubmitItemError::Contended
        | SubmitItemError::ServerUnreachable(_)
        | SubmitItemError::BoardUnavailable
        | SubmitItemError::ServerMisbehaved(_) => true,
        SubmitItemError::NotFound
        | SubmitItemError::QuestionOpen { .. }
        | SubmitItemError::NotClaimed
        | SubmitItemError::ClaimedByOther { .. }
        | SubmitItemError::LeaseExpired
        | SubmitItemError::AlreadyDone
        | SubmitItemError::MissingVerdict
        | SubmitItemError::MissingCommit
        | SubmitItemError::InvalidFields(_) => false,
    }
}

fn answered_in(questions: &[Question]) -> impl Iterator<Item = Question> + '_ {
    questions
        .iter()
        .filter(|question| {
            matches!(
                question.stage(),
                QuestionStage::Settled(Settled::Answered { .. })
            )
        })
        .cloned()
}

fn server_failed_a_split(error: &SplitItemError) -> bool {
    match error {
        SplitItemError::Contended
        | SplitItemError::ServerUnreachable(_)
        | SplitItemError::BoardUnavailable
        | SplitItemError::ServerMisbehaved(_) => true,
        SplitItemError::NotFound
        | SplitItemError::NotClaimed
        | SplitItemError::ClaimedByOther { .. }
        | SplitItemError::LeaseExpired
        | SplitItemError::AlreadyDone
        | SplitItemError::Refused(_)
        | SplitItemError::NameTaken
        | SplitItemError::UnknownLinkedItem(_)
        | SplitItemError::InvalidFields(_) => false,
    }
}

fn place_beside(held: &ItemDetail, draft: &mut Draft) {
    let is_bound =
        draft.verifies.is_some() || draft.links.reworks.is_some() || draft.links.parent.is_some();
    let is_same_repo = draft.brief.repo.is_none() || draft.brief.repo == held.brief.repo;
    if draft.links.project.is_none() && !is_bound && is_same_repo {
        draft.links.project.clone_from(&held.card.project);
    }
}

fn server_failed_a_suggestion(error: &AddItemError) -> bool {
    match error {
        AddItemError::ServerUnreachable(_)
        | AddItemError::BoardUnavailable
        | AddItemError::ServerMisbehaved(_) => true,
        AddItemError::MissingOutcome
        | AddItemError::UnknownLinkedItem(_)
        | AddItemError::UnknownProject
        | AddItemError::BoundElsewhere { .. }
        | AddItemError::AlreadyExists
        | AddItemError::UnknownVerifiedItem
        | AddItemError::VerifiesAVerification
        | AddItemError::InvalidFields(_) => false,
    }
}

fn server_failed_a_question(error: &AskQuestionError) -> bool {
    match error {
        AskQuestionError::Contended
        | AskQuestionError::ServerUnreachable(_)
        | AskQuestionError::BoardUnavailable
        | AskQuestionError::ServerMisbehaved(_) => true,
        AskQuestionError::NotFound
        | AskQuestionError::UnknownQuestion
        | AskQuestionError::AlreadyAnswered { .. }
        | AskQuestionError::Withdrawn { .. }
        | AskQuestionError::NotClaimed
        | AskQuestionError::ClaimedByOther { .. }
        | AskQuestionError::LeaseExpired
        | AskQuestionError::AlreadyDone
        | AskQuestionError::TooLong { .. }
        | AskQuestionError::InvalidFields(_) => false,
    }
}

fn server_failed_a_withdrawal(error: &WithdrawQuestionError) -> bool {
    match error {
        WithdrawQuestionError::Contended
        | WithdrawQuestionError::ServerUnreachable(_)
        | WithdrawQuestionError::BoardUnavailable
        | WithdrawQuestionError::ServerMisbehaved(_) => true,
        WithdrawQuestionError::NotFound
        | WithdrawQuestionError::AlreadyAnswered { .. }
        | WithdrawQuestionError::Withdrawn { .. }
        | WithdrawQuestionError::NotClaimed
        | WithdrawQuestionError::ClaimedByOther { .. }
        | WithdrawQuestionError::LeaseExpired
        | WithdrawQuestionError::InvalidFields(_) => false,
    }
}

fn server_failed_a_verdict(error: &JudgeItemError) -> bool {
    match error {
        JudgeItemError::Contended
        | JudgeItemError::ServerUnreachable(_)
        | JudgeItemError::BoardUnavailable
        | JudgeItemError::ServerMisbehaved(_) => true,
        JudgeItemError::NotFound
        | JudgeItemError::QuestionOpen { .. }
        | JudgeItemError::NotClaimed
        | JudgeItemError::ClaimedByOther { .. }
        | JudgeItemError::LeaseExpired
        | JudgeItemError::AlreadyDone
        | JudgeItemError::VerdictOnWork
        | JudgeItemError::WorkNotBuilt
        | JudgeItemError::OtherCommit
        | JudgeItemError::ResultsRefused(_)
        | JudgeItemError::InvalidFields(_) => false,
    }
}

fn server_failed_an_act(error: &ActOnClaimError) -> bool {
    match error {
        ActOnClaimError::Contended
        | ActOnClaimError::ServerUnreachable(_)
        | ActOnClaimError::BoardUnavailable
        | ActOnClaimError::ServerMisbehaved(_) => true,
        ActOnClaimError::NotFound
        | ActOnClaimError::NotClaimed
        | ActOnClaimError::ClaimedByOther { .. }
        | ActOnClaimError::LeaseExpired
        | ActOnClaimError::AlreadyDone
        | ActOnClaimError::InvalidFields(_) => false,
    }
}

fn brief_query(
    item: &ItemDetail,
    work: Option<&ItemDetail>,
    seat_repo: &RepoName,
) -> BrainBriefQuery {
    let mut repos = Vec::new();
    let mut push_repo = |repo: &RepoName| {
        if !repos.contains(repo) {
            repos.push(repo.clone());
        }
    };
    if let Some(work) = work {
        if let Some(repo) = &work.brief.repo {
            push_repo(repo);
        }
        for repo in &work.brief.reads {
            push_repo(repo);
        }
    }
    if let Some(repo) = &item.brief.repo {
        push_repo(repo);
    }
    for repo in &item.brief.reads {
        push_repo(repo);
    }
    if repos.is_empty() {
        repos.push(seat_repo.clone());
    }
    let mut paths = Vec::new();
    let mut tags = Vec::new();
    let mut parts = Vec::new();
    for source in work.into_iter().chain(std::iter::once(item)) {
        for path in &source.brief.paths {
            if !paths.contains(path) {
                paths.push(path.clone());
            }
        }
        for tag in &source.card.tags {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
        parts.push(source.card.title.as_str().to_owned());
        if let Some(outcome) = &source.brief.outcome {
            parts.push(outcome.as_str().to_owned());
        }
        if let Some(why) = &source.brief.why {
            parts.push(why.as_str().to_owned());
        }
    }
    BrainBriefQuery {
        repos,
        paths,
        tags,
        text: parts.join("\n"),
        limit: BRIEF_BRAIN_LIMIT,
    }
}
