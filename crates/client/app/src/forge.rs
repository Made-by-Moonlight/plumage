use std::future::Future;

use plumage_kernel::{BranchName, CommitId, Fault};

use crate::RepoSource;

/// A pull request on the forge, as it is right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    pub branch: BranchName,
    /// The commit the branch is at.
    pub head: CommitId,
    pub merged: bool,
}

/// What the forge's checks say about one exact commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiState {
    /// Nothing has finished, or nothing has been reported yet.
    Pending,
    Passed,
    Failed,
}

/// A pull request could not be found or opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenPullRequestError {
    #[error("the branch {0} is not on the forge")]
    BranchNotPushed(BranchName),
    #[error("the forge could not be reached: {0}")]
    ForgeUnreachable(String),
    #[error("the pull request could not be opened")]
    Unavailable(#[source] Fault),
}

/// The checks of a commit could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadCiError {
    #[error("the forge does not know the commit {0}")]
    UnknownCommit(CommitId),
    #[error("the forge could not be reached: {0}")]
    ForgeUnreachable(String),
    #[error("the checks could not be read")]
    Unavailable(#[source] Fault),
}

/// A pull request was not merged. Nothing was merged unless the variant says so.
#[derive(Debug, thiserror::Error)]
pub enum MergeError {
    /// The branch has commits the caller did not verify, so nothing was merged.
    #[error("the branch is now at {now_at}, not at the commit that was verified")]
    HeadMoved { now_at: CommitId },
    #[error("the pull request is already merged")]
    AlreadyMerged,
    #[error("the branch conflicts with the default branch")]
    Conflict,
    /// The repo does not allow merge commits, or the pull request may not be merged yet.
    #[error("the forge does not allow this merge")]
    MethodNotAllowed,
    #[error("the forge could not be reached: {0}")]
    ForgeUnreachable(String),
    #[error("the pull request could not be merged")]
    Unavailable(#[source] Fault),
}

/// The forge a repo's pull requests live on. Implemented in `client/adapters/github`. Every call
/// asks the forge what is true now, so a roost that restarts mid-way can go on.
pub trait Forge: Send + Sync {
    /// The pull request for a pushed branch, which is opened if there is none. Calling it again
    /// returns the same pull request.
    fn find_or_open(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        title: &str,
    ) -> impl Future<Output = Result<PullRequest, OpenPullRequestError>> + Send;

    /// What the checks say about exactly this commit, whatever else the branch holds.
    fn ci_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<CiState, ReadCiError>> + Send;

    /// Runs the failed checks of exactly this commit again, for a failure that may be a flake.
    fn rerun_failed(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<(), ReadCiError>> + Send;

    /// Merges the pull request with a merge commit, never squashed or rebased, so the commits
    /// that were verified stay in the default branch's history. Only if the branch is still at
    /// `head`. Returns the merge commit.
    fn merge(
        &self,
        repo: &RepoSource,
        number: u64,
        head: &CommitId,
    ) -> impl Future<Output = Result<CommitId, MergeError>> + Send;
}
