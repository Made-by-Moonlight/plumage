use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumage_client_app::{Limit, Sandbox, SandboxError, SandboxPolicy, Wrapped};

const SYSTEM_FOLDERS: [&str; 5] = ["/usr", "/bin", "/sbin", "/lib", "/lib64"];
const SYSTEM_FILES: [&str; 5] = [
    "/etc/ld.so.cache",
    "/etc/resolv.conf",
    "/etc/hosts",
    "/etc/ssl",
    "/etc/ca-certificates",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bubblewrap {
    program: PathBuf,
}

impl Bubblewrap {
    pub fn at(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    pub fn found() -> Result<Self, SandboxError> {
        let path = std::env::var_os("PATH").ok_or(SandboxError::Unsupported)?;
        std::env::split_paths(&path)
            .map(|folder| folder.join("bwrap"))
            .find(|candidate| candidate.is_file())
            .map(Self::at)
            .ok_or(SandboxError::Unsupported)
    }

    pub fn command(
        &self,
        policy: &SandboxPolicy,
        program: impl AsRef<Path>,
        arguments: &[OsString],
    ) -> Result<Command, SandboxError> {
        let mut command = Command::new(&self.program);
        command.args(flags(policy)?);
        command.arg("--").arg(program.as_ref()).args(arguments);
        Ok(command)
    }
}

impl Sandbox for Bubblewrap {
    fn wrap(
        &self,
        policy: &SandboxPolicy,
        program: &Path,
        arguments: &[OsString],
    ) -> Result<Wrapped, SandboxError> {
        let command = self.command(policy, program, arguments)?;
        Ok(Wrapped {
            program: PathBuf::from(command.get_program()),
            arguments: command.get_args().map(OsString::from).collect(),
        })
    }

    fn confine(&self, policy: &SandboxPolicy) -> Result<(), SandboxError> {
        let mut probe = self.command(policy, "/usr/bin/env", &[])?;
        let output = probe
            .output()
            .map_err(|error| SandboxError::LimitNotApplied {
                limit: Limit::Workspace,
                reason: format!("bubblewrap could not start: {error}"),
            })?;
        if output.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&output.stderr);
        Err(SandboxError::LimitNotApplied {
            limit: Limit::Workspace,
            reason: said.trim().to_owned(),
        })
    }
}

fn require_absolute(limit: Limit, path: &Path) -> Result<(), SandboxError> {
    if path.is_absolute() {
        return Ok(());
    }
    Err(SandboxError::LimitNotApplied {
        limit,
        reason: format!("{} is not an absolute path", path.display()),
    })
}

fn bind(flags: &mut Vec<OsString>, how: &str, path: &Path) {
    flags.push(how.into());
    flags.push(path.into());
    flags.push(path.into());
}

fn flags(policy: &SandboxPolicy) -> Result<Vec<OsString>, SandboxError> {
    let mut flags: Vec<OsString> = ["--die-with-parent", "--unshare-pid", "--unshare-ipc"]
        .into_iter()
        .map(OsString::from)
        .collect();
    for folder in SYSTEM_FOLDERS.into_iter().map(Path::new) {
        match std::fs::read_link(folder) {
            Ok(target) => {
                flags.push("--symlink".into());
                flags.push(target.into());
                flags.push(folder.into());
            }
            Err(_) if folder.exists() => bind(&mut flags, "--ro-bind", folder),
            Err(_) => {}
        }
    }
    for file in SYSTEM_FILES.into_iter().map(Path::new) {
        let Ok(real) = file.canonicalize() else {
            continue;
        };
        if real == file {
            bind(&mut flags, "--ro-bind", file);
            continue;
        }
        if let Ok(target) = std::fs::read_link(file) {
            bind(&mut flags, "--ro-bind", &real);
            flags.push("--symlink".into());
            flags.push(target.into());
            flags.push(file.into());
        }
    }
    for argument in ["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"] {
        flags.push(argument.into());
    }
    let groups = [
        (Limit::Tools, "--ro-bind", &policy.tools),
        (Limit::HarnessLogin, "--bind", &policy.harness_login),
        (Limit::BuildOutput, "--bind", &policy.build_output),
    ];
    for (limit, how, paths) in groups {
        for path in paths {
            require_absolute(limit, path)?;
            bind(&mut flags, how, path);
        }
    }
    require_absolute(Limit::Workspace, &policy.workspace)?;
    bind(&mut flags, "--bind", &policy.workspace);
    flags.push("--chdir".into());
    flags.push(policy.workspace.clone().into());
    Ok(flags)
}
