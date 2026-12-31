use std::ffi::OsStr;
use std::fs::{self, DirEntry, File, OpenOptions, Permissions, TryLockError};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use plumage_kernel::Craft;
use sha2::{Digest, Sha256};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};
use tokio::task::spawn_blocking;
use tokio::time::sleep;

use crate::Identity;
use crate::large::STORE;
use crate::trouble::{Broken, Trouble, at};

const LOCK_POLL: Duration = Duration::from_millis(20);
const GIT_POLL: Duration = Duration::from_millis(100);
const LAST_WRITES: Duration = Duration::from_secs(5);
const READABLE_LENGTH: usize = 40;
const HASH_BYTES: usize = 10;
const OLD_ENOUGH_FOR_GIT_TO_TRUST: Duration = Duration::from_secs(2);
const READ_AT_ONCE: usize = 1 << 20;

#[derive(Debug, Clone)]
pub struct Lock {
    file: Arc<File>,
    path: PathBuf,
    folder: PathBuf,
    identity: Option<Identity>,
    craft: Option<Craft>,
}

impl Lock {
    pub async fn take(folder: &Path, name: &str, patience: Duration) -> Result<Self, Trouble> {
        let path = folder.join(name);
        let mut file = open_lock(folder, &path)?;
        let deadline = Instant::now() + patience;
        loop {
            match file.try_lock() {
                Ok(()) if !is_still_at(&file, &path)? => file = open_lock(folder, &path)?,
                Ok(()) => {
                    return Ok(Self {
                        file: Arc::new(file),
                        path,
                        folder: folder.to_owned(),
                        identity: None,
                        craft: None,
                    });
                }
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    sleep(LOCK_POLL).await;
                }
                Err(TryLockError::WouldBlock) => return Err(Trouble::Busy),
                Err(TryLockError::Error(source)) => return at(&path, Err(source)),
            }
        }
    }

    pub fn give_up_folder(self) -> Result<(), Trouble> {
        remove(&self.path)?;
        remove_if_empty(&self.folder)
    }

    pub fn committing_as(mut self, identity: Identity) -> Self {
        self.identity = Some(identity);
        self
    }

    pub fn identity(&self) -> Option<&Identity> {
        self.identity.as_ref()
    }

    pub fn crafted_with(mut self, craft: Option<Craft>) -> Self {
        self.craft = craft;
        self
    }

    pub fn craft(&self) -> Option<&Craft> {
        self.craft.as_ref()
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn held_by_child(&self) -> Result<Stdio, Trouble> {
        at(&self.path, self.file.try_clone()).map(Stdio::from)
    }
}

fn open_lock(folder: &Path, path: &Path) -> Result<File, Trouble> {
    at(folder, fs::create_dir_all(folder))?;
    let mut options = OpenOptions::new();
    at(
        path,
        options.create(true).write(true).truncate(false).open(path),
    )
}

fn is_still_at(file: &File, path: &Path) -> Result<bool, Trouble> {
    let held = at(path, file.metadata())?;
    match fs::symlink_metadata(path) {
        Ok(there) => Ok((there.dev(), there.ino()) == (held.dev(), held.ino())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => at(path, Err(error)),
    }
}

pub fn remove_if_empty(folder: &Path) -> Result<(), Trouble> {
    match fs::remove_dir(folder) {
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Ok(())
        }
        result => at(folder, result),
    }
}

pub async fn aside<T: Send + 'static>(
    lock: &Lock,
    work: impl FnOnce() -> Result<T, Trouble> + Send + 'static,
) -> Result<T, Trouble> {
    let held = lock.clone();
    let done = spawn_blocking(move || {
        let result = work();
        drop(held);
        result
    });
    match done.await {
        Ok(result) => result,
        Err(stopped) => Err(Trouble::Broken(Broken::Unexpected(stopped.to_string()))),
    }
}

pub fn folder_name(raw: &str) -> String {
    let readable: String = raw
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            c @ ('a'..='z' | '0'..='9') => c,
            _ => '-',
        })
        .take(READABLE_LENGTH)
        .collect();
    Sha256::digest(raw.as_bytes())
        .iter()
        .take(HASH_BYTES)
        .fold(format!("{readable}-"), |name, byte| {
            format!("{name}{byte:02x}")
        })
}

pub fn is_folder(path: &Path) -> Result<bool, Trouble> {
    Ok(kind(path)?.is_some_and(|kind| kind.is_dir()))
}

pub fn exists(path: &Path) -> Result<bool, Trouble> {
    Ok(kind(path)?.is_some())
}

fn kind(path: &Path) -> Result<Option<fs::FileType>, Trouble> {
    match fs::symlink_metadata(path) {
        Ok(found) => Ok(Some(found.file_type())),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(None)
        }
        Err(error) => at(path, Err(error)),
    }
}

pub fn ensure_plain_or_absent(path: &Path) -> Result<(), Trouble> {
    match kind(path)? {
        Some(kind) if kind.is_file() => Ok(()),
        Some(_) => Err(Trouble::Damaged(format!(
            "{} is not a plain file",
            path.display()
        ))),
        None => Ok(()),
    }
}

pub fn read_plain(path: &Path) -> Result<Option<Vec<u8>>, Trouble> {
    match kind(path)? {
        Some(kind) if kind.is_file() => at(path, fs::read(path)).map(Some),
        Some(_) => Err(Trouble::Damaged(format!(
            "{} is not a plain file",
            path.display()
        ))),
        None => Ok(None),
    }
}

pub fn entries(folder: &Path) -> Result<Vec<DirEntry>, Trouble> {
    if !is_folder(folder)? {
        return Ok(Vec::new());
    }
    let mut found = at(
        folder,
        fs::read_dir(folder).and_then(Iterator::collect::<Result<Vec<DirEntry>, _>>),
    )?;
    found.sort_by_key(DirEntry::file_name);
    Ok(found)
}

pub fn ensure_folder(path: &Path) -> Result<(), Trouble> {
    at(path, fs::create_dir_all(path))
}

pub fn write_executable(path: &Path, content: &[u8]) -> Result<(), Trouble> {
    write_safely(path, content)?;
    at(
        path,
        fs::set_permissions(path, Permissions::from_mode(0o755)),
    )
}

pub fn write_safely(path: &Path, content: &[u8]) -> Result<(), Trouble> {
    let draft = path.with_extension("new");
    let written = File::create(&draft).and_then(|mut file| {
        file.write_all(content)?;
        file.sync_all()
    });
    at(&draft, written)?;
    move_to(&draft, path)
}

pub fn append(path: &Path, content: &[u8]) -> Result<(), Trouble> {
    at(
        path,
        OpenOptions::new()
            .append(true)
            .open(path)
            .and_then(|mut file| file.write_all(content)),
    )
}

pub fn index_beside(tree: &Path) -> PathBuf {
    tree.with_extension("index")
}

pub fn copy_with_its_time(from: &Path, to: &Path) -> Result<bool, Trouble> {
    let Some(content) = read_plain(from)? else {
        return Ok(false);
    };
    let written = at(from, fs::metadata(from).and_then(|about| about.modified()))?;
    let copied = File::create(to).and_then(|mut file| {
        file.write_all(&content)?;
        file.set_modified(written)
    });
    at(to, copied)?;
    Ok(true)
}

pub fn is_file_of(path: &Path, size: u64) -> Result<bool, Trouble> {
    match fs::symlink_metadata(path) {
        Ok(about) => Ok(about.is_file() && about.len() == size),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            Ok(false)
        }
        Err(error) => at(path, Err(error)),
    }
}

pub fn read_if_short(path: &Path, longest: usize) -> Result<Option<Vec<u8>>, Trouble> {
    let about = at(path, fs::symlink_metadata(path))?;
    let is_short = usize::try_from(about.len()).is_ok_and(|size| size <= longest);
    if about.is_file() && is_short {
        at(path, fs::read(path)).map(Some)
    } else {
        Ok(None)
    }
}

pub fn share(from: &Path, to: &Path) -> Result<(), Trouble> {
    let about = at(from, fs::metadata(from))?;
    if about.nlink() == 1 && about.permissions().mode() & 0o222 != 0 {
        at(
            from,
            fs::set_permissions(from, Permissions::from_mode(0o444)),
        )?;
    }
    if let Some(folder) = to.parent() {
        ensure_folder(folder)?;
    }
    match fs::hard_link(from, to) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(_cannot_link) => at(to, fs::copy(from, to)).map(|_size| ()),
    }
}

pub fn copy_large(from: &Path, to: &Path, executable: bool) -> Result<(), Trouble> {
    at(to, fs::copy(from, to))?;
    let mode = if executable { 0o755 } else { 0o644 };
    at(to, fs::set_permissions(to, Permissions::from_mode(mode)))?;
    let settled = SystemTime::now()
        .checked_sub(OLD_ENOUGH_FOR_GIT_TO_TRUST)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    at(
        to,
        OpenOptions::new()
            .write(true)
            .open(to)
            .and_then(|file| file.set_modified(settled)),
    )
}

pub fn copy_checked(from: &Path, draft: &Path, hash: &str, to: &Path) -> Result<(), Trouble> {
    for folder in [draft, to].into_iter().filter_map(Path::parent) {
        ensure_folder(folder)?;
    }
    remove(draft)?;
    at(from, fs::copy(from, draft))?;
    if !holds(draft, hash)? {
        return remove(draft);
    }
    at(
        draft,
        fs::set_permissions(draft, Permissions::from_mode(0o444)),
    )?;
    at(to, fs::rename(draft, to))
}

pub fn holds(path: &Path, hash: &str) -> Result<bool, Trouble> {
    Ok(hash_of(path)? == hash)
}

fn hash_of(path: &Path) -> Result<String, Trouble> {
    let mut file = at(path, File::open(path))?;
    let mut hasher = Sha256::new();
    let mut piece = vec![0; READ_AT_ONCE];
    loop {
        let count = at(path, file.read(&mut piece))?;
        if count == 0 {
            break;
        }
        hasher.update(piece.get(..count).unwrap_or_default());
    }
    Ok(hasher
        .finalize()
        .iter()
        .fold(String::new(), |text, byte| format!("{text}{byte:02x}")))
}

pub fn move_to(from: &Path, to: &Path) -> Result<(), Trouble> {
    at(from, fs::rename(from, to))?;
    for folder in [from.parent(), to.parent()].into_iter().flatten() {
        at(
            folder,
            File::open(folder).and_then(|opened| opened.sync_all()),
        )?;
    }
    Ok(())
}

pub fn move_entry(from: &Path, to: &Path) -> Result<(), Trouble> {
    let about = at(from, fs::symlink_metadata(from))?;
    let mode = about.permissions().mode();
    let locked = about.is_dir() && mode & 0o200 == 0;
    if locked {
        at(
            from,
            fs::set_permissions(from, Permissions::from_mode(mode | 0o200)),
        )?;
    }
    move_to(from, to)?;
    if locked {
        at(to, fs::set_permissions(to, Permissions::from_mode(mode)))?;
    }
    Ok(())
}

pub fn remove(path: &Path) -> Result<(), Trouble> {
    let Some(kind) = kind(path)? else {
        return Ok(());
    };
    if !kind.is_dir() {
        return match fs::remove_file(path) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            result => at(path, result),
        };
    }
    let deadline = Instant::now() + LAST_WRITES;
    let mut opened = false;
    loop {
        match fs::remove_dir_all(path) {
            Err(error) if error.kind() == ErrorKind::PermissionDenied && !opened => {
                make_removable(path)?;
                opened = true;
            }
            Err(error)
                if error.kind() == ErrorKind::DirectoryNotEmpty && Instant::now() < deadline =>
            {
                std::thread::sleep(LOCK_POLL);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            result => return at(path, result),
        }
    }
}

fn make_removable(folder: &Path) -> Result<(), Trouble> {
    at(
        folder,
        fs::set_permissions(folder, Permissions::from_mode(0o700)),
    )?;
    for entry in entries(folder)? {
        if at(&entry.path(), entry.file_type())?.is_dir() {
            make_removable(&entry.path())?;
        }
    }
    Ok(())
}

pub fn remove_locks(git_dir: &Path) -> Result<Vec<PathBuf>, Trouble> {
    let mut removed = Vec::new();
    let mut folders = vec![git_dir.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in entries(&folder)? {
            let path = entry.path();
            let kind = at(&path, entry.file_type())?;
            if kind.is_dir() {
                if entry.file_name() != "hooks" && entry.file_name() != STORE {
                    folders.push(path);
                }
            } else if path.extension() == Some(OsStr::new("lock")) {
                at(&path, fs::remove_file(&path))?;
                removed.push(path);
            }
        }
    }
    removed.sort();
    Ok(removed)
}

pub fn remove_unfinished_packs(git_dir: &Path) -> Result<(), Trouble> {
    let objects = git_dir.join("objects");
    for folder in [objects.clone(), objects.join("pack")] {
        for entry in entries(&folder)? {
            if entry.file_name().to_string_lossy().starts_with("tmp_") {
                remove(&entry.path())?;
            }
        }
    }
    Ok(())
}

pub fn folders_holding_repos(tree: &Path) -> Result<Vec<PathBuf>, Trouble> {
    let mut found = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(folder) = folders.pop() {
        for entry in entries(&tree.join(&folder))? {
            let name = entry.file_name();
            if name.eq_ignore_ascii_case(".git") {
                if folder != Path::new("") {
                    found.push(folder.clone());
                }
            } else if at(&entry.path(), entry.file_type())?.is_dir() {
                folders.push(folder.join(name));
            }
        }
    }
    found.sort();
    Ok(found)
}

pub fn link_objects(from: &Path, to: &Path) -> Result<(), Trouble> {
    for folder in entries(from)? {
        let name = folder.file_name();
        let Some(name) = name.to_str() else { continue };
        let loose = name.len() == 2 && name.chars().all(|c| c.is_ascii_hexdigit());
        if !(loose || name == "pack") || !at(&folder.path(), folder.file_type())?.is_dir() {
            continue;
        }
        let target = to.join(name);
        at(&target, fs::create_dir_all(&target))?;
        for object in entries(&folder.path())? {
            let path = object.path();
            let wanted = if loose {
                path.extension().is_none() && !object.file_name().to_string_lossy().contains('_')
            } else {
                path.extension()
                    .is_some_and(|end| end == "pack" || end == "idx")
            };
            if wanted && at(&path, object.file_type())?.is_file() {
                let linked = target.join(object.file_name());
                at(&path, fs::hard_link(&path, &linked))?;
                if !at(&linked, fs::symlink_metadata(&linked))?.is_file() {
                    remove(&linked)?;
                }
            }
        }
    }
    Ok(())
}

pub async fn wait_for_git_in(folder: &Path, patience: Duration) -> Result<(), Trouble> {
    let deadline = Instant::now() + patience;
    loop {
        match no_git_running_in(folder) {
            Err(Trouble::InUse(_)) if Instant::now() < deadline => sleep(GIT_POLL).await,
            result => return result,
        }
    }
}

fn no_git_running_in(folder: &Path) -> Result<(), Trouble> {
    let folder = match fs::canonicalize(folder) {
        Ok(folder) => folder,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return at(folder, Err(error)),
    };
    let mut system = System::new().map_err(|_unsupported| Trouble::Broken(Broken::Processes))?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .without_tasks()
            .with_cwd(UpdateKind::Always),
    );
    if system.processes().is_empty() {
        return Err(Trouble::Broken(Broken::Processes));
    }
    let mut running: Vec<u32> = system
        .processes()
        .iter()
        .filter(|(_, process)| {
            process.status() != ProcessStatus::Zombie
                && process.name().to_string_lossy().starts_with("git")
                && process.cwd().is_some_and(|cwd| cwd.starts_with(&folder))
        })
        .map(|(pid, _)| pid.as_u32())
        .collect();
    running.sort_unstable();
    if running.is_empty() {
        Ok(())
    } else {
        Err(Trouble::InUse(running))
    }
}

#[cfg(test)]
mod tests {
    use super::{Lock, folder_name, remove};
    use crate::trouble::Trouble;
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::time::Duration;
    use tempfile::TempDir;

    const NO_WAIT: Duration = Duration::ZERO;

    #[test]
    fn repos_never_share_a_folder_or_leave_it() {
        let names = ["a/b", "a-b", "A/b", "..", "../x", "é", "e"].map(folder_name);
        for (i, name) in names.iter().enumerate() {
            assert!(!name.contains(['/', '.']), "{name}");
            assert!(!names[..i].contains(name), "{name}");
        }
        assert!(folder_name(&"é".repeat(200)).len() < 100);
    }

    #[tokio::test]
    async fn a_child_that_outlives_the_roost_keeps_the_lock() {
        let folder = TempDir::new().unwrap();
        let lock = Lock::take(folder.path(), "lock", NO_WAIT).await.unwrap();
        let mut child = Command::new("sleep")
            .arg("60")
            .stdin(lock.held_by_child().unwrap())
            .spawn()
            .unwrap();
        drop(lock);
        assert!(matches!(
            Lock::take(folder.path(), "lock", NO_WAIT).await,
            Err(Trouble::Busy)
        ));
        child.kill().unwrap();
        child.wait().unwrap();
        let soon = Duration::from_secs(10);
        assert!(Lock::take(folder.path(), "lock", soon).await.is_ok());
    }

    #[test]
    fn removes_read_only_folders_without_following_links() {
        let folder = TempDir::new().unwrap();
        let outside = folder.path().join("outside");
        let doomed = folder.path().join("doomed");
        fs::create_dir_all(doomed.join("a/b")).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("precious"), "x").unwrap();
        fs::write(doomed.join("a/b/file"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, doomed.join("a/link")).unwrap();
        for path in ["a/b", "a"] {
            fs::set_permissions(doomed.join(path), Permissions::from_mode(0o500)).unwrap();
        }
        remove(&doomed).unwrap();
        assert!(!doomed.exists());
        assert!(outside.join("precious").exists());
    }
}
