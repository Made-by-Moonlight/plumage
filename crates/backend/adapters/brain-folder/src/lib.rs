use std::future::{Future, ready};
use std::io;
use std::path::{Path, PathBuf};

use plumage_backend_app::{
    Brain, BrainStore, BrainStoreError, Edit, Freshness, Kept, Overlap, Written,
};
use plumage_backend_domain::{Entry, PageError, parse_page, render_page, settle};
use plumage_kernel::{EntryName, Fault};
use tokio::sync::Mutex;

const EXTENSION: &str = "md";

#[derive(Debug, thiserror::Error)]
#[error("{action} {path}")]
struct Trouble {
    action: &'static str,
    path: PathBuf,
    #[source]
    source: io::Error,
}

fn unavailable(action: &'static str, path: &Path, source: io::Error) -> BrainStoreError {
    BrainStoreError::Unavailable(Fault::new(Trouble {
        action,
        path: path.to_owned(),
        source,
    }))
}

#[derive(Debug)]
pub struct FolderBrain {
    dir: PathBuf,
    writing: Mutex<()>,
}

impl FolderBrain {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            writing: Mutex::new(()),
        }
    }

    fn path_of(&self, name: &EntryName) -> PathBuf {
        self.dir.join(format!("{name}.{EXTENSION}"))
    }

    async fn page(
        &self,
        name: &EntryName,
    ) -> Result<Option<Result<Entry, PageError>>, BrainStoreError> {
        let path = self.path_of(name);
        match tokio::fs::read(&path).await {
            Ok(bytes) => Ok(Some(parse_page(&String::from_utf8_lossy(&bytes)))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(unavailable("read", &path, error)),
        }
    }

    async fn pages(&self) -> Result<Vec<Kept>, BrainStoreError> {
        let mut dir = match tokio::fs::read_dir(&self.dir).await {
            Ok(dir) => dir,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(unavailable("list", &self.dir, error)),
        };
        let mut found = Vec::new();
        while let Some(file) = dir
            .next_entry()
            .await
            .map_err(|error| unavailable("list", &self.dir, error))?
        {
            let path = file.path();
            let named = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(EntryName::from_file_stem);
            if let (Some(name), Some(EXTENSION)) = (
                named,
                path.extension().and_then(|extension| extension.to_str()),
            ) {
                found.push(name);
            }
        }
        found.sort();
        let mut kept = Vec::new();
        for name in found {
            if let Some(entry) = self.page(&name).await? {
                kept.push(Kept { name, entry });
            }
        }
        Ok(kept)
    }

    async fn store(&self, name: &EntryName, entry: &Entry) -> Result<(), BrainStoreError> {
        tokio::fs::create_dir_all(&self.dir)
            .await
            .map_err(|error| unavailable("create", &self.dir, error))?;
        let path = self.path_of(name);
        let beside = self.dir.join(format!(".{name}.{EXTENSION}.writing"));
        tokio::fs::write(&beside, render_page(entry))
            .await
            .map_err(|error| unavailable("write", &beside, error))?;
        tokio::fs::rename(&beside, &path)
            .await
            .map_err(|error| unavailable("replace", &path, error))
    }

    async fn keep_aside(&self, name: &EntryName) -> Result<(), BrainStoreError> {
        let path = self.path_of(name);
        let aside = self.dir.join(format!("{name}.{EXTENSION}.broken"));
        tokio::fs::rename(&path, &aside)
            .await
            .map_err(|error| unavailable("keep aside", &path, error))
    }

    async fn write_now(&self, edit: &Edit) -> Result<Written, BrainStoreError> {
        let _writing = self.writing.lock().await;
        let current = match self.page(&edit.name).await? {
            Some(Ok(entry)) => Some(entry),
            Some(Err(_)) => {
                self.keep_aside(&edit.name).await?;
                None
            }
            None => None,
        };
        let settled = settle(edit.base.as_ref(), &edit.entry, current.as_ref());
        self.store(&edit.name, &settled.entry).await?;
        let overlap = (!settled.overlaps.is_empty()).then(|| Overlap {
            name: edit.name.clone(),
            fields: settled.overlaps,
        });
        Ok(Written {
            entry: settled.entry,
            overlap,
        })
    }
}

impl BrainStore for FolderBrain {
    async fn brain(&self) -> Result<Brain, BrainStoreError> {
        Ok(Brain {
            entries: self.pages().await?,
            freshness: Freshness::Local,
        })
    }

    fn sync(&self) -> impl Future<Output = Result<Freshness, BrainStoreError>> + Send {
        ready(Ok(Freshness::Local))
    }

    async fn write(&self, edit: &Edit) -> Result<Written, BrainStoreError> {
        self.write_now(edit).await
    }
}
