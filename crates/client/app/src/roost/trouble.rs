use std::error::Error;

use crate::{
    AdmitError, OpenSessionError, PrepareError, SaveError, SaveRecordError, StopSessionError,
    full_reason,
};

/// Something in the way that is not the item's fault. Only damage needs a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    Server(String),
    Remote(String),
    Workspace(String),
    Damaged(String),
    Harness(String),
    Processes(String),
    Record(String),
}

impl Trouble {
    pub fn server(error: &dyn Error) -> Self {
        Self::Server(full_reason(error))
    }

    pub fn harness(error: &dyn Error) -> Self {
        Self::Harness(full_reason(error))
    }

    /// For a person, in one line.
    pub fn words(&self) -> String {
        let (what, why) = match self {
            Self::Server(why) => ("the Plumage server cannot be used", why),
            Self::Remote(why) => (
                "the git remote cannot be reached or refuses the login, and nothing is lost",
                why,
            ),
            Self::Workspace(why) => ("its workspace is not ready", why),
            Self::Damaged(why) => ("its workspace is damaged", why),
            Self::Harness(why) => ("its harness did not work", why),
            Self::Processes(why) => ("its last session could not be ended", why),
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
                | PrepareError::NoDefaultBranch
                | PrepareError::UnknownCommit(_)
                | PrepareError::UnknownBranch(_)
                | PrepareError::Busy
                | PrepareError::Unavailable(_)),
            ) => Self::Workspace(full_reason(&error)),
        }
    }
}
