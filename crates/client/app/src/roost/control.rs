use std::future::Future;

use plumage_kernel::{CheckCommand, Fault, ItemName, PlumeName, RepoName, UnixMillis};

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
    /// Its work is submitted, and is made ready to be checked or reported on.
    AwaitingCheck {
        item: ItemName,
    },
    /// One of the item's checks is running.
    Checking {
        item: ItemName,
        check: CheckCommand,
        /// Counted from 1.
        number: usize,
        of: usize,
    },
    /// The whole roost is paused. Nothing of the plume runs.
    Paused {
        /// What it carries on with.
        item: Option<ItemName>,
        /// Why the server does not know about the pause yet.
        untold: Option<String>,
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
            Self::Checking {
                item,
                check,
                number,
                of,
            } => format!("checking {item}, {number} of {of}: {check}"),
            Self::Paused { item, untold } => {
                let keeping = item.as_ref().map(|item| format!(", keeping {item}"));
                let untold = untold
                    .as_ref()
                    .map(|why| format!("; its claim could not be looked after: {why}"));
                format!(
                    "paused{}{}",
                    keeping.unwrap_or_default(),
                    untold.unwrap_or_default()
                )
            }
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

/// This machine's roost, for a person to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoostStatus {
    /// Since when every plume here is paused, or `None` if they are not.
    pub paused: Option<UnixMillis>,
    pub plumes: Vec<PlumeStatus>,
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
    /// The roost is paused and starts nothing, but this is left over. It goes on trying to end it.
    #[error("the roost is paused, but some sessions could not be ended: {0}")]
    StillRunning(String),
    #[error("the roost was told to resume before everything had ended")]
    ResumedMeanwhile,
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

    fn status(&self) -> impl Future<Output = Result<RoostStatus, RoostControlError>> + Send;

    /// Ends every session on this machine at once, and starts none until [`resume`](Self::resume).
    /// Workspaces stay as they are, and so do claims, up to the server's limit. Returns once
    /// nothing is running. It is fine if the roost was paused already.
    fn pause(&self) -> impl Future<Output = Result<(), RoostControlError>> + Send;

    /// Has every plume carry on. It is fine if the roost was not paused.
    fn resume(&self) -> impl Future<Output = Result<(), RoostControlError>> + Send;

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
