use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};

use plumage_kernel::{
    BranchName, ChatImage, ChatMessage, CheckCommand, CommitId, Craft, Fault, ItemName, KeptDesign,
    Line, PlumeName, RepoName,
};

use crate::{GitIdentity, InspectError, RepoProblem, Toolchain};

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

    /// The address to show a person: a password in it is hidden.
    pub fn shown(&self) -> String {
        let Some((scheme, rest)) = self.0.split_once("://") else {
            return self.0.clone();
        };
        let authority = rest.split('/').next().unwrap_or_default();
        let Some((user, host)) = authority.rsplit_once('@') else {
            return self.0.clone();
        };
        let Some((name, _password)) = user.split_once(':') else {
            return self.0.clone();
        };
        let path = &rest[authority.len()..];
        format!("{scheme}://{name}:***@{host}{path}")
    }

    /// The host the repo lives on, in lower case and without a port, and its path there without
    /// `.git`. None for a folder on this machine or an address that names no host.
    pub fn host_and_path(&self) -> Option<(String, &str)> {
        let raw = self.0.trim();
        let (authority, path) = match raw.split_once("://") {
            Some((scheme, rest)) => {
                let known = ["https", "http", "ssh", "git"]
                    .iter()
                    .any(|known| scheme.eq_ignore_ascii_case(known));
                known.then(|| rest.split_once('/')).flatten()?
            }
            None if raw.starts_with(['/', '.']) => return None,
            None => raw
                .split_once(':')
                .filter(|(authority, _)| !authority.contains('/'))?,
        };
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_user, host)| host);
        let host = match host.split_once(':') {
            Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => {
                host
            }
            Some(_) => return None,
            None => host,
        };
        if host.is_empty() || !host.chars().all(is_plain) {
            return None;
        }
        let path = path.strip_prefix('/').unwrap_or(path);
        let path = path.strip_suffix('/').unwrap_or(path);
        let path = path.strip_suffix(".git").unwrap_or(path);
        let whole = path.split('/').all(|segment| {
            !segment.is_empty()
                && segment != "."
                && segment != ".."
                && segment.chars().all(is_plain)
        });
        whole.then(|| (host.to_ascii_lowercase(), path))
    }
}

fn is_plain(c: char) -> bool {
    !c.is_whitespace() && !matches!(c, '/' | '\\' | '?' | '#' | '@' | ':')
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
    /// The checks an item in this repo gets when it is claimed naming none of its own.
    pub checks: Vec<CheckCommand>,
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

/// Finished work that an item needs, which the default branch may not have yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Needed {
    pub item: ItemName,
    /// The commit the needed item finished with.
    pub commit: CommitId,
}

/// A workspace to make ready for an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkOrder {
    pub plume: PlumeName,
    pub repo: RepoSource,
    pub item: ItemName,
    pub start: StartFrom,
    /// Merged in after the start, in this order, unless what is checked out already has it.
    pub needs: Vec<Needed>,
}

/// The folder to have ready before a session starts, when nobody knows yet which item it will get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub plume: PlumeName,
    pub repo: RepoSource,
    /// The item the plume holds, if it holds one. Its work is left as it is.
    pub holding: Option<ItemName>,
}

/// A commit for a verifier to check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewOrder {
    pub plume: PlumeName,
    pub repo: RepoSource,
    /// The verification, not the work it checks.
    pub item: ItemName,
    pub commit: CommitId,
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
    /// Files to resolve in a merge with the default branch or with needed work, which is left
    /// open for the agent.
    pub conflicts: Vec<PathBuf>,
    /// Needed work not merged in because a merge was left open first. The agent merges it once
    /// that merge is finished.
    pub unmerged: Vec<Needed>,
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

/// A checkout for a verifier to look at and run. Nothing done in it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub path: PathBuf,
    /// As in [`Prepared::leftovers`].
    pub leftovers: Vec<Leftovers>,
}

/// A copy of the work in a workspace, taken without changing it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Saved {
    /// Everything that was checked out, uncommitted files included, as one commit that can be
    /// reviewed. `None` if the workspace holds no item, or holds a review.
    pub commit: Option<CommitId>,
    /// What existed only in the workspace. `None` if that was nothing.
    pub leftovers: Option<Leftovers>,
    /// A merge, rebase, cherry-pick or revert is not finished, so the files may hold conflicts.
    pub merge_open: bool,
}

/// The work in a workspace, captured as a commit to submit.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Submitted {
    /// Everything that was checked out, uncommitted files included, as one commit. `None` if the
    /// workspace holds no item, holds a review, has an open merge, or has `uncommitted` files.
    pub commit: Option<CommitId>,
    /// The files that differ from the last commit, new ones included and ignored ones not, sorted,
    /// if no subject was given to commit them under. Then nothing was captured.
    pub uncommitted: Vec<String>,
    /// A merge, rebase, cherry-pick or revert is not finished, so the files may hold conflicts.
    pub merge_open: bool,
}

/// An item's finished work to move onto the latest default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayOrder {
    pub plume: PlumeName,
    pub repo: RepoSource,
    /// The needed commit the item was built on. The default branch may hold a squashed or rebased
    /// copy of it instead.
    pub needed: CommitId,
    /// The last commit of the item's work.
    pub tip: CommitId,
}

/// The item's own commits, now on top of the default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replayed {
    /// The new last commit. Nothing has verified it yet.
    pub commit: CommitId,
}

/// A branch that is now on the remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub branch: BranchName,
    pub commit: CommitId,
}

/// The files a workspace's work changes, and the files the default branch has changed since the
/// work branched from it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    /// Everything the work differs in from where it branched, uncommitted files included, as
    /// paths from the root of the repo.
    pub own: Vec<String>,
    /// What the default branch has changed since then. Empty once the work has it merged in.
    pub main: Vec<String>,
    /// The default branch's latest commit this machine knows, to merge in. `None` if it has none.
    pub default: Option<CommitId>,
}

impl Reach {
    /// The files both sides changed, which is where merging them conflicts.
    #[must_use]
    pub fn contested(&self) -> Vec<String> {
        self.own
            .iter()
            .filter(|file| self.main.contains(file))
            .cloned()
            .collect()
    }
}

/// What a workspace changes could not be read.
#[derive(Debug, thiserror::Error)]
pub enum ReachError {
    #[error("another operation is still using the workspace or repo")]
    Busy,
    /// Trying again will not help; a person has to look.
    #[error("the workspace cannot be read: {0}")]
    Damaged(String),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    #[error("what the workspace changes could not be read")]
    Unavailable(#[source] Fault),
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
    /// Files the repo keeps with Git LFS are not all here, or git-lfs is not. Nobody gets to work
    /// with pointers in their place.
    #[error("large files are missing: {0}")]
    LargeFiles(String),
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

/// Whether a commit can be merged into the latest default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mergeability {
    Clean,
    /// The files git cannot merge by itself.
    Conflicts(Vec<PathBuf>),
}

/// What a commit changes against the latest default branch, and what the repo itself says needs a
/// person.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub files: Vec<PathBuf>,
    /// The text of `tools/rules.toml` on the latest default branch, never the commit's own. `None` for a repo without one.
    pub rules: Option<String>,
    /// The first line of each commit it adds, newest first, without merge commits.
    pub subjects: Vec<String>,
    /// Whether the commit is already part of the default branch, so there is nothing to merge.
    pub on_default: bool,
    /// Each changed `.sql` file with its text at the commit, so that work that deletes or
    /// converts stored data can be found.
    pub scripts: Vec<(PathBuf, String)>,
}

/// Whether a commit merges, or what it changes, could not be found out.
#[derive(Debug, thiserror::Error)]
pub enum MergeabilityError {
    #[error("the repo has no commit {0}")]
    UnknownCommit(CommitId),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    #[error("another operation is still using the repo")]
    Busy,
    #[error("the merge could not be tried")]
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

/// The item's own commits were not moved onto the default branch. Nothing was changed.
#[derive(Debug, thiserror::Error)]
pub enum ReplayError {
    #[error("the repo has no commit {0}")]
    UnknownCommit(CommitId),
    /// The work does not grow from the needed commit, so there is no fork point.
    #[error("{tip} was not built on {needed}")]
    Unrelated { needed: CommitId, tip: CommitId },
    /// The rebase was aborted. The item has to be reworked on the default branch.
    #[error("the work clashes with the default branch in {0:?}")]
    Conflict(Vec<PathBuf>),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    #[error("the remote has no default branch")]
    NoDefaultBranch,
    #[error("another operation is still using the workspace or repo")]
    Busy,
    #[error("the work could not be replayed")]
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

/// A checkout for a verifier could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum ReviewError {
    /// What was there could not be saved, so it was not cleaned.
    #[error("the work already in the workspace could not be saved")]
    NotSaved(#[source] SaveError),
    #[error("the repo has no commit {0}")]
    UnknownCommit(CommitId),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    /// Files the repo keeps with Git LFS are not all here, or git-lfs is not. Nobody gets to work
    /// with pointers in their place.
    #[error("large files are missing: {0}")]
    LargeFiles(String),
    #[error("another operation is still using the workspace or repo")]
    Busy,
    #[error("the checkout could not be opened")]
    Unavailable(#[source] Fault),
}

/// What to do with work that cannot be saved when its workspace is to be deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum UnsavedWork {
    /// Delete nothing.
    #[default]
    Keep,
    /// Delete it for good. Only a person may choose this.
    Delete,
}

/// A workspace was not deleted, or not completely. Trying again carries on.
#[derive(Debug, thiserror::Error)]
pub enum DiscardError {
    /// [`Workspaces::pack_up`] comes first.
    #[error("it still holds work that was not saved")]
    NotPackedUp,
    #[error("git is still running in it, as processes {0:?}")]
    InUse(Vec<u32>),
    #[error("another operation is still using the workspace or repo")]
    Busy,
    /// Trying again will not help; a person has to look.
    #[error("the workspace cannot be read: {0}")]
    Damaged(String),
    #[error("it could not be deleted")]
    Unavailable(#[source] Fault),
}

/// Build output could not be removed from a workspace. What it held besides stays.
#[derive(Debug, thiserror::Error)]
pub enum CleanError {
    #[error("another operation is still using the workspace")]
    Busy,
    #[error("git is still running in the workspace, as processes {0:?}")]
    InUse(Vec<u32>),
    #[error("build output could not be removed")]
    Unavailable(#[source] Fault),
}

/// What [`Workspaces::trim`] left on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trimmed {
    /// How many workspaces had their build output removed.
    pub cleared: usize,
    /// What all workspaces take together now, in bytes.
    pub size: u64,
    /// What the workspaces of plumes holding work take, in bytes, which is part of `size`. Nothing
    /// is removed from them.
    pub in_progress: u64,
    /// The workspaces that could not be cleaned, and were left for the next time.
    pub failed: Vec<PathBuf>,
    /// What lies beside the trees and is not Plumage's, which is never removed.
    pub strangers: Vec<Stranger>,
}

/// What the disk the workspaces are on has room for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    /// Bytes that can still be written.
    pub free: u64,
    /// Bytes the disk holds.
    pub total: u64,
}

/// A file or folder in a workspace that Plumage did not make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stranger {
    pub path: PathBuf,
    /// Its size in bytes.
    pub size: u64,
}

/// What became of this machine's own copy of a repo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedCopy {
    Deleted,
    /// It stays, because another plume's workspace needs it.
    InUse,
    /// It stays, because saved or submitted work exists only there.
    HoldsSavedWork(PathBuf),
}

/// Submitted work to run checks on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutOrder {
    pub plume: PlumeName,
    pub repo: RepoSource,
    pub commit: CommitId,
    /// Set between checks of the same submission, so that the next one need not build everything
    /// again: files that the commit ignores stay.
    pub keep_ignored: bool,
}

/// The latest default branch of a repo, for a designer plume to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadingOrder {
    pub plume: PlumeName,
    pub repo: RepoSource,
    /// Put in [`PICTURES_FOLDER`] of the checkout, for the session to look at.
    pub pictures: Vec<Picture>,
}

/// The folder of a reading checkout that holds the pictures people attached to the chat. Nothing
/// there is kept.
pub const PICTURES_FOLDER: &str = ".plumage-pictures";

/// The pictures the messages of a brief carry, as the files the designer's agent opens. The same
/// file name is found again by [`picture_file`].
pub(crate) fn pictures_of(messages: &[ChatMessage]) -> Vec<Picture> {
    messages
        .iter()
        .enumerate()
        .flat_map(|(message, said)| {
            said.images
                .iter()
                .enumerate()
                .map(move |(position, image)| Picture {
                    file: picture_file(message, position, image),
                    bytes: image.bytes.clone(),
                })
        })
        .collect()
}

/// The name of the file that holds the `position`th picture of the `message`th message.
pub(crate) fn picture_file(message: usize, position: usize, image: &ChatImage) -> String {
    let stem: String = image
        .name
        .as_str()
        .chars()
        .take_while(|c| *c != '.')
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!(
        "{}-{}-{}.{}",
        message + 1,
        position + 1,
        stem,
        image.kind.extension()
    )
}

/// A picture of the chat, as a file the designer's agent can open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// The file's name in [`PICTURES_FOLDER`]; one that holds no folder separator.
    pub file: String,
    pub bytes: Vec<u8>,
}

/// How current what a designer reads is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Freshness {
    /// The latest default branch, fetched just now.
    Latest,
    /// The last copy this machine has of it, because the remote could not be reached.
    Behind { why: String },
    /// An empty folder, because the remote could not be reached and no copy was ever made.
    Missing { why: String },
}

/// The folder a designer reads, and how current it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub path: PathBuf,
    pub freshness: Freshness,
}

/// Another repo for a session to read beside its workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOrder {
    pub plume: PlumeName,
    /// The repo of the workspace it goes beside.
    pub beside: RepoName,
    pub repo: RepoSource,
}

/// A signed-off design for a session to read beside its workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignOrder {
    pub plume: PlumeName,
    /// The repo of the workspace it goes beside.
    pub beside: RepoName,
    pub design: KeptDesign,
}

/// A checkout to run checks in could not be made or removed.
#[derive(Debug, thiserror::Error)]
pub enum CheckoutError {
    #[error("the repo has no commit {0}")]
    UnknownCommit(CommitId),
    #[error("the remote could not be reached: {0}")]
    RemoteUnreachable(String),
    /// Files the repo keeps with Git LFS are not all here, or git-lfs is not. Nobody gets to work
    /// with pointers in their place.
    #[error("large files are missing: {0}")]
    LargeFiles(String),
    #[error("another operation is still using the workspace or repo")]
    Busy,
    #[error("the checkout could not be made or removed")]
    Unavailable(#[source] Fault),
}

/// Gives plumes clean places to work and keeps what they leave behind. Implemented with git in
/// `client/adapters/git`.
///
/// Every call can be repeated, and finishes what an earlier call was stopped in the middle of.
///
/// A harness is started in a plume's folder before anyone knows which item it will get, and cannot
/// move afterwards. So everything a plume does in one repo happens in one folder: it has the same
/// path for every call, and is never replaced by another folder at that path, only its contents
/// are. That makes it safe to call [`prepare`](Self::prepare), [`resume`](Self::resume) and
/// [`open_review`](Self::open_review) while the session that is waiting for the answer runs in it.
/// A git command that is still running there is given a moment to finish. Stop any other session
/// first: what it writes during the call could be lost.
pub trait Workspaces: Send + Sync {
    /// The folder of the repo's mirror on this machine, which the workspaces of the repo fetch
    /// from.
    fn mirror_of(&self, repo: &RepoName) -> PathBuf;

    /// Makes the folder ready for a session to start in, and returns its path. Unless the plume
    /// still holds the item in it, what is there is saved, to be reported by the next
    /// [`prepare`](Self::prepare) or [`open_review`](Self::open_review), and the folder then holds
    /// the latest default branch. What a session writes before it is given an item is not kept.
    fn open(&self, opening: &Opening)
    -> impl Future<Output = Result<PathBuf, PrepareError>> + Send;

    /// Saves whatever the workspace holds, then makes it clean on a new branch for the item, with
    /// the work it needs merged in. Files the new branch ignores stay. A needed commit the repo
    /// does not have is [`PrepareError::UnknownCommit`]. To go back to an item and keep its changes, use
    /// [`resume`](Self::resume).
    fn prepare(
        &self,
        order: &WorkOrder,
    ) -> impl Future<Output = Result<Prepared, PrepareError>> + Send;

    /// Hands back the workspace as the item left it, half-finished merges included, after removing
    /// what would stop git from working. A review cannot be resumed.
    fn resume(
        &self,
        place: &Place,
        item: &ItemName,
    ) -> impl Future<Output = Result<Resumed, ResumeError>> + Send;

    /// Saves everything that exists only in the workspace and leaves the workspace as it is. Works
    /// without the remote, and while a session runs: it takes what is there at that moment.
    fn save(&self, place: &Place) -> impl Future<Output = Result<Saved, SaveError>> + Send;

    /// Captures the work in the workspace as a commit to submit and leaves the workspace as it is.
    /// Uncommitted files are committed under `subject` as submitted work and kept for the item's
    /// result rather than on a `plumage-saved` branch. Without a `subject` they are named instead,
    /// and nothing is captured. Works without the remote.
    fn save_submitted(
        &self,
        place: &Place,
        subject: Option<&Line>,
    ) -> impl Future<Output = Result<Submitted, SaveError>> + Send;

    /// Reads which files the plume's work changes, as [`save`](Self::save) would take it but
    /// without keeping anything, and which the default branch has changed since the work branched
    /// from it. A workspace that holds no item has no reach. The default branch is the one this
    /// machine last saw, unless `fresh` names the remote to ask first.
    fn reach(
        &self,
        place: &Place,
        fresh: Option<&RemoteAddress>,
    ) -> impl Future<Output = Result<Reach, ReachError>> + Send;

    /// What stands in the way of work in the repo, found out against the remote: whether it can be
    /// read and written, whether its large files can be fetched, and, when `near` is inside a
    /// checkout of the same remote, how far that checkout is ahead of the remote's default branch.
    /// Nothing is pushed. An empty list means nothing is missing.
    fn inspect(
        &self,
        repo: &RepoSource,
        near: Option<&Path>,
    ) -> impl Future<Output = Result<Vec<RepoProblem>, InspectError>> + Send;

    /// Puts the commits on the item's branch on the remote. Uncommitted changes are not included.
    fn publish(
        &self,
        plume: &PlumeName,
        repo: &RepoSource,
        item: &ItemName,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send;

    /// Whether the commit merges into the latest default branch, found out in this machine's own
    /// copy of the repo without touching any workspace. The commit must be in that copy, which
    /// [`publish`](Self::publish) makes sure of.
    fn mergeability(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Mergeability, MergeabilityError>> + Send;

    /// The files the commit changes against the latest default branch, and the repo's own rules
    /// at that commit, found out in this machine's own copy of the repo like
    /// [`mergeability`](Self::mergeability). A commit that is not in that copy yet is fetched
    /// first, as the one that the forge made when it brought a branch up to date.
    fn changes(
        &self,
        repo: &RepoSource,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Changes, MergeabilityError>> + Send;

    /// Whether `head` is `verified` with nothing added but the default branch merged in, once or
    /// several times, or the same work rebased onto the default branch with its own changes
    /// unchanged line for line, found out like [`mergeability`](Self::mergeability). A commit that is not in
    /// this machine's copy of the repo yet is fetched first.
    fn only_brings_in_default(
        &self,
        repo: &RepoSource,
        verified: &CommitId,
        head: &CommitId,
    ) -> impl Future<Output = Result<bool, MergeabilityError>> + Send;

    /// Puts exactly the commit that [`save`](Self::save) made of the item's work on the remote, as
    /// the item's branch, uncommitted files included. An earlier such commit of the same branch is
    /// replaced, anything else on the remote branch is [`PublishError::RemoteMoved`].
    fn publish_work(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        commit: &CommitId,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send;

    /// Puts a saved branch on the remote, so another machine can continue from it.
    fn publish_saved(
        &self,
        repo: &RepoSource,
        branch: &BranchName,
    ) -> impl Future<Output = Result<Published, PublishError>> + Send;

    /// Moves only the item's own commits, those after the fork point of `needed` and `tip`, onto
    /// the latest default branch, by rebasing them. Used when the default branch holds a squashed
    /// or rebased copy of the needed work, so that the item does not clash with the copy. A clash
    /// aborts the rebase and is [`ReplayError::Conflict`]. The new commit is on this machine only;
    /// the item's branch and the workspace are not changed.
    fn replay_onto_default(
        &self,
        order: &ReplayOrder,
    ) -> impl Future<Output = Result<Replayed, ReplayError>> + Send;

    /// Deletes the item's branch from the remote, if it is still at the commit that was merged.
    /// Saved branches stay. A branch that is already gone is fine.
    fn delete_branch(
        &self,
        repo: &RepoSource,
        item: &ItemName,
        merged: &CommitId,
    ) -> impl Future<Output = Result<(), DeleteBranchError>> + Send;

    /// Saves whatever the workspace holds, then replaces all of it, ignored files included, with a
    /// checkout of exactly this commit. Whatever comes next throws the checkout away.
    fn open_review(
        &self,
        order: &ReviewOrder,
    ) -> impl Future<Output = Result<Review, ReviewError>> + Send;

    /// Makes a folder that is apart from the plume's workspace hold exactly this commit, and
    /// returns its path, which is the same every time. Nothing in the workspace is read or
    /// changed, and no agent is ever told of this folder.
    fn open_checkout(
        &self,
        order: &CheckoutOrder,
    ) -> impl Future<Output = Result<PathBuf, CheckoutError>> + Send;

    /// Makes the same folder as [`open_checkout`](Self::open_checkout) hold the latest default
    /// branch, fresh, for a designer's agent to read. Nothing written there is kept: the next
    /// checkout or [`close_checkout`](Self::close_checkout) throws it away, commits included.
    /// When the remote cannot be reached it holds the last copy of the default branch, or is empty
    /// if there never was one, and says so in [`Reading::freshness`].
    fn open_reading(
        &self,
        order: &ReadingOrder,
    ) -> impl Future<Output = Result<Reading, CheckoutError>> + Send;

    /// Makes a folder beside the workspace of `beside` hold the latest default branch of another
    /// repo, fresh, for the agent to read, and returns its path, which is the same every time.
    /// Nothing written there is kept or submitted: the next call or
    /// [`close_reads`](Self::close_reads) throws it away, commits included. The workspace itself is
    /// not read or changed.
    fn open_read(
        &self,
        order: &ReadOrder,
    ) -> impl Future<Output = Result<PathBuf, CheckoutError>> + Send;

    /// Makes the same folder as [`open_read`](Self::open_read) for a designer's agent. When the
    /// remote cannot be reached it holds the last copy of the default branch, or is empty if
    /// there never was one, and says so in [`Reading::freshness`].
    fn open_reading_beside(
        &self,
        order: &ReadOrder,
    ) -> impl Future<Output = Result<Reading, CheckoutError>> + Send;

    /// Writes the page of a signed-off design, byte for byte, in a file beside the workspace of
    /// `beside`, and returns its path, which is the same for the same design. A design put there
    /// before is replaced. [`close_reads`](Self::close_reads) deletes it with the other folders.
    fn put_design(
        &self,
        order: &DesignOrder,
    ) -> impl Future<Output = Result<PathBuf, CheckoutError>> + Send;

    /// Makes the folder beside the workspace that holds what [`open_read`](Self::open_read),
    /// [`open_reading_beside`](Self::open_reading_beside) and [`put_design`](Self::put_design)
    /// put there, and returns its path, which is the same every time. A sandbox shows this folder
    /// and nothing else beside the workspace, so that what is put there later can be opened by a
    /// session that is already running.
    fn reads_folder(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<PathBuf, CheckoutError>> + Send;

    /// Deletes every folder [`open_read`](Self::open_read) made beside this workspace, with what
    /// was written there. It is fine if there are none.
    fn close_reads(&self, place: &Place) -> impl Future<Output = Result<(), CheckoutError>> + Send;

    /// Deletes the folder for checks, with whatever they built in it. It is fine if there is none.
    fn close_checkout(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<(), CheckoutError>> + Send;

    /// Saves whatever unfinished work the workspace holds, as [`prepare`](Self::prepare) does,
    /// and has it let go of its item, so that it can be deleted. If `holding` names the item in
    /// the workspace, its work is still unfinished and saved on a branch even if it was already
    /// submitted for checks; otherwise work that was already submitted is not saved as unfinished.
    /// Works without the remote. Returns everything an item left here, whether it was reported
    /// before or not, and the same again until [`discard`](Self::discard) is called. A review is
    /// not saved.
    fn pack_up(
        &self,
        place: &Place,
        holding: Option<&ItemName>,
    ) -> impl Future<Output = Result<Vec<Leftovers>, SaveError>> + Send;

    /// Removes what git ignores from the workspace, such as `target`, `build` and `node_modules`,
    /// and nothing else: tracked files, changes and new files stay. It is fine if there is no
    /// workspace. Nothing may be running in it.
    fn clear_build_output(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<(), CleanError>> + Send;

    /// While all workspaces together take more than `limit` bytes, removes what git ignores from
    /// the one that was used longest ago, leaving out those in `busy`. What was not removed may
    /// leave the total above `limit`.
    fn trim(
        &self,
        limit: u64,
        busy: &[Place],
    ) -> impl Future<Output = Result<Trimmed, CleanError>> + Send;

    /// What the disk the workspaces are on has room for now.
    fn disk_space(&self) -> impl Future<Output = Result<DiskSpace, CleanError>> + Send;

    /// The identity this machine's own git settings give, if they give one.
    fn machine_identity(&self) -> impl Future<Output = Option<GitIdentity>> + Send;

    /// Looks for the programs it runs itself, such as the ones that keep a person's logins, in this
    /// toolchain's folders before the roost's own `PATH`.
    fn use_toolchain(&self, toolchain: &Toolchain);

    /// Has everything the plume commits from now on carry this identity, in its workspaces.
    fn use_identity(&self, plume: &PlumeName, identity: &GitIdentity);

    /// Has every commit the plume makes from now on in its workspaces carry the harness, model and
    /// effort as git trailers.
    fn use_craft(&self, plume: &PlumeName, craft: &Craft);

    /// Deletes the plume's workspace, its folder for checks and the repos read beside it, and
    /// forgets what they held. What
    /// was moved out of the way for a person, and the saved branches, stay. It is fine if there is
    /// no workspace. Nothing may be running in it.
    fn discard(
        &self,
        place: &Place,
        unsaved: UnsavedWork,
    ) -> impl Future<Output = Result<(), DiscardError>> + Send;

    /// Deletes this machine's own copy of the repo, unless a workspace needs it or it holds saved
    /// work. It is fine if there is none.
    fn discard_copy(
        &self,
        repo: &RepoName,
    ) -> impl Future<Output = Result<SharedCopy, DiscardError>> + Send;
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

    #[test]
    fn an_address_names_its_host_and_its_path_there() {
        for (raw, expected) in [
            (
                "https://Git.Example.com/a/b/c.git",
                Some(("git.example.com", "a/b/c")),
            ),
            (
                "https://me:s3cret@example.com:8443/a/b/",
                Some(("example.com", "a/b")),
            ),
            ("git@example.com:a/b.git", Some(("example.com", "a/b"))),
            ("ssh://git@example.com:22/a/b", Some(("example.com", "a/b"))),
            ("/srv/git/repo.git", None),
            ("file:///srv/git/repo.git", None),
            ("fake", None),
            ("", None),
            ("https://example.com", None),
            ("https://example.com:port/a/b", None),
            ("https://example.com/a/../b", None),
            ("https://example.com/a//b", None),
        ] {
            let remote = RemoteAddress::new(raw);
            let found = remote.host_and_path();
            let found = found.as_ref().map(|(host, path)| (host.as_str(), *path));
            assert_eq!(found, expected, "{raw}");
        }
    }

    #[test]
    fn a_shown_address_hides_its_password_and_nothing_else() {
        let shown = |raw: &str| RemoteAddress::new(raw).shown();
        assert_eq!(
            shown("https://me:s3cret@example.com/a@b"),
            "https://me:***@example.com/a@b"
        );
        for kept in [
            "https://me@example.com/repo",
            "https://example.com/repo",
            "git@example.com:a/b.git",
            "/srv/git/repo.git",
            "ssh://git@example.com/a",
        ] {
            assert_eq!(shown(kept), kept);
        }
    }
}
