use std::env::{split_paths, var_os};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use plumage_client_app::{HarnessDefinition, HarnessMissing, ProgramFinder, Toolchain};
use rustix::fs::{Access, access};

const PRIVATE_FOLDER: &str = "libexec";
const LOGIN: &str = "login";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub command: PathBuf,
    pub login: String,
}

#[derive(Debug, Clone, Default)]
pub struct Programs {
    packages: Option<PathBuf>,
}

impl Programs {
    pub fn new(packages: Option<PathBuf>) -> Self {
        Self { packages }
    }

    pub fn find(
        &self,
        harness: &HarnessDefinition,
        toolchain: &Toolchain,
    ) -> Result<Program, HarnessMissing> {
        let path = toolchain.path_before(&var_os("PATH").unwrap_or_default());
        self.find_with(harness, &path)
    }

    fn find_with(
        &self,
        harness: &HarnessDefinition,
        path: &OsStr,
    ) -> Result<Program, HarnessMissing> {
        self.in_package(harness)
            .or_else(|| on_path(harness, path))
            .ok_or_else(|| HarnessMissing {
                harness: harness.name.clone(),
                install: harness.install.clone(),
            })
    }

    fn in_package(&self, harness: &HarnessDefinition) -> Option<Program> {
        let packages = self.packages.as_ref()?;
        let folder = packages.join(harness.bundle.as_ref()?).join(PRIVATE_FOLDER);
        let Ok(command) = folder.join(&harness.command).canonicalize() else {
            return None;
        };
        is_program(&command).then(|| Program {
            command,
            login: folder.join(LOGIN).display().to_string(),
        })
    }
}

fn on_path(harness: &HarnessDefinition, path: &OsStr) -> Option<Program> {
    let named_in_full = harness.command.contains('/');
    let found =
        named_in_full || split_paths(path).any(|folder| is_program(&folder.join(&harness.command)));
    found.then(|| Program {
        command: PathBuf::from(&harness.command),
        login: harness.login.clone(),
    })
}

#[derive(Debug)]
pub struct ProgramsOnPath {
    path: std::ffi::OsString,
}

impl ProgramsOnPath {
    pub fn with(toolchain: &Toolchain) -> Self {
        Self {
            path: toolchain.path_before(&var_os("PATH").unwrap_or_default()),
        }
    }
}

impl ProgramFinder for ProgramsOnPath {
    fn finds(&self, program: &str) -> bool {
        split_paths(&self.path).any(|folder| is_program(&folder.join(program)))
    }
}

pub fn is_program(file: &Path) -> bool {
    file.is_file() && access(file, Access::EXEC_OK).is_ok()
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, create_dir_all, remove_dir_all, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use plumage_client_app::{HarnessDefinition, Toolchain};

    use super::{Program, Programs};
    use crate::shipped_definitions;

    fn claude() -> HarnessDefinition {
        shipped_definitions().unwrap().swap_remove(0)
    }

    fn put(file: &Path, mode: u32) {
        create_dir_all(file.parent().unwrap()).unwrap();
        write(file, "").unwrap();
        set_permissions(file, Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn finds_only_programs_on_the_path_and_says_how_to_install_one() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(claude().command);
        let look = || Programs::default().find_with(&claude(), home.path().as_os_str());

        put(&file, 0o644);
        let missing = look().unwrap_err().to_string();
        assert!(missing.contains("tap/plumage-claude`"), "{missing}");

        put(&file, 0o755);
        let found = look().unwrap();
        assert_eq!(found.command, Path::new("claude-agent-acp"));
        assert_eq!(found.login, "claude auth login");
    }

    #[test]
    fn prefers_the_packaged_version_for_as_long_as_it_is_there() {
        let home = tempfile::tempdir().unwrap();
        let (path, packages) = (home.path().join("bin"), home.path().join("opt"));
        put(&path.join("claude-agent-acp"), 0o755);
        let programs = Programs::new(Some(packages.clone()));
        let look = || programs.find_with(&claude(), path.as_os_str()).unwrap();
        assert_eq!(look().command, Path::new("claude-agent-acp"));

        let folder = packages.join("plumage-claude/libexec");
        put(&folder.join("claude-agent-acp"), 0o755);
        let shipped = Program {
            command: folder.join("claude-agent-acp").canonicalize().unwrap(),
            login: folder.join("login").display().to_string(),
        };
        assert_eq!(look(), shipped);

        remove_dir_all(&packages).unwrap();
        assert_eq!(look().command, Path::new("claude-agent-acp"));
    }

    #[test]
    fn looks_in_the_toolchain_folders_before_the_roosts_own_path() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join("tools");
        let harness = HarnessDefinition {
            command: "plumage-harness-only-in-a-toolchain".to_owned(),
            ..claude()
        };
        let programs = Programs::default();
        put(&folder.join(&harness.command), 0o755);
        let toolchain = Toolchain::new([home.path().join("empty"), folder]).unwrap();
        let found = programs.find(&harness, &toolchain).unwrap();
        assert_eq!(found.command, Path::new(&harness.command));
        programs.find(&harness, &Toolchain::default()).unwrap_err();
    }

    #[test]
    fn leaves_a_command_named_by_its_path_alone() {
        let harness = HarnessDefinition {
            command: "/opt/harness".to_owned(),
            ..claude()
        };
        Programs::default()
            .find_with(&harness, "".as_ref())
            .unwrap();
    }
}
