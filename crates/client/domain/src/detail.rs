use plumage_kernel::{
    BranchName, CheckCommand, CheckOutput, CommitId, Decision, DecisionId, ItemEdit, ItemName,
    Line, Outcome, PlumeName, Prose, Question, RepoName, UnixMillis,
};

use crate::Card;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Brief {
    pub outcome: Option<Outcome>,
    pub why: Option<Prose>,
    pub repo: Option<RepoName>,
    pub base_commit: Option<CommitId>,
    pub paths: Vec<Line>,
    pub out_of_scope: Vec<Line>,
    pub checks: Vec<CheckCommand>,
    pub judge: Vec<Line>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Links {
    pub parent: Option<ItemName>,
    pub needs: Vec<ItemName>,
    pub reworks: Option<ItemName>,
    pub decision: Option<Line>,
    pub decided_in: Option<DecisionId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressEntry {
    pub plume: PlumeName,
    pub at: UnixMillis,
    pub done: Prose,
    pub learned: Option<Prose>,
    pub left: Option<Prose>,
    pub branch: Option<BranchName>,
    pub commit: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRun {
    pub command: CheckCommand,
    pub passed: bool,
    pub output: Option<CheckOutput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub at: UnixMillis,
    pub runs: Vec<CheckRun>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkResult {
    pub summary: Prose,
    pub final_commit: Option<CommitId>,
    pub checked: Option<Checked>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDetail {
    pub now: UnixMillis,
    pub card: Card,
    pub brief: Brief,
    pub links: Links,
    pub progress: Vec<ProgressEntry>,
    pub result: Option<WorkResult>,
    pub questions: Vec<Question>,
    pub decision: Option<Decision>,
    pub edits: Vec<ItemEdit>,
}
