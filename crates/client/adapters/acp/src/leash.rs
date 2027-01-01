use std::collections::{BTreeSet, VecDeque};
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use plumage_client_app::{
    ASKED_BY_VARIABLE, CommandAccess, GitIdentity, KnownProcess, SandboxError, SaveRecordError,
    SessionMarker, SessionWitness, StopSessionError, Toolchain,
};
use plumage_kernel::Fault;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::Notify;
use tokio::time::{interval, timeout};

use crate::confinement::{Confinement, Launch, Prepared};
use crate::logins::Logins;
use crate::process::{Marker, ProcessTree, Survivors};

const PATH: &str = "PATH";
const TEMP: &str = "TMPDIR";
const SCRATCH_ROOTS: [&str; 2] = ["/var/tmp", FALLBACK_ROOT];
const FALLBACK_ROOT: &str = "/tmp";
const MOUNTS: &str = "/proc/mounts";
const IN_MEMORY: [&str; 2] = ["tmpfs", "ramfs"];
const SESSION_PREFIX: &str = "PLUMAGE_SESSION_";

pub fn with_toolchain(command: &mut Command, toolchain: &Toolchain) {
    if !toolchain.folders().is_empty() {
        let inherited = std::env::var_os(PATH).unwrap_or_default();
        command.env(PATH, toolchain.path_before(&inherited));
    }
    for variable in toolchain.variables() {
        command.env(&variable.name, &variable.value);
    }
}

pub fn with_plumage(command: &mut Command, toolchain: &Toolchain, access: &CommandAccess) {
    let first = std::iter::once(access.command.folder.clone());
    let folders = first.chain(toolchain.folders().iter().cloned());
    if let Ok(searched) = Toolchain::new(folders) {
        let inherited = std::env::var_os(PATH).unwrap_or_default();
        command.env(PATH, searched.path_before(&inherited));
    }
    command.env_remove(ASKED_BY_VARIABLE);
    for (name, value) in access.variables() {
        command.env(name, value);
    }
}

pub fn with_identity(command: &mut Command, identity: &GitIdentity) {
    command
        .env("GIT_AUTHOR_NAME", &identity.name)
        .env("GIT_AUTHOR_EMAIL", &identity.email)
        .env("GIT_COMMITTER_NAME", &identity.name)
        .env("GIT_COMMITTER_EMAIL", &identity.email);
}

pub const TIME_TO_DRAIN: Duration = Duration::from_millis(500);
const LOOK_EVERY: Duration = Duration::from_secs(1);

#[derive(Debug)]
struct Scratch(PathBuf);

fn in_memory(mounts: &str, folder: &Path) -> bool {
    let holding = mounts
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace().skip(1);
            Some((fields.next()?, fields.next()?))
        })
        .filter(|(mount, _)| folder.starts_with(mount))
        .max_by_key(|(mount, _)| mount.len());
    holding.is_some_and(|(_, kind)| IN_MEMORY.contains(&kind))
}

fn scratch_root(mounts: &str, is_folder: impl Fn(&Path) -> bool) -> &'static Path {
    SCRATCH_ROOTS
        .into_iter()
        .map(Path::new)
        .find(|root| is_folder(root) && !in_memory(mounts, root))
        .unwrap_or(Path::new(FALLBACK_ROOT))
}

fn own_part(marker: &SessionMarker) -> Option<&str> {
    let own = marker.as_str().strip_prefix(SESSION_PREFIX)?;
    let plain = !own.is_empty() && own.chars().all(|c| c.is_ascii_digit() || c == '_');
    plain.then_some(own)
}

fn scratch_path(root: &Path, own: &str) -> PathBuf {
    root.join(format!("plumage-{own}"))
}

impl Scratch {
    fn create(marker: &SessionMarker) -> io::Result<Self> {
        let own = own_part(marker).ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        let mounts = fs::read_to_string(MOUNTS).unwrap_or_default();
        let folder = scratch_path(scratch_root(&mounts, Path::is_dir), own);
        DirBuilder::new().mode(0o700).create(&folder)?;
        Ok(Self(folder))
    }
}

pub fn remove_scratch_of(marker: &SessionMarker) {
    let Some(own) = own_part(marker) else {
        return;
    };
    for root in SCRATCH_ROOTS {
        remove_all(&scratch_path(Path::new(root), own));
    }
}

fn make_writable(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() {
        drop(fs::set_permissions(path, fs::Permissions::from_mode(0o700)));
        if let Ok(entries) = fs::read_dir(path) {
            for entry in entries.flatten() {
                make_writable(&entry.path());
            }
        }
    }
}

fn remove_all(folder: &Path) {
    make_writable(folder);
    drop(fs::remove_dir_all(folder));
}

impl Drop for Scratch {
    fn drop(&mut self) {
        remove_all(&self.0);
    }
}

#[derive(Debug)]
pub struct Leash {
    tree: Arc<ProcessTree>,
    logins: Arc<Mutex<Logins>>,
    _scratch: Scratch,
}

fn keep_logins(logins: &Mutex<Logins>) {
    let not_kept = logins.lock().unwrap_or_else(PoisonError::into_inner).keep();
    for refused in not_kept {
        eprintln!("plumage-roost: {refused}");
    }
}

impl Drop for Leash {
    fn drop(&mut self) {
        drop(self.tree.kill());
        keep_logins(&self.logins);
    }
}

pub enum LaunchError {
    Cannot(Fault),
    Confined(SandboxError),
    NotRecorded(SaveRecordError),
}

#[derive(Debug, thiserror::Error)]
#[error("it started without its input, output or process number")]
pub struct IncompleteChild;

pub struct Lookout {
    tree: Arc<ProcessTree>,
    logins: Arc<Mutex<Logins>>,
    witness: Arc<dyn SessionWitness>,
    written: BTreeSet<KnownProcess>,
}

impl Leash {
    pub fn launch(
        confinement: &Confinement,
        launch: &Launch<'_>,
        configure: impl FnOnce(&mut Command),
        witness: Arc<dyn SessionWitness>,
    ) -> Result<(Self, Child, Lookout), LaunchError> {
        let marker = Marker::unique();
        let scratch = Scratch::create(marker.recorded())
            .map_err(|error| LaunchError::Cannot(Fault::new(error)))?;
        let Prepared {
            mut command,
            logins,
        } = confinement
            .command(launch, &scratch.0)
            .map_err(LaunchError::Confined)?;
        let logins = Arc::new(Mutex::new(logins));
        configure(&mut command);
        command.env(TEMP, &scratch.0);
        witness
            .starting(marker.recorded())
            .map_err(LaunchError::NotRecorded)?;
        let child = command
            .env(marker.name(), Marker::VALUE)
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| LaunchError::Cannot(Fault::new(error)))?;
        let root = child
            .id()
            .ok_or_else(|| LaunchError::Cannot(Fault::new(IncompleteChild)))?;
        let leash = Self {
            tree: Arc::new(ProcessTree::new(root, marker)),
            logins: Arc::clone(&logins),
            _scratch: scratch,
        };
        leash
            .tree
            .look()
            .map_err(|error| LaunchError::Cannot(Fault::new(error)))?;
        let written = leash.tree.known();
        witness
            .running(&Vec::from_iter(written.iter().copied()))
            .map_err(LaunchError::NotRecorded)?;
        let lookout = Lookout {
            tree: Arc::clone(&leash.tree),
            logins,
            witness,
            written,
        };
        Ok((leash, child, lookout))
    }

    pub async fn end(&self, grace: Duration) -> Result<(), StopSessionError> {
        let tree = Arc::clone(&self.tree);
        let ended = match tokio::task::spawn_blocking(move || tree.end(grace)).await {
            Ok(ended) => ended,
            Err(_) => self.tree.kill(),
        };
        ended.map_err(|Survivors(pids)| StopSessionError::StillRunning(pids))
    }
}

impl Lookout {
    pub async fn keep_looking(self) -> Option<SaveRecordError> {
        let Self {
            tree,
            logins,
            witness,
            mut written,
        } = self;
        let mut ticks = interval(LOOK_EVERY);
        loop {
            ticks.tick().await;
            let (tree, witness) = (Arc::clone(&tree), Arc::clone(&witness));
            let logins = Arc::clone(&logins);
            let before = std::mem::take(&mut written);
            let looked = tokio::task::spawn_blocking(move || {
                keep_logins(&logins);
                drop(tree.look_without_marks());
                let known = tree.known();
                if known != before
                    && let Err(error) = witness.running(&Vec::from_iter(known.iter().copied()))
                {
                    drop(tree.kill());
                    return Err(error);
                }
                Ok(known)
            });
            match looked.await {
                Ok(Ok(known)) => written = known,
                Ok(Err(error)) => return Some(error),
                Err(_) => return None,
            }
        }
    }
}

#[derive(Debug)]
pub struct Tail {
    most: usize,
    bytes: Mutex<VecDeque<u8>>,
    ended: Notify,
}

impl Tail {
    pub fn of(most: usize) -> Self {
        Self {
            most,
            bytes: Mutex::default(),
            ended: Notify::new(),
        }
    }

    pub async fn keep(&self, mut output: impl AsyncRead + Unpin) {
        let mut chunk = vec![0; 16 * 1024];
        while let Ok(read @ 1..) = output.read(&mut chunk).await {
            let mut bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
            bytes.extend(chunk.iter().take(read));
            let excess = bytes.len().saturating_sub(self.most);
            bytes.drain(..excess);
        }
        self.ended.notify_one();
    }

    pub async fn read(&self) -> Vec<u8> {
        drop(timeout(TIME_TO_DRAIN, self.ended.notified()).await);
        let mut bytes = self.bytes.lock().unwrap_or_else(PoisonError::into_inner);
        bytes.make_contiguous().to_vec()
    }
}

#[cfg(test)]
mod scratch_tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::{Scratch, in_memory, own_part, remove_scratch_of, scratch_root};
    use crate::process::Marker;
    use plumage_client_app::SessionMarker;

    #[test]
    fn a_scratch_folder_is_short_and_removed_with_its_read_only_files() {
        let marker = Marker::unique();
        let scratch = Scratch::create(marker.recorded()).unwrap();
        let folder = scratch.0.clone();
        assert!(folder.as_os_str().len() < 60);
        let inner = folder.join("locked");
        fs::create_dir(&inner).unwrap();
        fs::write(inner.join("file"), "x").unwrap();
        fs::set_permissions(&inner, fs::Permissions::from_mode(0o500)).unwrap();
        drop(scratch);
        assert!(!folder.exists());
    }

    const MOUNTS_TEXT: &str = "tmpfs /tmp tmpfs rw 0 0\n/dev/sda1 / ext4 rw 0 0\n/dev/sda2 /var ext4 rw 0 0\ntmpfs /var/tmp/ram tmpfs rw 0 0\n";

    #[test]
    fn a_scratch_folder_is_on_disk_wherever_there_is_a_disk_to_hold_it() {
        let disk = "/dev/sda1 / ext4 rw 0 0\n";
        let temp_in_memory = "/dev/sda1 / ext4 rw 0 0\ntmpfs /tmp tmpfs rw 0 0\n";
        let all_in_memory = "tmpfs / tmpfs rw 0 0\ntmpfs /tmp tmpfs rw 0 0\n";
        let only_temp = |folder: &Path| folder == Path::new("/tmp");
        assert_eq!(
            scratch_root(temp_in_memory, |_| true),
            Path::new("/var/tmp")
        );
        assert_eq!(scratch_root(disk, only_temp), Path::new("/tmp"));
        assert_eq!(scratch_root(all_in_memory, |_| true), Path::new("/tmp"));
        assert_eq!(scratch_root(temp_in_memory, only_temp), Path::new("/tmp"));
    }

    #[test]
    fn a_folder_is_in_memory_by_the_longest_mount_holding_it() {
        for (folder, memory) in [
            ("/tmp", true),
            ("/tmp/x/y", true),
            ("/var/tmp", false),
            ("/var/tmp/ram/x", true),
            ("/tmpx", false),
        ] {
            assert_eq!(
                in_memory(MOUNTS_TEXT, std::path::Path::new(folder)),
                memory,
                "{folder}"
            );
        }
    }

    #[test]
    fn only_a_marker_plumage_made_names_a_folder_to_remove() {
        let own = |text: &str| own_part(&SessionMarker::new(text.to_owned())).map(str::to_owned);
        assert_eq!(own("PLUMAGE_SESSION_12_3_456").as_deref(), Some("12_3_456"));
        for bad in [
            "PLUMAGE_SESSION_",
            "PLUMAGE_SESSION_../etc",
            "OTHER_1",
            "PLUMAGE_SESSION_1/2",
        ] {
            assert_eq!(own(bad), None, "{bad}");
        }
        let outside = tempfile::TempDir::new().unwrap();
        let victim = outside.path().join("keep");
        fs::create_dir(&victim).unwrap();
        let text = format!("PLUMAGE_SESSION_../..{}", victim.display());
        remove_scratch_of(&SessionMarker::new(text));
        assert!(victim.exists());
    }
}

#[cfg(test)]
mod identity_tests {
    use std::ffi::OsStr;

    use std::path::PathBuf;

    use plumage_client_app::{CommandAccess, GitIdentity, PlumageCommand, Toolchain};
    use tokio::process::Command;

    use super::{with_identity, with_plumage};

    fn set(command: &Command, name: &str) -> Option<String> {
        let mut found = command.as_std().get_envs();
        found
            .find(|(key, _)| *key == OsStr::new(name))
            .and_then(|(_, value)| value)
            .map(|value| value.to_string_lossy().into_owned())
    }

    #[test]
    fn a_designer_finds_plumage_first_on_its_path_set_to_its_roost_and_acting_as_itself() {
        let access = CommandAccess {
            command: PlumageCommand {
                folder: PathBuf::from("/opt/plumage/bin"),
                server: "http://127.0.0.1:9".to_owned(),
                home: PathBuf::from("/var/roost"),
                socket: PathBuf::from("/var/roost/run/ask.sock"),
            },
            designer: "kite".parse().unwrap(),
            asked_by: Some("tawny".parse().unwrap()),
        };
        let toolchain = Toolchain::new([PathBuf::from("/opt/mise/shims")]).unwrap();
        let mut command = Command::new("true");
        with_plumage(&mut command, &toolchain, &access);
        let path = set(&command, "PATH").unwrap();
        assert!(
            path.starts_with("/opt/plumage/bin:/opt/mise/shims"),
            "{path}"
        );
        assert_eq!(
            set(&command, "PLUMAGE_SERVER").as_deref(),
            Some("http://127.0.0.1:9")
        );
        assert_eq!(set(&command, "PLUMAGE_HOME").as_deref(), Some("/var/roost"));
        assert_eq!(set(&command, "PLUMAGE_DESIGNER").as_deref(), Some("kite"));
        assert_eq!(set(&command, "PLUMAGE_ASKED_BY").as_deref(), Some("tawny"));
    }

    #[test]
    fn a_harness_commits_as_the_identity_it_was_given() {
        let identity = GitIdentity::parse("Kit Wren", "kit@example.com").unwrap();
        let mut command = Command::new("true");
        with_identity(&mut command, &identity);
        for name in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"] {
            assert_eq!(set(&command, name).as_deref(), Some("Kit Wren"));
        }
        for email in ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
            assert_eq!(set(&command, email).as_deref(), Some("kit@example.com"));
        }
    }
}
