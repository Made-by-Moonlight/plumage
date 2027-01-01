use std::collections::BTreeMap;
use std::future::Future;

use plumage_kernel::{BranchName, CommitId, Fault, RepoName, UnixMillis};

use crate::{HostUnfit, RepoSource, Toolchain};

/// A pull request on the forge, as it is right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    pub number: u64,
    /// What its forge calls it, such as `pull request #7` or `merge request !7`.
    pub name: String,
    pub branch: BranchName,
    /// The commit the branch is at.
    pub head: CommitId,
    pub merged: bool,
    /// Somebody closed it without a merge.
    pub closed: bool,
    /// The commit the merge put on the default branch, once the pull request is merged.
    pub merge_commit: Option<CommitId>,
    /// Where a person sees the pull request, such as its page on the forge.
    pub url: String,
}

/// Where the pull request of a branch stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullState {
    Open,
    Merged,
    /// It was closed and not merged.
    Closed,
    /// The branch never had a pull request.
    Missing,
}

/// Most branches asked about in one [`Forge::look_at_pulls`], which the forge answers in one
/// request.
pub const MOST_PULLS_PER_LOOK: usize = 50;

/// Where the pull request of a branch stands, as one batched look tells it, without the detail of
/// its checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullLook {
    pub state: PullState,
    /// The commit its branch is at; `None` where the branch has no pull request.
    pub head: Option<CommitId>,
    /// What the checks of the head say together; `None` where the forge does not say in a batch,
    /// or nothing was reported.
    pub checks: Option<CiState>,
    /// Whether it merges cleanly into the default branch; `None` until the forge has worked it
    /// out, or where it does not say in a batch.
    pub mergeable: Option<bool>,
}

/// The branches of one repo to look at in a batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoLookup {
    pub repo: RepoSource,
    pub branches: Vec<BranchName>,
    /// Also list the branches of its open pull requests that changed last, so that one that was
    /// settled and opened again is seen without asking about it.
    pub open_ones: bool,
}

/// How much of the forge's allowance of requests is left, as the forge itself says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowance {
    pub remaining: u32,
    pub limit: u32,
    /// When it is full again.
    pub resets_at: UnixMillis,
}

impl Allowance {
    /// Whether less than `percent` of the allowance is left.
    pub fn below(&self, percent: u32) -> bool {
        u64::from(self.remaining) * 100 < u64::from(self.limit) * u64::from(percent)
    }

    /// What is left, as a whole percentage.
    pub fn percent_left(&self) -> u32 {
        let limit = u64::from(self.limit.max(1));
        u32::try_from(u64::from(self.remaining) * 100 / limit).unwrap_or(100)
    }
}

/// What one batched look found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullLooks {
    /// Every branch asked about, by its repo.
    pub looks: BTreeMap<(RepoName, BranchName), PullLook>,
    /// The branches of recently changed open pull requests, for each repo whose were asked for.
    pub open: BTreeMap<RepoName, Vec<BranchName>>,
    /// What is left of the allowance, where the forge says.
    pub allowance: Option<Allowance>,
}

/// A pull request that has settled: merged, closed, or never opened. It is not asked about again
/// unless it shows up among the open ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettledPull {
    pub repo: RepoName,
    pub branch: BranchName,
    pub state: PullState,
}

/// What the forge's checks say about one exact commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiState {
    /// The repo has no checks on its forge, so there is nothing to wait for.
    Absent,
    /// The repo has checks, but none has been reported on this commit: they have not started yet,
    /// or none covers what it changes.
    Unreported,
    /// Some have been reported and not all have finished.
    Pending,
    Passed,
    Failed,
}

/// One failed check of a commit, as the forge reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedCheck {
    pub job: String,
    /// The step that failed, where the forge says which.
    pub step: Option<String>,
    /// The lines up to and including the first error, with some before it, where the log marks
    /// errors. Empty where it does not, or keeps no log.
    pub first_error: Vec<String>,
    /// The end of the log, as the forge printed it, without what `first_error` holds. Empty where
    /// it keeps no log.
    pub log_tail: Vec<String>,
}

/// How the release workflow's run on one commit of the default branch stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseState {
    /// It has not finished, or has not started.
    Running,
    Passed,
    /// It ended without a release, whatever the reason: a failed job, a time out, a cancel.
    Failed,
}

/// The release workflow's run on one commit, as the forge says it is now. A run that is started
/// again keeps its link and shows the state of its latest attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseRun {
    pub state: ReleaseState,
    /// Where a person sees the run.
    pub url: String,
}

/// A pull request could not be found or opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenPullRequestError {
    #[error("the branch {0} is not on the forge")]
    BranchNotPushed(BranchName),
    #[error("the forge could not be reached: {0}")]
    ForgeUnreachable(String),
    /// The forge's allowance of requests is used up for now, which says nothing about the login
    /// or the remote.
    #[error("the forge's allowance of requests is used up for now: {0}")]
    OutOfAllowance(String),
    #[error("the pull request could not be opened")]
    Unavailable(#[source] Fault),
}

/// How a pull request is merged. Without a merge commit, so the default branch stays linear, unless
/// the repo's own rules put one on every merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeMethod {
    /// Puts the verified commits on the default branch as they are.
    Rebase,
    /// Folds them into one commit. Only for a repo that refuses rebase.
    Squash,
}

/// The checks of a commit could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReadCiError {
    #[error("the forge does not know the commit {0}")]
    UnknownCommit(CommitId),
    #[error("the forge could not be reached: {0}")]
    ForgeUnreachable(String),
    /// The forge's allowance of requests is used up for now.
    #[error("the forge's allowance of requests is used up for now: {0}")]
    OutOfAllowance(String),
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
    /// The repo does not allow this merge method, or the pull request may not be merged yet.
    #[error("the forge does not allow this merge")]
    MethodNotAllowed,
    /// The branch was behind the default branch. The forge was asked to update it, which moves
    /// its head, so the checks must run again before another merge is tried.
    #[error("the branch was behind the default branch and has been updated")]
    Behind,
    /// The forge has not yet worked out whether the pull request is clean. Ask again soon.
    #[error("the forge has not yet said whether the pull request is clean")]
    Computing,
    /// The forge says the pull request is not clean, so it was not merged.
    #[error("the pull request is not clean: {state}")]
    NotClean { state: String },
    #[error("the forge could not be reached: {0}")]
    ForgeUnreachable(String),
    /// The forge's allowance of requests is used up for now.
    #[error("the forge's allowance of requests is used up for now: {0}")]
    OutOfAllowance(String),
    #[error("the pull request could not be merged")]
    Unavailable(#[source] Fault),
}

/// What a forge's own program says about its login to a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostLogin {
    LoggedIn,
    NotLoggedIn,
    /// The program is in none of the folders that are looked in.
    NoProgram,
    /// The host did not answer the program, so ask again later.
    Unreachable(String),
    /// The program failed in another way, in its own words.
    Failed(String),
}

/// The forge a repo's pull requests live on. Implemented in `client/adapters/github` and
/// `client/adapters/gitlab`, where a pull request is a merge request. Every call asks the forge
/// what is true now, so a roost that restarts mid-way can go on.
pub trait Forge: Send + Sync {
    /// Looks for the forge's program in this toolchain's folders before the roost's own `PATH`,
    /// from the next call on.
    fn use_toolchain(&self, toolchain: &Toolchain);

    /// Whether work in the repo can be finished on its host: this machine's login to it is one
    /// this forge can open and merge with.
    fn finishes_on(&self, repo: &RepoSource) -> impl Future<Output = Result<(), HostUnfit>> + Send;

    /// The pull request for a pushed branch, which is opened if there is none. Calling it again
    /// returns the same pull request. An open one gets this title if the title is a semantic commit
    /// subject and its own is not.
    fn find_or_open(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        title: &str,
    ) -> impl Future<Output = Result<PullRequest, OpenPullRequestError>> + Send;

    /// The pull request for a branch if there is one, without opening any: the open one before a
    /// merged one, and a merged one before one that was closed.
    fn find(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> impl Future<Output = Result<Option<PullRequest>, OpenPullRequestError>> + Send;

    /// Where the pull requests of many branches stand, in as few requests as the forge allows:
    /// one for up to [`MOST_PULLS_PER_LOOK`] branches over all repos of a host where it can answer
    /// in a batch. Every branch asked about is in the answer.
    fn look_at_pulls(
        &self,
        lookups: &[RepoLookup],
    ) -> impl Future<Output = Result<PullLooks, OpenPullRequestError>> + Send;

    /// Closes the open pull request of the branch with `comment` on it, and leaves the branch.
    /// Nothing happens where the branch has no open pull request.
    fn close(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
        comment: &str,
    ) -> impl Future<Output = Result<(), OpenPullRequestError>> + Send;

    /// What the checks say about exactly this commit, whatever else the branch holds. Where the
    /// forge names the checks the branch requires, only those count, and a failed check that is
    /// not required does not. Where none are named, every check counts. Where which are required
    /// cannot be read, that is [`ReadCiError::Unavailable`]. Checks that go on only once a person
    /// starts them are [`ReadCiError::Unavailable`], which says so.
    fn ci_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<CiState, ReadCiError>> + Send;

    /// The failed checks of exactly this commit, each with its failed step and the end of its log.
    /// The log is whatever the forge printed, with the secrets it masked still masked.
    fn failures_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Vec<FailedCheck>, ReadCiError>> + Send;

    /// Runs the failed checks of exactly this commit again, for a failure that may be a flake. A
    /// check the forge refuses to run again is not an error: it stays failed.
    fn rerun_failed(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<(), ReadCiError>> + Send;

    /// The run of the repo's release workflow on this commit of the default branch. `None` where
    /// the repo has no release workflow, the forge has none, or no run of it has been seen on the
    /// commit, which is not an error.
    fn release_at(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Option<ReleaseRun>, ReadCiError>> + Send;

    /// Merges the pull request by `method`, with a merge commit only where the repo makes one of
    /// every merge. Only if the branch is still at `head`. Returns the commit the default branch is now at.
    fn merge(
        &self,
        repo: &RepoSource,
        number: u64,
        head: &CommitId,
        method: MergeMethod,
    ) -> impl Future<Output = Result<CommitId, MergeError>> + Send;
}
