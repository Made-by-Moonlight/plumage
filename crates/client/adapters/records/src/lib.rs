mod stored;

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use plumage_client_app::{LoadRecordError, PlumeRecord, PlumeRecords, SaveRecordError, Toolchain};
use plumage_kernel::{Fault, PlumeName, UnixMillis};

use serde::Serialize;

use stored::{Stored, StoredPause, StoredToolchain};

pub const PAUSED: &str = "_paused.json";
pub const TOOLCHAIN: &str = "_toolchain.settings";

#[derive(Debug, Clone)]
pub struct RecordFiles {
    folder: PathBuf,
}

#[derive(Debug, thiserror::Error)]
#[error("could not use {}", path.display())]
struct Unusable {
    path: PathBuf,
    #[source]
    source: io::Error,
}

fn unusable(path: &Path, source: io::Error) -> Fault {
    Fault::new(Unusable {
        path: path.to_owned(),
        source,
    })
}

impl RecordFiles {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    fn path(&self, plume: &PlumeName) -> PathBuf {
        self.folder.join(format!("{plume}.json"))
    }

    fn write(&self, path: &Path, content: &impl Serialize) -> Result<(), SaveRecordError> {
        let content = serde_json::to_vec_pretty(content)
            .map_err(|error| SaveRecordError::Unavailable(Fault::new(error)))?;
        self.replace(path, &content)
            .map_err(|error| SaveRecordError::Unavailable(unusable(path, error)))?;
        self.sync_folder()
    }

    fn delete(&self, path: &Path) -> Result<(), SaveRecordError> {
        match fs::remove_file(path) {
            Ok(()) => self.sync_folder(),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(SaveRecordError::Unavailable(unusable(path, error))),
        }
    }

    fn sync_folder(&self) -> Result<(), SaveRecordError> {
        File::open(&self.folder)
            .and_then(|folder| folder.sync_all())
            .map_err(|error| SaveRecordError::Unavailable(unusable(&self.folder, error)))
    }

    fn replace(&self, path: &Path, content: &[u8]) -> io::Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder)?;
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
}

fn read(path: &Path) -> Result<PlumeRecord, LoadRecordError> {
    let damaged = |why: String| LoadRecordError::Damaged {
        path: path.to_owned(),
        why,
    };
    let raw =
        fs::read(path).map_err(|error| LoadRecordError::Unavailable(unusable(path, error)))?;
    let stored: Stored =
        serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
    let record = stored.parse().map_err(|error| damaged(error.to_string()))?;
    if path.file_stem() != Some(OsStr::new(record.setup.plume.as_str())) {
        return Err(damaged(format!("it is about {}", record.setup.plume)));
    }
    Ok(record)
}

impl PlumeRecords for RecordFiles {
    fn load(&self) -> Result<Vec<PlumeRecord>, LoadRecordError> {
        let listed = match fs::read_dir(&self.folder) {
            Ok(entries) => entries.collect::<io::Result<Vec<_>>>(),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        };
        let mut paths: Vec<PathBuf> = listed
            .map_err(|error| LoadRecordError::Unavailable(unusable(&self.folder, error)))?
            .into_iter()
            .map(|entry| entry.path())
            .filter(|path| path.extension() == Some(OsStr::new("json")))
            .filter(|path| path.file_name() != Some(OsStr::new(PAUSED)))
            .collect();
        paths.sort();
        paths.iter().map(|path| read(path)).collect()
    }

    fn store(&self, record: &PlumeRecord) -> Result<(), SaveRecordError> {
        self.write(&self.path(&record.setup.plume), &Stored::of(record))
    }

    fn remove(&self, plume: &PlumeName) -> Result<(), SaveRecordError> {
        self.delete(&self.path(plume))
    }

    fn paused_since(&self) -> Result<Option<UnixMillis>, LoadRecordError> {
        let path = self.folder.join(PAUSED);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(LoadRecordError::Unavailable(unusable(&path, error))),
        };
        let damaged = |why: String| LoadRecordError::Damaged {
            path: path.clone(),
            why,
        };
        let stored: StoredPause =
            serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
        let since = stored.parse().map_err(|error| damaged(error.to_string()))?;
        Ok(Some(since))
    }

    fn set_paused(&self, since: Option<UnixMillis>) -> Result<(), SaveRecordError> {
        let path = self.folder.join(PAUSED);
        match since {
            Some(since) => self.write(&path, &StoredPause::of(since)),
            None => self.delete(&path),
        }
    }

    fn toolchain(&self) -> Result<Toolchain, LoadRecordError> {
        let path = self.folder.join(TOOLCHAIN);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Toolchain::default()),
            Err(error) => return Err(LoadRecordError::Unavailable(unusable(&path, error))),
        };
        let damaged = |why: String| LoadRecordError::Damaged {
            path: path.clone(),
            why,
        };
        let stored: StoredToolchain =
            serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
        stored.parse().map_err(|error| damaged(error.to_string()))
    }

    fn set_toolchain(&self, toolchain: &Toolchain) -> Result<(), SaveRecordError> {
        let path = self.folder.join(TOOLCHAIN);
        if toolchain.is_empty() {
            self.delete(&path)
        } else {
            self.write(&path, &StoredToolchain::of(toolchain))
        }
    }
}
