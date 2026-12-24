use std::fs::{self, DirBuilder, OpenOptions};
use std::future::{Future, ready};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use plumage_client_app::{UpdateNotes, UpdateNotesError, UpdateOutcome};
use plumage_kernel::{Fault, UnixMillis};
use serde::{Deserialize, Serialize};

use crate::unusable;

pub const UPDATES: &str = "updates.settings";

#[derive(Debug, Clone)]
pub struct UpdateFile {
    path: PathBuf,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default = "on")]
    on: bool,
    #[serde(default)]
    last: Option<StoredOutcome>,
}

fn on() -> bool {
    true
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum StoredOutcome {
    Installed {
        version: String,
        at: i64,
    },
    RolledBack {
        version: String,
        kept: String,
        why: String,
        at: i64,
    },
}

#[derive(Debug, thiserror::Error)]
#[error("{} is damaged: {why}", path.display())]
struct Damaged {
    path: PathBuf,
    why: String,
}

impl StoredOutcome {
    fn of(outcome: &UpdateOutcome) -> Self {
        match outcome {
            UpdateOutcome::Installed { version, at } => Self::Installed {
                version: version.clone(),
                at: at.get(),
            },
            UpdateOutcome::RolledBack {
                version,
                kept,
                why,
                at,
            } => Self::RolledBack {
                version: version.clone(),
                kept: kept.clone(),
                why: why.clone(),
                at: at.get(),
            },
        }
    }

    fn outcome(self) -> UpdateOutcome {
        match self {
            Self::Installed { version, at } => UpdateOutcome::Installed {
                version,
                at: UnixMillis::new(at),
            },
            Self::RolledBack {
                version,
                kept,
                why,
                at,
            } => UpdateOutcome::RolledBack {
                version,
                kept,
                why,
                at: UnixMillis::new(at),
            },
        }
    }
}

fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)?;
    }
    let draft = path.with_extension("draft");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&draft)?;
    file.write_all(content)?;
    file.sync_all()?;
    fs::rename(&draft, path)
}

impl UpdateFile {
    pub fn in_home(home: &Path) -> Self {
        Self {
            path: home.join(UPDATES),
        }
    }

    fn read(&self) -> Result<Stored, UpdateNotesError> {
        let raw = match fs::read(&self.path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Stored::default_on()),
            Err(error) => return Err(UpdateNotesError::Unreadable(unusable(&self.path, error))),
        };
        serde_json::from_slice(&raw).map_err(|error| {
            UpdateNotesError::Unreadable(Fault::new(Damaged {
                path: self.path.clone(),
                why: error.to_string(),
            }))
        })
    }

    fn change(&self, change: impl FnOnce(&mut Stored)) -> Result<(), UpdateNotesError> {
        let mut stored = self
            .read()
            .unwrap_or_else(|_unreadable| Stored::default_on());
        change(&mut stored);
        let content = serde_json::to_vec_pretty(&stored)
            .map_err(|error| UpdateNotesError::NotWritten(Fault::new(error)))?;
        replace(&self.path, &content)
            .map_err(|error| UpdateNotesError::NotWritten(unusable(&self.path, error)))
    }
}

impl Stored {
    fn default_on() -> Self {
        Self {
            on: true,
            last: None,
        }
    }
}

impl UpdateNotes for UpdateFile {
    fn is_on(&self) -> impl Future<Output = Result<bool, UpdateNotesError>> {
        ready(self.read().map(|stored| stored.on))
    }

    fn turn(&self, on: bool) -> impl Future<Output = Result<(), UpdateNotesError>> {
        ready(self.change(|stored| stored.on = on))
    }

    fn last(&self) -> impl Future<Output = Result<Option<UpdateOutcome>, UpdateNotesError>> {
        ready(
            self.read()
                .map(|stored| stored.last.map(StoredOutcome::outcome)),
        )
    }

    fn write(&self, outcome: &UpdateOutcome) -> impl Future<Output = Result<(), UpdateNotesError>> {
        ready(self.change(|stored| stored.last = Some(StoredOutcome::of(outcome))))
    }
}
