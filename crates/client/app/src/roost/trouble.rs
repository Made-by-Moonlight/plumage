use std::{error::Error, time::Duration};

use crate::{
    AdmitError, CheckoutError, OpenSessionError, PrepareError, RunCheckError, SaveError,
    SaveRecordError, StartSessionError, StopSessionError, full_reason,
};

/// Something in the way that is not the item's fault. Only damage needs a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Server(String),
    Remote(String),
    /// The forge's allowance of requests is used up for now. Nothing is wrong with the login or
    /// the remote.
    Allowance(String),
    Workspace(String),
    Damaged(String),
    Harness(String),
    /// The harness's usage limit. Nothing is wrong with the plume or its work.
    UsageLimit(String),
    /// Nothing is known about the work itself.
    Checks(String),
    Processes(String),
    Record(String),
    /// Its files cannot be deleted before they are.
    Unsaved(String),
    Deleting(String),
}

impl From<StartSessionError> for Trouble {
    fn from(error: StartSessionError) -> Self {
        match error {
            StartSessionError::NotRecorded(error) => error.into(),
            error @ (StartSessionError::BadWorkspace(_)
            | StartSessionError::CannotLaunch { .. }
            | StartSessionError::Exited { .. }
            | StartSessionError::TimedOut
            | StartSessionError::LimitNotApplied(_)
            | StartSessionError::Missing(_)
            | StartSessionError::LoginRequired(_)
            | StartSessionError::CannotResume
            | StartSessionError::ModelRefused { .. }
            | StartSessionError::ModeRefused { .. }
            | StartSessionError::Refused(_)
            | StartSessionError::Misbehaved(_)) => Self::harness(&error),
        }
    }
}

impl Trouble {
    pub fn server(error: &dyn Error) -> Self {
        Self::Server(full_reason(error))
    }

    pub fn harness(error: &dyn Error) -> Self {
        Self::Harness(full_reason(error))
    }

    /// How long a usage limit says it lasts, from words like `Resets in 2h30m16s`.
    pub fn resets_in(&self) -> Option<Duration> {
        let Self::UsageLimit(said) = self else {
            return None;
        };
        let lowered = said.to_lowercase();
        let (_, after) = lowered.split_once("resets in ")?;
        let span = after.split_whitespace().next()?;
        let mut total = 0u64;
        let mut digits = String::new();
        for letter in span.trim_end_matches(['.', ',']).chars() {
            if letter.is_ascii_digit() {
                digits.push(letter);
                continue;
            }
            let Ok(count) = digits.parse::<u64>() else {
                return None;
            };
            digits.clear();
            total += count
                * match letter {
                    'd' => 86_400,
                    'h' => 3_600,
                    'm' => 60,
                    's' => 1,
                    _ => return None,
                };
        }
        if !digits.is_empty() || total == 0 {
            return None;
        }
        Some(Duration::from_secs(total))
    }

    /// For a person, in one line.
    pub fn words(&self) -> String {
        let (what, why) = match self {
            Self::Server(why) => ("the Plumage server cannot be used", why),
            Self::Remote(why) => (
                "the git remote cannot be reached or refuses the login, and nothing is lost",
                why,
            ),
            Self::Allowance(why) => (
                "Plumage waits for the forge, whose hourly allowance of requests is used up for \
                 now; nothing is wrong with the login or the remote, and nothing is lost",
                why,
            ),
            Self::Workspace(why) => ("its workspace is not ready", why),
            Self::Damaged(why) => ("its workspace is damaged", why),
            Self::Harness(why) => ("its harness did not work", why),
            Self::UsageLimit(why) => (
                "its harness has reached its usage limit and is tried again after the reset; \
                 `plumage retry` tries at once",
                why,
            ),
            Self::Checks(why) => ("its work could not be checked, and nothing is lost", why),
            Self::Processes(why) => ("its last session could not be ended", why),
            Self::Unsaved(why) => ("its work could not be saved, so nothing is deleted", why),
            Self::Deleting(why) => ("its files could not be deleted", why),
            Self::Record(why) => ("the roost cannot write down what it does", why),
        };
        let why: Vec<&str> = why.split_whitespace().collect();
        format!("{what}: {}", why.join(" "))
    }
}

impl From<SaveRecordError> for Trouble {
    fn from(error: SaveRecordError) -> Self {
        Self::Record(full_reason(&error))
    }
}

impl From<StopSessionError> for Trouble {
    fn from(error: StopSessionError) -> Self {
        Self::Processes(full_reason(&error))
    }
}

impl From<AdmitError> for Trouble {
    fn from(error: AdmitError) -> Self {
        Self::Harness(full_reason(&error))
    }
}

impl From<CheckoutError> for Trouble {
    fn from(error: CheckoutError) -> Self {
        match error {
            CheckoutError::RemoteUnreachable(why) => Self::Remote(why),
            error @ (CheckoutError::UnknownCommit(_)
            | CheckoutError::LargeFiles(_)
            | CheckoutError::Busy
            | CheckoutError::Unavailable(_)) => Self::Checks(full_reason(&error)),
        }
    }
}

impl From<RunCheckError> for Trouble {
    fn from(error: RunCheckError) -> Self {
        match error {
            RunCheckError::NotRecorded(error) => error.into(),
            RunCheckError::NotEnded(error) => error.into(),
            error @ (RunCheckError::BadFolder(_)
            | RunCheckError::NoSpace { .. }
            | RunCheckError::LimitNotApplied(_)
            | RunCheckError::CannotLaunch(_)) => Self::Checks(full_reason(&error)),
        }
    }
}

impl From<OpenSessionError> for Trouble {
    fn from(error: OpenSessionError) -> Self {
        match error {
            OpenSessionError::Board(error) => Self::server(&error),
            OpenSessionError::Workspace(PrepareError::RemoteUnreachable(why)) => Self::Remote(why),
            OpenSessionError::Workspace(PrepareError::NotSaved(SaveError::Damaged(what))) => {
                Self::Damaged(what)
            }
            OpenSessionError::Workspace(
                error @ (PrepareError::NotSaved(_)
                | PrepareError::LargeFiles(_)
                | PrepareError::NoDefaultBranch
                | PrepareError::UnknownCommit(_)
                | PrepareError::UnknownBranch(_)
                | PrepareError::Busy
                | PrepareError::Unavailable(_)),
            ) => Self::Workspace(full_reason(&error)),
        }
    }
}
