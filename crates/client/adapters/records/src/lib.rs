mod stored;

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use plumage_client_app::{LoadRecordError, PlumeRecord, PlumeRecords, SaveRecordError};
use plumage_kernel::{Fault, PlumeName};

use stored::Stored;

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
            .collect();
        paths.sort();
        paths.iter().map(|path| read(path)).collect()
    }

    fn store(&self, record: &PlumeRecord) -> Result<(), SaveRecordError> {
        let path = self.path(&record.setup.plume);
        let content = serde_json::to_vec_pretty(&Stored::of(record))
            .map_err(|error| SaveRecordError::Unavailable(Fault::new(error)))?;
        self.replace(&path, &content)
            .map_err(|error| SaveRecordError::Unavailable(unusable(&path, error)))?;
        self.sync_folder()
    }

    fn remove(&self, plume: &PlumeName) -> Result<(), SaveRecordError> {
        let path = self.path(plume);
        match fs::remove_file(&path) {
            Ok(()) => self.sync_folder(),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(SaveRecordError::Unavailable(unusable(&path, error))),
        }
    }
}
