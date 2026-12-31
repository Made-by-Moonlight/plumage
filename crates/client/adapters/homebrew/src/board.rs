use std::fs;
use std::future::{Future, ready};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use plumage_client_app::{Backup, BoardBackup, BoardBackupError};
use plumage_kernel::Fault;

use crate::Homebrew;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardFolder {
    folder: PathBuf,
}

#[derive(Debug, thiserror::Error)]
#[error("could not use {}", path.display())]
struct Unusable {
    path: PathBuf,
    #[source]
    source: io::Error,
}

fn unusable(path: &Path) -> impl Fn(io::Error) -> Fault + '_ {
    move |source| {
        Fault::new(Unusable {
            path: path.to_owned(),
            source,
        })
    }
}

fn copy_all(from: &Path, to: &Path) -> Result<(), Fault> {
    fs::create_dir(to).map_err(unusable(to))?;
    for entry in fs::read_dir(from).map_err(unusable(from))? {
        let entry = entry.map_err(unusable(from))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().map_err(unusable(&source))?;
        if kind.is_dir() {
            copy_all(&source, &target)?;
        } else if kind.is_file() {
            fs::copy(&source, &target).map_err(unusable(&source))?;
        }
    }
    let permissions = fs::metadata(from).map_err(unusable(from))?.permissions();
    fs::set_permissions(to, permissions).map_err(unusable(to))
}

fn remove(folder: &Path) -> Result<(), Fault> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(unusable(folder)(error)),
        Ok(()) | Err(_) => Ok(()),
    }
}

impl BoardFolder {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    pub fn of(homebrew: &Homebrew) -> Self {
        Self::new(homebrew.prefix.join("var/plumage-server"))
    }

    fn beside(&self, ending: &str) -> PathBuf {
        let mut name = self.folder.file_name().unwrap_or_default().to_owned();
        name.push(ending);
        self.folder.with_file_name(name)
    }

    fn copy(&self, version: &str) -> Result<Option<Backup>, Fault> {
        if !self.folder.is_dir() {
            return Ok(None);
        }
        let (new, place) = (self.beside(".backup-new"), self.beside(".backup"));
        remove(&new)?;
        copy_all(&self.folder, &new)?;
        fs::write(new.join("BACKED-UP-FROM"), format!("{version}\n")).map_err(unusable(&new))?;
        remove(&place)?;
        fs::rename(&new, &place).map_err(unusable(&place))?;
        Ok(Some(Backup { place }))
    }

    fn put_back(&self, backup: &Backup) -> Result<(), Fault> {
        let (aside, new) = (self.beside(".failed"), self.beside(".restoring"));
        remove(&new)?;
        copy_all(&backup.place, &new)?;
        fs::remove_file(new.join("BACKED-UP-FROM")).map_err(unusable(&new))?;
        remove(&aside)?;
        match fs::rename(&self.folder, &aside) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                return Err(unusable(&self.folder)(error));
            }
            Ok(()) | Err(_) => {}
        }
        fs::rename(&new, &self.folder).map_err(unusable(&self.folder))
    }
}

impl BoardBackup for BoardFolder {
    fn back_up(
        &self,
        version: &str,
    ) -> impl Future<Output = Result<Option<Backup>, BoardBackupError>> {
        ready(self.copy(version).map_err(BoardBackupError::NotCopied))
    }

    fn restore(&self, backup: &Backup) -> impl Future<Output = Result<(), BoardBackupError>> {
        ready(self.put_back(backup).map_err(BoardBackupError::NotRestored))
    }
}
