use std::path::PathBuf;

use plumage_client_domain::{CardState, Checked, ItemDetail, LinkedIssue};

use crate::{BriefBrain, Crossing, Needed};
use plumage_kernel::{
    BranchName, CheckCommand, CommitId, Decision, ItemName, Line, Outcome, PlumeName, ProjectId,
    Prose, Question, RepoName,
};

/// Everything one agent is told about the one item it works on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    pub plume: PlumeName,
    /// The folder the session was started in, now holding the item's files.
    pub workspace: PathBuf,
    /// If its card has a question to explain, that is this session's job, before the one below.
    pub item: ItemDetail,
    pub parent: Option<Parent>,
    /// The item's prerequisites that are done.
    pub finished: Vec<Finished>,
    /// What people answered about this item, the work it verifies and the work it puts right,
    /// oldest first.
    pub answered: Vec<Question>,
    /// The decision of a piece of work that this item carries out, or that the work it verifies
    /// or puts right carries out, as it is worded now.
    pub decision: Option<Decision>,
    /// The issues the item links, and for a verification those of the work it verifies, as their
    /// tracker had them when the item was given. An issue that could not be read says why.
    pub issues: Vec<LinkedIssue>,
    pub job: Job,
    /// The other repos the item reads, each checked out fresh beside the workspace.
    pub reads: Vec<ReadCheckout>,
    /// The design the item waited for, as a person signed it off, in a file beside the workspace.
    /// For a verification, the design the verified work waited for.
    pub design: Option<SignedDesign>,
    /// Other plumes' items in this repo that change some of the same files, as of the last
    /// `whoami`. Nothing here is a reason to stop: the plume that submits later brings the default
    /// branch in first.
    pub crossings: Vec<Crossing>,
    /// Matching entries from the brain, ordered by exact path, tag and repo matches first.
    pub brain: BriefBrain,
}

/// A repo to read, at its latest default branch. Nothing written there is kept or submitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadCheckout {
    pub repo: RepoName,
    pub path: PathBuf,
}

/// The signed-off version of a design, written byte for byte in a file that is only to be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedDesign {
    pub project: ProjectId,
    pub name: Line,
    pub version: u32,
    pub path: PathBuf,
}

/// What the role asks for. It comes from the item, not from the plume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Job {
    /// Make a work item's outcome true.
    Build {
        branch: BranchName,
        beginning: Beginning,
        /// Files to resolve in a merge with the default branch or with needed work that was left
        /// open.
        conflicts: Vec<PathBuf>,
        /// Needed work to merge once the open merge is finished.
        unmerged: Vec<Needed>,
    },
    /// Judge finished work, in a checkout nothing is kept from.
    Verify {
        commit: CommitId,
        work: Box<ItemDetail>,
        /// The checks Plumage ran on exactly that commit. `None` if no results came with it, as
        /// from an older server.
        checked: Option<Checked>,
        /// The checks this roost gives work in the repo that names none. Work that names none
        /// ran none of them, so it cannot pass.
        repo_checks: Vec<CheckCommand>,
    },
}

/// What a builder's files started as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Beginning {
    Fresh,
    /// The plume already held the item, and its files are as it left them.
    Resumed,
    /// Work saved on this branch, brought up to date with the default branch.
    Continued(BranchName),
    /// The commit a verifier turned down, for the builder to put right.
    Reworking(CommitId),
    /// The progress log names this branch, but this machine does not have it, so the files are the
    /// default branch's.
    WithoutSavedWork(BranchName),
}

/// The larger item this one is part of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parent {
    pub name: ItemName,
    pub outcome: Option<Outcome>,
}

/// A prerequisite that is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub name: ItemName,
    pub outcome: Option<Outcome>,
    pub summary: Option<Prose>,
}

impl Parent {
    pub(super) fn of(item: ItemDetail) -> Self {
        Self {
            name: item.card.name,
            outcome: item.brief.outcome,
        }
    }
}

impl Finished {
    pub(super) fn of(item: ItemDetail) -> Option<Self> {
        match item.card.state {
            CardState::Done { .. } => Some(Self {
                name: item.card.name,
                outcome: item.brief.outcome,
                summary: item.result.map(|result| result.summary),
            }),
            CardState::Open | CardState::Waiting(_) | CardState::Claimed { .. } => None,
        }
    }
}
