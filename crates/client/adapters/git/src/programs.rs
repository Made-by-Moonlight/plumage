use std::env::{split_paths, var_os};
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use plumage_client_app::Toolchain;

#[derive(Debug, Clone, Default)]
pub struct Programs {
    toolchain: Arc<Mutex<Toolchain>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    file: String,
    path: String,
}

impl Programs {
    pub fn look_in(&self, toolchain: &Toolchain) {
        let mut known = self
            .toolchain
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *known = toolchain.clone();
    }

    fn path(&self) -> OsString {
        let inherited = var_os("PATH").unwrap_or_default();
        self.toolchain
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .path_before(&inherited)
    }

    pub fn find(&self, name: &str) -> Option<Program> {
        let path = self.path();
        let file = split_paths(&path)
            .filter(|folder| folder.is_absolute())
            .map(|folder| folder.join(name))
            .find(|file| is_program(file))?;
        Some(Program {
            file: file.to_str()?.to_owned(),
            path: path.to_str()?.to_owned(),
        })
    }
}

impl Program {
    pub fn file(&self) -> &str {
        &self.file
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn outside_the_repo_it_serves(&self, arguments: &str) -> String {
        format!(
            "repo=$(git rev-parse --absolute-git-dir) && tree=$PWD && cd / && \
             GIT_DIR=\"$repo\" GIT_WORK_TREE=\"$tree\" \
             GIT_CONFIG_PARAMETERS=\"'core.hooksPath=/dev/null'\" {} {arguments}",
            shell_quoted(&self.file)
        )
    }

    pub fn outside_any_repo_but(&self, tree: &str, arguments: &str) -> String {
        format!(
            "cd / && GIT_WORK_TREE={} PATH={} {} {arguments}",
            shell_quoted(tree),
            shell_quoted(&self.path),
            shell_quoted(&self.file)
        )
    }

    pub fn outside_any_repo(&self, arguments: &str) -> String {
        format!(
            "cd / && PATH={} {} {arguments}",
            shell_quoted(&self.path),
            shell_quoted(&self.file)
        )
    }
}

pub fn shell_quoted(raw: &str) -> String {
    format!("'{}'", raw.replace('\'', "'\\''"))
}

fn is_program(file: &Path) -> bool {
    std::fs::metadata(file)
        .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use plumage_client_app::Toolchain;
    use tempfile::TempDir;

    use super::Programs;

    #[test]
    fn a_program_is_found_in_the_toolchains_folders_and_run_by_its_whole_path() {
        let home = TempDir::new().unwrap();
        let odd = home.path().join("it's here");
        let plain = home.path().join("plain");
        for folder in [&odd, &plain] {
            fs::create_dir(folder).unwrap();
        }
        let name = "plumage-only-in-a-toolchain";
        fs::write(plain.join(name), "not a program").unwrap();
        fs::write(odd.join(name), "#!/bin/sh\npwd\necho \"$0 $*\"\n").unwrap();
        fs::set_permissions(odd.join(name), Permissions::from_mode(0o755)).unwrap();

        let programs = Programs::default();
        assert_eq!(programs.find(name), None);
        programs.look_in(&Toolchain::new([plain, odd.clone()]).unwrap());
        let command = programs.find(name).unwrap().outside_any_repo("say it");
        let said = Command::new("sh")
            .args(["-c", &command])
            .current_dir(home.path())
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(said.stdout).unwrap(),
            format!("/\n{} say it\n", odd.join(name).display())
        );
    }
}
