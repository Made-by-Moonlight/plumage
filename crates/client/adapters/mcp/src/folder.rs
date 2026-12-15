use std::fs::{DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use tokio::net::UnixListener;

use crate::door::OpenDoorError;

const SOCKET: &str = "roost.sock";
const LOCK: &str = "roost.lock";
const LONGEST_SOCKET_PATH: usize = 103;
const OPEN_TO_OTHERS: u32 = 0o077;

#[derive(Debug)]
pub(crate) struct PrivateSocket {
    path: PathBuf,
    _lock: File,
}

impl PrivateSocket {
    pub(crate) fn bind(folder: &Path) -> Result<(Self, UnixListener), OpenDoorError> {
        let path = folder.join(SOCKET);
        let length = path.as_os_str().len();
        if length > LONGEST_SOCKET_PATH {
            return Err(OpenDoorError::PathTooLong {
                length,
                max: LONGEST_SOCKET_PATH,
            });
        }
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .map_err(OpenDoorError::Unavailable)?;
        check_private(folder)?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(folder.join(LOCK))
            .map_err(OpenDoorError::Unavailable)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(OpenDoorError::InUse),
            Err(TryLockError::Error(error)) => return Err(OpenDoorError::Unavailable(error)),
        }
        remove(&path).map_err(OpenDoorError::Unavailable)?;
        let listener = UnixListener::bind(&path).map_err(OpenDoorError::Unavailable)?;
        std::fs::set_permissions(&path, Permissions::from_mode(0o600))
            .map_err(OpenDoorError::Unavailable)?;
        Ok((Self { path, _lock: lock }, listener))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PrivateSocket {
    fn drop(&mut self) {
        drop(remove(&self.path));
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}

fn check_private(folder: &Path) -> Result<(), OpenDoorError> {
    let found = std::fs::symlink_metadata(folder).map_err(OpenDoorError::Unavailable)?;
    let ours = found.uid() == nix::unistd::geteuid().as_raw();
    if found.is_dir() && ours && found.mode() & OPEN_TO_OTHERS == 0 {
        Ok(())
    } else {
        Err(OpenDoorError::NotPrivate)
    }
}

#[cfg(test)]
mod tests {
    use super::PrivateSocket;
    use crate::door::OpenDoorError;
    use std::fs::Permissions;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    #[tokio::test]
    async fn only_the_user_can_reach_the_socket() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("a/run");
        let (socket, _listener) = PrivateSocket::bind(&folder).unwrap();
        assert_eq!(folder.metadata().unwrap().mode() & 0o777, 0o700);
        assert_eq!(socket.path().metadata().unwrap().mode() & 0o777, 0o600);
        let path = socket.path().to_owned();
        drop(socket);
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn a_folder_others_can_enter_or_a_link_is_refused() {
        let home = tempfile::tempdir().unwrap();
        let open = home.path().join("open");
        std::fs::create_dir(&open).unwrap();
        std::fs::set_permissions(&open, Permissions::from_mode(0o750)).unwrap();
        assert!(matches!(
            PrivateSocket::bind(&open),
            Err(OpenDoorError::NotPrivate)
        ));
        std::fs::set_permissions(&open, Permissions::from_mode(0o700)).unwrap();
        let link = home.path().join("link");
        symlink(&open, &link).unwrap();
        assert!(matches!(
            PrivateSocket::bind(&link),
            Err(OpenDoorError::NotPrivate)
        ));
    }

    #[tokio::test]
    async fn a_second_roost_is_refused_but_a_dead_ones_socket_is_replaced() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("run");
        let (first, listener) = PrivateSocket::bind(&folder).unwrap();
        assert!(matches!(
            PrivateSocket::bind(&folder),
            Err(OpenDoorError::InUse)
        ));
        drop((first, listener));
        std::fs::write(folder.join("roost.sock"), "stale").unwrap();
        PrivateSocket::bind(&folder).unwrap();
    }

    #[tokio::test]
    async fn a_path_no_socket_can_have_is_refused_before_anything_is_made() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("x".repeat(100));
        assert!(matches!(
            PrivateSocket::bind(&folder),
            Err(OpenDoorError::PathTooLong { max: 103, .. })
        ));
        assert!(!folder.exists());
    }
}
