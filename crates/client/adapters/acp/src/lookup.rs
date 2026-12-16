use std::env::{split_paths, var_os};
use std::ffi::{OsStr, OsString};
use std::path::Path;

use rustix::fs::{Access, access};

#[derive(Debug, thiserror::Error)]
#[error(
    "no such program is in any folder of the roost's PATH, which is {}",
    .path.to_string_lossy()
)]
pub struct NotOnPath {
    pub path: OsString,
}

fn is_program(file: &Path) -> bool {
    file.is_file() && access(file, Access::EXEC_OK).is_ok()
}

fn find_in(path: &OsStr, command: &str) -> Result<(), NotOnPath> {
    let named_in_full = command.contains('/');
    if named_in_full || split_paths(path).any(|folder| is_program(&folder.join(command))) {
        Ok(())
    } else {
        Err(NotOnPath {
            path: path.to_owned(),
        })
    }
}

pub fn find_command(command: &str) -> Result<(), NotOnPath> {
    find_in(&var_os("PATH").unwrap_or_default(), command)
}

#[cfg(test)]
mod tests {
    use std::env::join_paths;
    use std::fs::{Permissions, create_dir, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;

    use super::find_in;

    #[test]
    fn finds_only_programs_and_names_the_path_it_searched() {
        let home = tempfile::tempdir().unwrap();
        let folders = ["a", "b"].map(|name| home.path().join(name));
        for folder in &folders {
            create_dir(folder).unwrap();
        }
        let harness = folders[1].join("harness");
        write(&harness, "").unwrap();
        let path = join_paths(&folders).unwrap();

        set_permissions(&harness, Permissions::from_mode(0o644)).unwrap();
        let said = find_in(&path, "harness").unwrap_err().to_string();
        assert!(said.ends_with(path.to_str().unwrap()), "{said}");

        set_permissions(&harness, Permissions::from_mode(0o755)).unwrap();
        find_in(&path, "harness").unwrap();
    }

    #[test]
    fn leaves_a_command_named_by_its_path_alone() {
        find_in("".as_ref(), "/opt/harness").unwrap();
    }
}
