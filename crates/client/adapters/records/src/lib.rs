mod folds;
mod stored;
mod updates;

use std::ffi::OsStr;
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::num::NonZeroU32;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use plumage_client_app::{
    GitIdentity, LoadRecordError, PlumeRecord, PlumeRecords, RepoSource, ResourceChoice,
    ResourceLimit, SaveRecordError, SettledPull, Toolchain,
};
use plumage_kernel::{Fault, PlumeName, UnixMillis};

use serde::Serialize;

use stored::{
    Loaded, Stored, StoredPause, StoredRepos, StoredResourceLimit, StoredRoostIdentity,
    StoredSettledPulls, StoredToolchain, StoredWorkLimit,
};

pub use folds::{FOLDS, FoldFile};
pub use updates::{UPDATES, UpdateFile};

pub const PAUSED: &str = "_paused.json";
pub const TOOLCHAIN: &str = "_toolchain.settings";
pub const IDENTITY: &str = "_identity.settings";
pub const REPOS: &str = "_repos.settings";
pub const WORK_LIMIT: &str = "_work_limit.settings";
pub const RESOURCE_LIMIT: &str = "_resource_limit.settings";
pub const SETTLED_PULLS: &str = "_settled_pulls.settings";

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

fn read(path: &Path) -> Result<Loaded, LoadRecordError> {
    let damaged = |why: String| LoadRecordError::Damaged {
        path: path.to_owned(),
        why,
    };
    let raw =
        fs::read(path).map_err(|error| LoadRecordError::Unavailable(unusable(path, error)))?;
    let stored: Stored =
        serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
    let loaded = stored.parse().map_err(|error| damaged(error.to_string()))?;
    let plume = &loaded.record.setup.plume;
    if path.file_stem() != Some(OsStr::new(plume.as_str())) {
        return Err(damaged(format!("it is about {plume}")));
    }
    Ok(loaded)
}

fn unsaved(error: SaveRecordError) -> LoadRecordError {
    match error {
        SaveRecordError::Unavailable(fault) => LoadRecordError::Unavailable(fault),
    }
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
        let loaded = paths
            .iter()
            .map(|path| read(path))
            .collect::<Result<Vec<_>, _>>()?;
        if loaded.iter().all(|one| one.legacy.is_none()) {
            return Ok(loaded.into_iter().map(|one| one.record).collect());
        }
        let mut repos = self.repos()?;
        let before = repos.len();
        for legacy in loaded.iter().filter_map(|one| one.legacy.as_ref()) {
            if repos.iter().all(|known| known.name != legacy.name) {
                repos.push(legacy.clone());
            }
        }
        if repos.len() != before {
            self.set_repos(&repos).map_err(unsaved)?;
        }
        for moved in loaded.iter().filter(|one| one.legacy.is_some()) {
            self.store(&moved.record).map_err(unsaved)?;
        }
        Ok(loaded.into_iter().map(|one| one.record).collect())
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

    fn work_limit(&self) -> Result<Option<NonZeroU32>, LoadRecordError> {
        let path = self.folder.join(WORK_LIMIT);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(LoadRecordError::Unavailable(unusable(&path, error))),
        };
        let damaged = |why: String| LoadRecordError::Damaged {
            path: path.clone(),
            why,
        };
        let stored: StoredWorkLimit =
            serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
        stored
            .parse()
            .map(Some)
            .map_err(|error| damaged(error.to_string()))
    }

    fn set_work_limit(&self, limit: Option<NonZeroU32>) -> Result<(), SaveRecordError> {
        let path = self.folder.join(WORK_LIMIT);
        match limit {
            Some(limit) => self.write(&path, &StoredWorkLimit::of(limit)),
            None => self.delete(&path),
        }
    }

    fn resource_limit(&self) -> Result<ResourceChoice, LoadRecordError> {
        let path = self.folder.join(RESOURCE_LIMIT);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(ResourceChoice::Unchosen);
            }
            Err(error) => return Err(LoadRecordError::Unavailable(unusable(&path, error))),
        };
        let damaged = |why: String| LoadRecordError::Damaged {
            path: path.clone(),
            why,
        };
        let stored: StoredResourceLimit =
            serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
        stored
            .parse()
            .map(ResourceChoice::from)
            .map_err(|error| damaged(error.to_string()))
    }

    fn set_resource_limit(&self, limit: Option<ResourceLimit>) -> Result<(), SaveRecordError> {
        let path = self.folder.join(RESOURCE_LIMIT);
        self.write(&path, &StoredResourceLimit::of(limit))
    }

    fn identity(&self) -> Result<Option<GitIdentity>, LoadRecordError> {
        let path = self.folder.join(IDENTITY);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(LoadRecordError::Unavailable(unusable(&path, error))),
        };
        let damaged = |why: String| LoadRecordError::Damaged {
            path: path.clone(),
            why,
        };
        let stored: StoredRoostIdentity =
            serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
        stored
            .parse()
            .map(Some)
            .map_err(|error| damaged(error.to_string()))
    }

    fn set_identity(&self, identity: Option<&GitIdentity>) -> Result<(), SaveRecordError> {
        let path = self.folder.join(IDENTITY);
        match identity {
            Some(identity) => self.write(&path, &StoredRoostIdentity::of(identity)),
            None => self.delete(&path),
        }
    }

    fn repos(&self) -> Result<Vec<RepoSource>, LoadRecordError> {
        let path = self.folder.join(REPOS);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(LoadRecordError::Unavailable(unusable(&path, error))),
        };
        let damaged = |why: String| LoadRecordError::Damaged {
            path: path.clone(),
            why,
        };
        let stored: StoredRepos =
            serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
        stored.parse().map_err(|error| damaged(error.to_string()))
    }

    fn set_repos(&self, repos: &[RepoSource]) -> Result<(), SaveRecordError> {
        let path = self.folder.join(REPOS);
        if repos.is_empty() {
            self.delete(&path)
        } else {
            self.write(&path, &StoredRepos::of(repos))
        }
    }

    fn settled_pulls(&self) -> Result<Vec<SettledPull>, LoadRecordError> {
        let path = self.folder.join(SETTLED_PULLS);
        let raw = match fs::read(&path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(LoadRecordError::Unavailable(unusable(&path, error))),
        };
        let damaged = |why: String| LoadRecordError::Damaged {
            path: path.clone(),
            why,
        };
        let stored: StoredSettledPulls =
            serde_json::from_slice(&raw).map_err(|error| damaged(error.to_string()))?;
        stored.parse().map_err(|error| damaged(error.to_string()))
    }

    fn set_settled_pulls(&self, settled: &[SettledPull]) -> Result<(), SaveRecordError> {
        let path = self.folder.join(SETTLED_PULLS);
        if settled.is_empty() {
            self.delete(&path)
        } else {
            self.write(&path, &StoredSettledPulls::of(settled))
        }
    }
}
