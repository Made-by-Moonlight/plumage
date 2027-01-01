use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumage_client_app::{Limit, Sandbox, SandboxError, SandboxPolicy, Wrapped};

const SYSTEM_FOLDERS: [&str; 5] = ["/usr", "/bin", "/sbin", "/lib", "/lib64"];
const PACKAGED: &str = "bubblewrap/bin";
const SYSTEM_PROGRAM_FOLDERS: [&str; 3] = ["/usr/bin", "/bin", "/usr/local/bin"];
const SYSTEM_FILES: [&str; 9] = [
    "/etc/ld.so.cache",
    "/etc/passwd",
    "/etc/group",
    "/etc/nsswitch.conf",
    "/etc/alternatives",
    "/etc/resolv.conf",
    "/etc/hosts",
    "/etc/ssl",
    "/etc/ca-certificates",
];

const NEEDED_FOR_CHANGING_TOOLS: &str = "0.11.0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bubblewrap {
    program: PathBuf,
    shortfall: Option<String>,
}

fn overlays_refused(program: &Path) -> Option<String> {
    let probe = std::env::temp_dir();
    let output = Command::new(program)
        .args(["--ro-bind", "/", "/", "--overlay-src"])
        .arg(&probe)
        .arg("--tmp-overlay")
        .arg(&probe)
        .args(["--", "/bin/sh", "-c", ":"])
        .output();
    let said = match output {
        Ok(output) if output.status.success() => return None,
        Ok(output) => String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        Err(error) => error.to_string(),
    };
    Some(format!(
        "tools that write to their own folder as they start, such as Flutter, cannot run in the \
         sandbox: {} could not give them a folder of their own ({said}); bubblewrap \
         {NEEDED_FOR_CHANGING_TOOLS} or newer can",
        program.display()
    ))
}

impl Bubblewrap {
    pub fn at(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            shortfall: None,
        }
    }

    pub fn probed(program: impl Into<PathBuf>) -> Self {
        let program = program.into();
        let shortfall = overlays_refused(&program);
        Self { program, shortfall }
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn shortfall(&self) -> Option<&str> {
        self.shortfall.as_deref()
    }

    pub fn found() -> Result<Self, SandboxError> {
        Self::found_in(std::env::var_os("PATH").as_deref(), None)
    }

    pub fn found_in(
        path: Option<&std::ffi::OsStr>,
        packages: Option<&Path>,
    ) -> Result<Self, SandboxError> {
        let searched = path.map(std::env::split_paths).into_iter().flatten();
        let from_homebrew = packages.map(|folder| folder.join(PACKAGED));
        let system = SYSTEM_PROGRAM_FOLDERS.into_iter().map(PathBuf::from);
        searched
            .chain(from_homebrew)
            .chain(system)
            .map(|folder| folder.join("bwrap"))
            .find(|candidate| candidate.is_file())
            .map(Self::probed)
            .ok_or(SandboxError::Unsupported)
    }

    pub fn command(
        &self,
        policy: &SandboxPolicy,
        program: impl AsRef<Path>,
        arguments: &[OsString],
    ) -> Result<Command, SandboxError> {
        let wrapped = self.wrap(policy, program.as_ref(), arguments)?;
        let mut command = Command::new(wrapped.program);
        command.args(wrapped.arguments);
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
        let mut line = flags(policy, self.shortfall.is_none())?;
        line.push("--".into());
        line.push(program.into());
        line.extend(arguments.iter().cloned());
        Ok(Wrapped {
            program: self.program.clone(),
            arguments: line,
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

    fn puts_copies_in_place(&self) -> bool {
        true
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

fn in_system_folder(path: &Path) -> bool {
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    SYSTEM_FOLDERS
        .into_iter()
        .map(Path::new)
        .any(|folder| match folder.canonicalize() {
            Ok(folder) => real.starts_with(folder),
            Err(_) => false,
        })
}

fn bind(flags: &mut Vec<OsString>, how: &str, path: &Path) {
    flags.push(how.into());
    flags.push(path.into());
    flags.push(path.into());
}

fn flags(policy: &SandboxPolicy, overlays: bool) -> Result<Vec<OsString>, SandboxError> {
    let mut flags: Vec<OsString> = ["--die-with-parent", "--unshare-pid", "--unshare-ipc"]
        .into_iter()
        .map(OsString::from)
        .collect();
    for folder in SYSTEM_FOLDERS.into_iter().map(Path::new) {
        if let Ok(target) = std::fs::read_link(folder) {
            flags.push("--symlink".into());
            flags.push(target.into());
            flags.push(folder.into());
        } else if folder.exists() {
            bind(&mut flags, "--ro-bind", folder);
        }
    }
    for file in SYSTEM_FILES.into_iter().map(Path::new) {
        if file.exists() {
            bind(&mut flags, "--ro-bind", file);
        }
    }
    for argument in ["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"] {
        flags.push(argument.into());
    }
    for path in &policy.tools {
        require_absolute(Limit::Tools, path)?;
        if !in_system_folder(path) {
            bind(&mut flags, "--ro-bind", path);
        }
    }
    for path in &policy.changing_tools {
        require_absolute(Limit::Tools, path)?;
        if in_system_folder(path) {
            continue;
        }
        if overlays {
            flags.push("--overlay-src".into());
            flags.push(path.into());
            flags.push("--tmp-overlay".into());
            flags.push(path.into());
        } else {
            bind(&mut flags, "--ro-bind", path);
        }
    }
    for path in &policy.mirrors {
        require_absolute(Limit::Mirrors, path)?;
        bind(&mut flags, "--ro-bind", path);
    }
    for own in &policy.harness_login {
        require_absolute(Limit::HarnessLogin, &own.person)?;
        require_absolute(Limit::HarnessLogin, &own.copy)?;
        if own.copy.exists() {
            flags.push("--bind".into());
            flags.push(own.copy.clone().into());
            flags.push(own.person.clone().into());
        }
    }
    let inside_a_copy = |path: &PathBuf| {
        policy
            .harness_login
            .iter()
            .any(|own| path.starts_with(&own.person) && own.copy.exists())
    };
    for path in policy.tools.iter().filter(|path| inside_a_copy(path)) {
        if !in_system_folder(path) {
            bind(&mut flags, "--ro-bind", path);
        }
    }
    for path in &policy.build_output {
        require_absolute(Limit::BuildOutput, path)?;
        if !in_system_folder(path) {
            bind(&mut flags, "--bind", path);
        }
    }
    require_absolute(Limit::Workspace, &policy.workspace)?;
    bind(&mut flags, "--bind", &policy.workspace);
    flags.push("--chdir".into());
    flags.push(policy.workspace.clone().into());
    Ok(flags)
}
