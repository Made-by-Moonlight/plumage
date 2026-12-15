use std::fmt;
use std::future::Future;
use std::path::PathBuf;

use plumage_kernel::{BranchName, CommitId, Fault, ItemName, PlumeName, RepoName};

/// Where a repo really lives. Left out of debug output because it may hold a password.
#[derive(Clone, PartialEq, Eq)]
pub struct RemoteAddress(String);

impl RemoteAddress {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RemoteAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteAddress").finish_non_exhaustive()
    }
}

/// A repo and the address the roost reaches it at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoSource {
    pub name: RepoName,
    pub remote: RemoteAddress,
}

/// One plume's place to work on one repo. It has the same path for every item.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub plume: PlumeName,
    pub repo: RepoName,
}

/// What an item's branch starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartFrom {
    /// The latest commit of the repo's default branch.
    DefaultBranch,
    Commit(CommitId),
    /// Saved or published work, brought up to date with the default branch.
    Saved(BranchName),
}

/// A workspace to make ready for an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkOrder {
    pub plume: PlumeName,
    pub repo: RepoSource,
    pub item: ItemName,
    pub start: StartFrom,
}

/// What a saved branch holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedKind {
    /// What was checked out, with staged, changed and untracked files as commits on top. This is
    /// the one to continue from.
    Work,
    Stash,
    /// Another local branch, tag or other ref, by its full name.
    Ref(String),
    /// The other side of a merge, rebase, cherry-pick or revert that was not finished.
    Unfinished,
}

/// Work kept on a branch of this machine's own copy of the repo. It is not on the remote until
/// [`Workspaces::publish_saved`] puts it there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedWork {
    pub branch: BranchName,
    pub commit: CommitId,
    pub kind: SavedKind,
}

/// What an item left in a workspace, and where it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftovers {
    /// The item it came from.
    pub item: ItemName,
    pub saved: Vec<SavedWork>,
    /// Set when the workspace held other repositories, which a branch cannot hold. The whole
    /// workspace is here: still in place after [`Workspaces::save`], or moved out of the way by
    /// [`Workspaces::prepare`] for a person to look at and delete.
    pub kept: Option<PathBuf>,
    /// Files this item's ignore rules hid that the next item does not ignore. They were deleted,
    /// or overwritten by the next item's own.
    pub dropped: Vec<PathBuf>,
}

/// A workspace ready for a new agent session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub path: PathBuf,
    pub branch: BranchName,
    /// The commit checked out.
    pub commit: CommitId,
    /// Files to resolve in a merge with the default branch, which is left open for the agent.
    pub conflicts: Vec<PathBuf>,
    /// What earlier items left behind. Returned again if the same item is prepared again, so it
    /// is not lost if the caller stops before recording it.
    pub leftovers: Vec<Leftovers>,
}

/// A workspace handed back as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resumed {
    pub path: PathBuf,
    pub branch: BranchName,
    /// As in [`Prepared::leftovers`].
    pub leftovers: Vec<Leftovers>,
    /// Git lock files left by a process that is gone, now removed.
    pub removed_locks: Vec<PathBuf>,
}

/// A branch that is now on the remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub branch: BranchName,
    pub commit: CommitId,
}

/// Saving work failed. The workspace was not changed.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    #[error("git is still running in the workspace, as processes {0:?}")]
    InUse(Vec<u32>),
    #[error("another operation is still using the workspace or repo")]
    Busy,
    /// Trying again will not help; a person has to look.
    #[error("the workspace cannot be read: {0}")]
    Damaged(String),
    #[error("the workspace could not be saved")]
    Unavailable(#[source] Fault),
}

/// Preparing a workspace failed. Nothing in it is lost, and no agent may start in it.
#[derive(Debug, thiserror::Error)]
pub enum PrepareError {
    /// What was there could not be saved, so it was not cleaned.
    #[error("the work already in the workspace could not be saved")]
    NotSaved(#[source] SaveError),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    #[error("the remote has no default branch")]
    NoDefaultBranch,
    #[error("the repo has no commit {0}")]
    UnknownCommit(CommitId),
    #[error("the repo has no branch {0}")]
    UnknownBranch(BranchName),
    #[error("another operation is still using the workspace or repo")]
    Busy,
    #[error("the workspace could not be prepared")]
    Unavailable(#[source] Fault),
}

/// A workspace could not be handed back.
#[derive(Debug, thiserror::Error)]
pub enum ResumeError {
    /// Also the answer when preparing it for the item never finished.
    #[error("the workspace does not hold this item")]
    NotHeld { holds: Option<ItemName> },
    #[error("git is still running in the workspace, as processes {0:?}")]
    InUse(Vec<u32>),
    #[error("another operation is still using the workspace")]
    Busy,
    #[error("the workspace cannot be read: {0}")]
    Damaged(String),
    #[error("the workspace could not be resumed")]
    Unavailable(#[source] Fault),
}

/// A branch was not put on the remote.
#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    #[error("the workspace does not hold this item")]
    NotHeld { holds: Option<ItemName> },
    #[error("there is no branch {0} to publish")]
    UnknownBranch(BranchName),
    /// The remote branch has commits this one lacks. It is never overwritten.
    #[error("the remote branch has moved on")]
    RemoteMoved,
    /// The remote said no, for example because the branch is protected.
    #[error("the remote refused the branch: {0}")]
    Refused(String),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    #[error("the workspace cannot be read: {0}")]
    Damaged(String),
    #[error("another operation is still using the workspace or repo")]
    Busy,
    #[error("the branch could not be published")]
    Unavailable(#[source] Fault),
}

/// A merged branch was not deleted.
#[derive(Debug, thiserror::Error)]
pub enum DeleteBranchError {
    /// Something was added after the merge, so the branch was kept.
    #[error("the branch is now at {now_at}, not at the commit that was merged")]
    RemoteMoved { now_at: CommitId },
    #[error("the remote refused to delete the branch: {0}")]
    Refused(String),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    #[error("another operation is still using the repo")]
    Busy,
    #[error("the branch could not be deleted")]
    Unavailable(#[source] Fault),
}

/// A checkout for a verifier could not be opened or thrown away.
#[derive(Debug, thiserror::Error)]
pub enum ReviewError {
    #[error("the repo has no commit {0}")]
    UnknownCommit(CommitId),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    #[error("git is still running in the checkout, as processes {0:?}")]
    InUse(Vec<u32>),
    #[error("another operation is still using the checkout or repo")]
    Busy,
    #[error("the checkout could not be opened or thrown away")]
    Unavailable(#[source] Fault),
}

/// Gives plumes clean places to work and keeps what they leave behind. Implemented with git in
/// `client/adapters/git`.
///
/// Every call can be repeated, and finishes what an earlier call was stopped in the middle of.
/// Stop the plume's session before calling anything but [`publish`](Self::publish) and
/// [`publish_saved`](Self::publish_saved).
pub trait Workspaces: Send + Sync {
    /// Saves whatever the workspace holds, then makes it clean on a new branch for the item. Files
    /// the new branch ignores stay. To go back to an item and keep its changes, use
    /// [`resume`](Self::resume).
    fn prepare(
        &self,
        order: &WorkOrder,
    ) -> impl Future<Output = Result<Prepared, PrepareError>> + Send;

    /// Hands back the workspace as the item left it, half-finished merges included, after removing
    /// what would stop git from working.
    fn resume(
        &self,
        place: &Place,
        item: &ItemName,
    ) -> impl Future<Output = Result<Resumed, ResumeError>> + Send;

    /// Saves everything that exists only in the workspace and leaves the workspace as it is. Works
    /// without the remote. `None` if there was nothing to save.
    fn save(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<Option<Leftovers>, SaveError>> + Send;

    /// Puts the commits on the item's branch on the remote. Uncommitted changes are not included.
    fn publish(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        item: &ItemName,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send;

    /// Puts a saved branch on the remote, so another machine can continue from it.
    fn publish_saved(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send;

    /// Deletes the item's branch from the remote, if it is still at the commit that was merged.
    /// Saved branches stay. A branch that is already gone is fine.
    fn delete_branch(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        merged: &CommitId,
    ) -> impl Future<Output = Result<(), DeleteBranchError>> + Send;

    /// Opens a checkout of exactly this commit for a verifier and returns its path. It shares
    /// nothing with any workspace. One opened earlier for the same plume and repo is thrown away.
    fn open_review(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<PathBuf, ReviewError>> + Send;

    /// Throws the checkout away with everything in it.
    fn close_review(&self, place: &Place) -> impl Future<Output = Result<(), ReviewError>> + Send;
}

#[cfg(test)]
mod tests {
    use super::RemoteAddress;

    #[test]
    fn debug_output_hides_an_address_that_may_hold_a_password() {
        let remote = RemoteAddress::new("https://me:s3cret@example.com/repo");
        assert!(!format!("{remote:?}").contains("s3cret"));
        assert!(remote.as_str().contains("s3cret"));
    }
}
