use plumage_kernel::{BranchName, CheckOutput, CommitId, PlumeName, Prose, UnixMillis};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressNote {
    pub done: Prose,
    pub learned: Option<Prose>,
    pub left: Option<Prose>,
    pub branch: Option<BranchName>,
    pub commit: Option<CommitId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressEntry {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub note: ProgressNote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkResult {
    pub summary: Prose,
    pub final_commit: Option<CommitId>,
    pub check_output: Option<CheckOutput>,
}
