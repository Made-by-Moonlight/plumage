use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use plumage_client_app::{DiskSpace, Place, Stranger, Trimmed};

use crate::command::Call;
use crate::disk::{self, Lock};
use crate::snapshot::paths;
use crate::trouble::{Broken, Trouble, at};
use crate::{CHECKS, GitWorkspaces, KEPT, READS, RECORD, SCRATCH, TREE};

const LOCK_PATIENCE: Duration = Duration::from_secs(2);
const BLOCK: u64 = 512;
const SHARED: &str = ".git/lfs/objects";

struct Used {
    folder: PathBuf,
    size: u64,
    touched_at: SystemTime,
    strangers: Vec<Stranger>,
}

impl GitWorkspaces {
    pub(crate) async fn clear_build_output(&self, place: &Place) -> Result<(), Trouble> {
        if !self.has_folder(place)? {
            return Ok(());
        }
        let desk = self.desk(&place.plume, &place.repo).await?;
        self.remove_ignored(&desk.lock, &desk.tree).await?;
        let checks = desk.lock.folder().join(CHECKS);
        self.remove_ignored(&desk.lock, &checks).await?;
        self.tidy(&desk).await
    }

    pub(crate) async fn trim(&self, limit: u64, busy: &[Place]) -> Result<Trimmed, Trouble> {
        let held: Vec<PathBuf> = busy
            .iter()
            .map(|place| self.folder_of(&place.plume, &place.repo))
            .collect();
        let root = self.root.join("plumes");
        let mut all = tokio::task::spawn_blocking(move || used_in(&root))
            .await
            .map_err(|stopped| Trouble::Broken(Broken::Unexpected(stopped.to_string())))??;
        let mut size: u64 = all.iter().map(|used| used.size).sum();
        let strangers = all.iter().flat_map(|used| used.strangers.clone()).collect();
        all.sort_by_key(|used| used.touched_at);
        let in_progress = all
            .iter()
            .filter(|used| held.contains(&used.folder))
            .map(|used| used.size)
            .sum();
        all.retain(|used| !held.contains(&used.folder));
        let mut cleared = 0;
        let mut failed: Vec<PathBuf> = Vec::new();
        for name in [CHECKS, TREE] {
            for used in &all {
                if size <= limit {
                    break;
                }
                let Ok(lock) = Lock::take(&used.folder, "lock", LOCK_PATIENCE).await else {
                    continue;
                };
                let folder = used.folder.join(name);
                let before = size_of(&folder).unwrap_or(0);
                if self.remove_ignored(&lock, &folder).await.is_err() {
                    if !failed.contains(&used.folder) {
                        failed.push(used.folder.clone());
                    }
                    continue;
                }
                let after = size_of(&folder).unwrap_or(before);
                size = size.saturating_sub(before).saturating_add(after);
                if after < before {
                    cleared += 1;
                }
            }
        }
        Ok(Trimmed {
            cleared,
            size,
            in_progress,
            failed,
            strangers,
        })
    }

    pub(crate) fn disk_space(&self) -> Result<DiskSpace, Trouble> {
        let existing = self
            .root
            .ancestors()
            .find(|folder| folder.exists())
            .unwrap_or(&self.root);
        let found = at(
            existing,
            nix::sys::statvfs::statvfs(existing).map_err(std::io::Error::from),
        )?;
        let unit = u128::from(found.fragment_size());
        let bytes = |blocks: u128| u64::try_from(blocks.saturating_mul(unit)).unwrap_or(u64::MAX);
        Ok(DiskSpace {
            free: bytes(u128::from(found.blocks_available())),
            total: bytes(u128::from(found.blocks())),
        })
    }

    async fn remove_ignored(&self, lock: &Lock, tree: &Path) -> Result<(), Trouble> {
        let git_dir = tree.join(".git");
        if !disk::is_folder(tree)? || !disk::is_folder(&git_dir)? {
            return Ok(());
        }
        disk::wait_for_git_in(tree, self.git.limits.running_git).await?;
        let list = Call::new(
            lock,
            [
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
                "-z",
            ],
        )
        .in_repo(&git_dir)
        .on_files(tree);
        let found = self.git.run(list).await?;
        let doomed: Vec<PathBuf> = paths(&found.output)
            .into_iter()
            .filter(|path| {
                path.components()
                    .all(|part| matches!(part, Component::Normal(_)))
            })
            .map(|path| tree.join(path))
            .collect();
        disk::aside(lock, move || {
            for path in &doomed {
                disk::remove(path)?;
            }
            Ok(())
        })
        .await
    }
}

fn used_in(plumes: &Path) -> Result<Vec<Used>, Trouble> {
    let mut found = Vec::new();
    for plume in disk::entries(plumes)? {
        for repo in disk::entries(&plume.path())? {
            if let Ok(Some(used)) = used_by(&repo.path()) {
                found.push(used);
            }
        }
    }
    Ok(found)
}

fn used_by(folder: &Path) -> Result<Option<Used>, Trouble> {
    let tree = folder.join(TREE);
    if !disk::is_folder(&tree)? {
        return Ok(None);
    }
    let record = folder.join(RECORD);
    let stamp = if disk::exists(&record)? {
        &record
    } else {
        &tree
    };
    let touched = at(stamp, std::fs::symlink_metadata(stamp))?;
    let mut strangers = Vec::new();
    for entry in disk::entries(folder)? {
        if !is_ours(&entry.file_name().to_string_lossy()) {
            let path = entry.path();
            strangers.push(Stranger {
                size: size_of(&path)?,
                path,
            });
        }
    }
    Ok(Some(Used {
        size: size_of(folder)?,
        touched_at: at(stamp, touched.modified())?,
        folder: folder.to_owned(),
        strangers,
    }))
}

fn is_ours(name: &str) -> bool {
    const OWN: [&str; 9] = [
        TREE,
        CHECKS,
        RECORD,
        "record.new",
        "lock",
        KEPT,
        READS,
        "tree.index",
        "checks.index",
    ];
    OWN.contains(&name) || name.starts_with(SCRATCH)
}

fn size_of(path: &Path) -> Result<u64, Trouble> {
    let meta = match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(0),
        found => at(path, found)?,
    };
    let mut size = meta.blocks().saturating_mul(BLOCK);
    if meta.is_dir() && !path.ends_with(SHARED) {
        let listing = match std::fs::read_dir(path) {
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Ok(size);
            }
            found => at(path, found)?,
        };
        for entry in listing {
            match entry {
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                found => size = size.saturating_add(size_of(&at(path, found)?.path())?),
            }
        }
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::size_of;

    #[test]
    fn a_folder_counts_what_is_in_it() {
        let dir = tempfile::TempDir::new().unwrap();
        let empty = size_of(dir.path()).unwrap();
        std::fs::create_dir(dir.path().join("inner")).unwrap();
        std::fs::write(dir.path().join("inner/file"), vec![1_u8; 64 * 1024]).unwrap();
        assert!(size_of(dir.path()).unwrap() >= empty + 64 * 1024);
    }
}
