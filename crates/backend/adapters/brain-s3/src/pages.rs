use std::io;
use std::path::{Path, PathBuf};

use plumage_backend_app::Kept;
use plumage_backend_domain::{Entry, PageError, parse_page};
use plumage_kernel::EntryName;

use crate::trouble::Trouble;

const EXTENSION: &str = "md";

pub fn path_of(dir: &Path, name: &EntryName) -> PathBuf {
    dir.join(format!("{name}.{EXTENSION}"))
}

pub async fn page(
    dir: &Path,
    name: &EntryName,
) -> Result<Option<Result<Entry, PageError>>, Trouble> {
    let path = path_of(dir, name);
    match tokio::fs::read(&path).await {
        Ok(bytes) => Ok(Some(parse_page(&String::from_utf8_lossy(&bytes)))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Trouble::io("read", &path, error)),
    }
}

pub async fn pages(dir: &Path) -> Result<Vec<Kept>, Trouble> {
    let mut files = match tokio::fs::read_dir(dir).await {
        Ok(files) => files,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(Trouble::io("list", dir, error)),
    };
    let mut found = Vec::new();
    while let Some(file) = files
        .next_entry()
        .await
        .map_err(|error| Trouble::io("list", dir, error))?
    {
        let path = file.path();
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(EntryName::from_file_stem);
        if let (Some(name), Some(EXTENSION)) = (
            stem,
            path.extension().and_then(|extension| extension.to_str()),
        ) {
            found.push(name);
        }
    }
    found.sort();
    let mut kept = Vec::new();
    for name in found {
        if let Some(entry) = page(dir, &name).await? {
            kept.push(Kept { name, entry });
        }
    }
    Ok(kept)
}
