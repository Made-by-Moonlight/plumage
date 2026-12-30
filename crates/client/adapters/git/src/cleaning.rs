use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use plumage_client_app::{Place, Trimmed};

use crate::command::Call;
use crate::disk::{self, Lock};
use crate::snapshot::paths;
use crate::trouble::{Broken, Trouble, at};
use crate::{GitWorkspaces, RECORD, TREE};

const BLOCK: u64 = 512;
const SHARED: &str = ".git/lfs/objects";

struct Used {
    folder: PathBuf,
    size: u64,
    touched_at: SystemTime,
}

impl GitWorkspaces {
    pub(crate) async fn clear_build_output(&self, place: &Place) -> Result<(), Trouble> {
        if !self.has_folder(place)? {
            return Ok(());
        }
        let desk = self.desk(&place.plume, &place.repo).await?;
        self.remove_ignored(&desk.lock, &desk.tree).await?;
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
        all.sort_by_key(|used| used.touched_at);
        let mut cleared = 0;
        for used in all {
            if size <= limit {
                break;
            }
            if held.contains(&used.folder) {
                continue;
            }
            let Ok(lock) = Lock::take(&used.folder, "lock", Duration::ZERO).await else {
                continue;
            };
            let tree = used.folder.join(TREE);
            self.remove_ignored(&lock, &tree).await?;
            let after = size_of(&tree)?;
            size = size.saturating_sub(used.size).saturating_add(after);
            cleared += 1;
        }
        Ok(Trimmed { cleared, size })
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
            let folder = repo.path();
            let tree = folder.join(TREE);
            if !disk::is_folder(&tree)? {
                continue;
            }
            let record = folder.join(RECORD);
            let stamp = if disk::exists(&record)? {
                &record
            } else {
                &tree
            };
            let touched = at(stamp, std::fs::symlink_metadata(stamp))?;
            found.push(Used {
                size: size_of(&folder)?,
                touched_at: at(stamp, touched.modified())?,
                folder,
            });
        }
    }
    Ok(found)
}

fn size_of(path: &Path) -> Result<u64, Trouble> {
    let meta = at(path, std::fs::symlink_metadata(path))?;
    let mut size = meta.blocks().saturating_mul(BLOCK);
    if meta.is_dir() && !path.ends_with(SHARED) {
        for entry in disk::entries(path)? {
            size = size.saturating_add(size_of(&entry.path())?);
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
