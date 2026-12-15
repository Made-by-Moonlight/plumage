use std::future::Future;

use plumage_kernel::{Fault, ItemName, PlumeName, RepoName, UnixMillis};

use crate::{PlumeSetup, age_label};

/// What a plume is busy with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    /// Ending what an earlier session left running.
    ClearingUp,
    LookingForWork,
    /// Nothing on the board is for it now.
    Idle,
    Starting {
        item: ItemName,
    },
    Working {
        item: ItemName,
    },
    /// Its work is submitted and has to be checked.
    AwaitingCheck {
        item: ItemName,
    },
    /// Something outside the plume is in the way. It tries again by itself.
    Held {
        why: String,
        until: UnixMillis,
    },
    /// Nothing is started until a person steps in.
    Faulty {
        why: String,
    },
    Stopped,
}

impl Doing {
    /// For a person, in one line.
    pub fn words(&self, now: UnixMillis) -> String {
        match self {
            Self::ClearingUp => "ending its last session".to_owned(),
            Self::LookingForWork => "looking for work".to_owned(),
            Self::Idle => "idle, nothing on the board is for it".to_owned(),
            Self::Starting { item } => format!("starting on {item}"),
            Self::Working { item } => format!("working on {item}"),
            Self::AwaitingCheck { item } => format!("waiting for {item} to be checked"),
            Self::Held { why, until } => {
                format!("waiting, next try in {}: {why}", age_label(*until, now))
            }
            Self::Faulty { why } => format!("faulty, needs you: {why}"),
            Self::Stopped => "stopped".to_owned(),
        }
    }
}

/// One plume, for a person to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlumeStatus {
    pub plume: PlumeName,
    pub harness: String,
    pub repo: RepoName,
    pub doing: Doing,
    /// What a person should know, oldest first.
    pub notices: Vec<String>,
}

/// The roost did not do what a person asked.
#[derive(Debug, thiserror::Error)]
pub enum RoostControlError {
    #[error("no roost is running on this machine; start one with `plumage-roost`")]
    NotRunning,
    #[error("a plume with this name is already here")]
    AlreadyHere,
    #[error("there is no plume with this name here")]
    UnknownPlume,
    #[error("there is no such harness; choose one of {}", known.join(", "))]
    UnknownHarness { known: Vec<String> },
    /// Plumes on one repo share this machine's copy of it.
    #[error("another plume here reaches this repo at a different address")]
    OtherAddress,
    #[error("the roost could not write it down: {0}")]
    NotRecorded(String),
    /// The plume is stopped but still known, so that asking again can finish the job.
    #[error("the plume's session could not be ended: {0}; try again")]
    NotEnded(String),
    #[error("the roost is stopping")]
    Stopping,
    #[error("the roost could not be asked")]
    Unavailable(#[source] Fault),
}

/// What a person can ask of the roost on this machine. The roost does it, and
/// `client/adapters/control` passes it on from another program.
pub trait RoostControl: Send + Sync {
    /// Adds a plume, which starts looking for work straight away.
    fn spawn(
        &self,
        setup: &PlumeSetup,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    fn plumes(&self) -> impl Future<Output = Result<Vec<PlumeStatus>, RoostControlError>> + Send;

    /// Clears a plume's faults and notices, and has it try again now.
    fn retry(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Ends the plume's session and forgets the plume. Its workspace stays on the disk, and an
    /// item it holds goes back to the board when its claim lapses.
    fn remove(
        &self,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<(), RoostControlError>> + Send;
}
