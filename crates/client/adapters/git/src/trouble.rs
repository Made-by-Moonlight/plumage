use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use plumage_client_app::{
    CheckoutError, CleanError, DeleteBranchError, DiscardError, InspectError, MergeabilityError,
    PrepareError, PublishError, ReachError, ReplayError, ResumeError, ReviewError, SaveError,
};
use plumage_kernel::{BranchName, CommitId, Fault, ItemName};

#[derive(Debug, thiserror::Error)]
pub enum Broken {
    #[error("could not use {}", path.display())]
    Disk {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("could not run git {command}")]
    Launch {
        command: String,
        #[source]
        source: io::Error,
    },
    #[error("git {command} did not finish within {limit:?}")]
    TimedOut { command: String, limit: Duration },
    #[error("git {command} failed: {reason}")]
    Git { command: String, reason: String },
    #[error("git {command} answered {answer:?}")]
    Answer { command: String, answer: String },
    #[error("the record {} cannot be read", path.display())]
    Record {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("the list of running processes could not be read")]
    Processes,
    #[error("{0}")]
    LargeFiles(String),
    #[error("{0}")]
    Unexpected(String),
}

#[derive(Debug)]
pub enum Trouble {
    Busy,
    InUse(Vec<u32>),
    Damaged(String),
    Remote(String),
    LargeFiles(String),
    Refused(String),
    RemoteMoved(Option<CommitId>),
    NoDefaultBranch,
    UnknownCommit(CommitId),
    UnknownBranch(BranchName),
    NotHeld(Option<ItemName>),
    NotSaved(Box<Trouble>),
    NotPackedUp,
    Unrelated(CommitId, CommitId),
    Conflicted(Vec<PathBuf>),
    Broken(Broken),
}

pub fn at<T>(path: &Path, result: io::Result<T>) -> Result<T, Trouble> {
    result.map_err(|source| {
        Trouble::Broken(Broken::Disk {
            path: path.to_owned(),
            source,
        })
    })
}

fn fault(broken: Broken) -> Fault {
    Fault::new(broken)
}

fn no_large_files(reason: String) -> Fault {
    fault(Broken::LargeFiles(reason))
}

fn unexpected(trouble: &Trouble) -> Fault {
    Fault::new(Broken::Unexpected(format!("{trouble:?}")))
}

pub fn saving(trouble: Trouble) -> SaveError {
    match trouble {
        Trouble::LargeFiles(reason) => SaveError::Unavailable(no_large_files(reason)),
        Trouble::Busy => SaveError::Busy,
        Trouble::InUse(pids) => SaveError::InUse(pids),
        Trouble::Damaged(what) => SaveError::Damaged(what),
        Trouble::NotSaved(why) => saving(*why),
        Trouble::Broken(broken) => SaveError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::Remote(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownCommit(_)
        | Trouble::UnknownBranch(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => SaveError::Unavailable(unexpected(&other)),
    }
}

pub fn preparing(trouble: Trouble) -> PrepareError {
    match trouble {
        Trouble::LargeFiles(reason) => PrepareError::LargeFiles(reason),
        Trouble::Busy => PrepareError::Busy,
        Trouble::Remote(reason) => PrepareError::RemoteUnreachable(reason),
        Trouble::NoDefaultBranch => PrepareError::NoDefaultBranch,
        Trouble::UnknownCommit(commit) => PrepareError::UnknownCommit(commit),
        Trouble::UnknownBranch(branch) => PrepareError::UnknownBranch(branch),
        Trouble::Broken(broken) => PrepareError::Unavailable(fault(broken)),
        blocked @ (Trouble::InUse(_) | Trouble::Damaged(_)) => {
            PrepareError::NotSaved(saving(blocked))
        }
        Trouble::NotSaved(why) => PrepareError::NotSaved(saving(*why)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => PrepareError::Unavailable(unexpected(&other)),
    }
}

pub fn resuming(trouble: Trouble) -> ResumeError {
    match trouble {
        Trouble::LargeFiles(reason) => ResumeError::Unavailable(no_large_files(reason)),
        Trouble::Busy => ResumeError::Busy,
        Trouble::InUse(pids) => ResumeError::InUse(pids),
        Trouble::Damaged(what) => ResumeError::Damaged(what),
        Trouble::NotHeld(holds) => ResumeError::NotHeld { holds },
        Trouble::Broken(broken) => ResumeError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::Remote(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownCommit(_)
        | Trouble::UnknownBranch(_)
        | Trouble::NotPackedUp
        | Trouble::NotSaved(_)) => ResumeError::Unavailable(unexpected(&other)),
    }
}

pub fn publishing(trouble: Trouble) -> PublishError {
    match trouble {
        Trouble::Busy => PublishError::Busy,
        Trouble::Damaged(what) => PublishError::Damaged(what),
        Trouble::NotHeld(holds) => PublishError::NotHeld { holds },
        Trouble::UnknownBranch(branch) => PublishError::UnknownBranch(branch),
        Trouble::RemoteMoved(_) => PublishError::RemoteMoved,
        Trouble::Refused(reason) => PublishError::Refused(reason),
        Trouble::Remote(reason) | Trouble::LargeFiles(reason) => {
            PublishError::RemoteUnreachable(reason)
        }
        Trouble::Broken(broken) => PublishError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::InUse(_)
        | Trouble::NotSaved(_)
        | Trouble::NotPackedUp
        | Trouble::NoDefaultBranch
        | Trouble::UnknownCommit(_)) => PublishError::Unavailable(unexpected(&other)),
    }
}

pub fn deleting(trouble: Trouble) -> DeleteBranchError {
    match trouble {
        Trouble::LargeFiles(reason) => DeleteBranchError::Unavailable(no_large_files(reason)),
        Trouble::Busy => DeleteBranchError::Busy,
        Trouble::RemoteMoved(Some(now_at)) => DeleteBranchError::RemoteMoved { now_at },
        Trouble::Refused(reason) => DeleteBranchError::Refused(reason),
        Trouble::Remote(reason) => DeleteBranchError::RemoteUnreachable(reason),
        Trouble::Broken(broken) => DeleteBranchError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::RemoteMoved(None)
        | Trouble::InUse(_)
        | Trouble::Damaged(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownCommit(_)
        | Trouble::UnknownBranch(_)
        | Trouble::NotSaved(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => DeleteBranchError::Unavailable(unexpected(&other)),
    }
}

pub fn reviewing(trouble: Trouble) -> ReviewError {
    match trouble {
        Trouble::LargeFiles(reason) => ReviewError::LargeFiles(reason),
        Trouble::Busy => ReviewError::Busy,
        Trouble::UnknownCommit(commit) => ReviewError::UnknownCommit(commit),
        Trouble::Remote(reason) => ReviewError::RemoteUnreachable(reason),
        Trouble::Broken(broken) => ReviewError::Unavailable(fault(broken)),
        blocked @ (Trouble::InUse(_) | Trouble::Damaged(_)) => {
            ReviewError::NotSaved(saving(blocked))
        }
        Trouble::NotSaved(why) => ReviewError::NotSaved(saving(*why)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownBranch(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => ReviewError::Unavailable(unexpected(&other)),
    }
}

pub fn reaching(trouble: Trouble) -> ReachError {
    match trouble {
        Trouble::LargeFiles(reason) => ReachError::Unavailable(no_large_files(reason)),
        Trouble::Busy => ReachError::Busy,
        Trouble::Damaged(what) => ReachError::Damaged(what),
        Trouble::Remote(reason) => ReachError::RemoteUnreachable(reason),
        Trouble::NotSaved(why) => reaching(*why),
        Trouble::Broken(broken) => ReachError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::InUse(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownCommit(_)
        | Trouble::UnknownBranch(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => ReachError::Unavailable(unexpected(&other)),
    }
}

pub fn checking_out(trouble: Trouble) -> CheckoutError {
    match trouble {
        Trouble::LargeFiles(reason) => CheckoutError::LargeFiles(reason),
        Trouble::Busy => CheckoutError::Busy,
        Trouble::UnknownCommit(commit) => CheckoutError::UnknownCommit(commit),
        Trouble::Remote(reason) => CheckoutError::RemoteUnreachable(reason),
        Trouble::Broken(broken) => CheckoutError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::InUse(_)
        | Trouble::Damaged(_)
        | Trouble::NotSaved(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownBranch(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => CheckoutError::Unavailable(unexpected(&other)),
    }
}

pub fn merging(trouble: Trouble) -> MergeabilityError {
    match trouble {
        Trouble::LargeFiles(reason) => MergeabilityError::Unavailable(no_large_files(reason)),
        Trouble::Busy => MergeabilityError::Busy,
        Trouble::UnknownCommit(commit) => MergeabilityError::UnknownCommit(commit),
        Trouble::Remote(reason) => MergeabilityError::RemoteUnreachable(reason),
        Trouble::Broken(broken) => MergeabilityError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::InUse(_)
        | Trouble::Damaged(_)
        | Trouble::NotSaved(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownBranch(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => MergeabilityError::Unavailable(unexpected(&other)),
    }
}

pub fn discarding(trouble: Trouble) -> DiscardError {
    match trouble {
        Trouble::LargeFiles(reason) => DiscardError::Unavailable(no_large_files(reason)),
        Trouble::Busy => DiscardError::Busy,
        Trouble::InUse(pids) => DiscardError::InUse(pids),
        Trouble::Damaged(what) => DiscardError::Damaged(what),
        Trouble::NotPackedUp => DiscardError::NotPackedUp,
        Trouble::Broken(broken) => DiscardError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::Remote(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownCommit(_)
        | Trouble::UnknownBranch(_)
        | Trouble::NotSaved(_)
        | Trouble::NotHeld(_)) => DiscardError::Unavailable(unexpected(&other)),
    }
}

pub fn cleaning(trouble: Trouble) -> CleanError {
    match trouble {
        Trouble::LargeFiles(reason) => CleanError::Unavailable(no_large_files(reason)),
        Trouble::Busy => CleanError::Busy,
        Trouble::InUse(pids) => CleanError::InUse(pids),
        Trouble::Broken(broken) => CleanError::Unavailable(fault(broken)),
        other @ (Trouble::Unrelated(..)
        | Trouble::Conflicted(_)
        | Trouble::Damaged(_)
        | Trouble::Remote(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownCommit(_)
        | Trouble::UnknownBranch(_)
        | Trouble::NotSaved(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => CleanError::Unavailable(unexpected(&other)),
    }
}

pub fn replaying(trouble: Trouble) -> ReplayError {
    match trouble {
        Trouble::LargeFiles(reason) => ReplayError::Unavailable(no_large_files(reason)),
        Trouble::Busy => ReplayError::Busy,
        Trouble::UnknownCommit(commit) => ReplayError::UnknownCommit(commit),
        Trouble::Unrelated(needed, tip) => ReplayError::Unrelated { needed, tip },
        Trouble::Conflicted(files) => ReplayError::Conflict(files),
        Trouble::Remote(reason) => ReplayError::RemoteUnreachable(reason),
        Trouble::NoDefaultBranch => ReplayError::NoDefaultBranch,
        Trouble::Broken(broken) => ReplayError::Unavailable(fault(broken)),
        other @ (Trouble::InUse(_)
        | Trouble::Damaged(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::UnknownBranch(_)
        | Trouble::NotSaved(_)
        | Trouble::NotPackedUp
        | Trouble::NotHeld(_)) => ReplayError::Unavailable(unexpected(&other)),
    }
}

pub fn inspecting(trouble: Trouble) -> InspectError {
    match trouble {
        Trouble::Busy => InspectError::Busy,
        Trouble::Broken(broken) => InspectError::Unavailable(fault(broken)),
        other @ (Trouble::InUse(_)
        | Trouble::Damaged(_)
        | Trouble::Remote(_)
        | Trouble::LargeFiles(_)
        | Trouble::Refused(_)
        | Trouble::RemoteMoved(_)
        | Trouble::NoDefaultBranch
        | Trouble::UnknownCommit(_)
        | Trouble::UnknownBranch(_)
        | Trouble::NotHeld(_)
        | Trouble::NotSaved(_)
        | Trouble::NotPackedUp
        | Trouble::Unrelated(..)
        | Trouble::Conflicted(_)) => InspectError::Unavailable(unexpected(&other)),
    }
}
