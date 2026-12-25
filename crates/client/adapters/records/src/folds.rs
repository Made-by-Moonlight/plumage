use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, OpenOptions};
use std::future::{Future, ready};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use plumage_client_app::{ThreadFolds, ThreadFoldsError};
use plumage_kernel::Fault;
use serde::{Deserialize, Serialize};

use crate::unusable;

pub const FOLDS: &str = "folds.settings";

#[derive(Debug, Clone)]
pub struct FoldFile {
    path: PathBuf,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    #[serde(default)]
    folded: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, thiserror::Error)]
#[error("{} is damaged: {why}", path.display())]
struct Damaged {
    path: PathBuf,
    why: String,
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

impl FoldFile {
    pub fn in_home(home: &Path) -> Self {
        Self {
            path: home.join(FOLDS),
        }
    }

    fn read(&self) -> Result<Stored, ThreadFoldsError> {
        let raw = match fs::read(&self.path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Stored::default()),
            Err(error) => return Err(ThreadFoldsError::Unreadable(unusable(&self.path, error))),
        };
        serde_json::from_slice(&raw).map_err(|error| {
            ThreadFoldsError::Unreadable(Fault::new(Damaged {
                path: self.path.clone(),
                why: error.to_string(),
            }))
        })
    }

    fn change(&self, project: &str, work: &str, folded: bool) -> Result<(), ThreadFoldsError> {
        let mut stored = self.read().unwrap_or_default();
        let works = stored.folded.entry(project.to_owned()).or_default();
        works.retain(|kept| kept != work);
        if folded {
            works.push(work.to_owned());
        }
        if works.is_empty() {
            stored.folded.remove(project);
        }
        let content = serde_json::to_vec_pretty(&stored)
            .map_err(|error| ThreadFoldsError::NotWritten(Fault::new(error)))?;
        replace(&self.path, &content)
            .map_err(|error| ThreadFoldsError::NotWritten(unusable(&self.path, error)))
    }
}

impl ThreadFolds for FoldFile {
    fn folded(
        &self,
        project: &str,
    ) -> impl Future<Output = Result<Vec<String>, ThreadFoldsError>> + Send {
        ready(
            self.read()
                .map(|mut stored| stored.folded.remove(project).unwrap_or_default()),
        )
    }

    fn fold(
        &self,
        project: &str,
        work: &str,
        folded: bool,
    ) -> impl Future<Output = Result<(), ThreadFoldsError>> + Send {
        ready(self.change(project, work, folded))
    }
}
