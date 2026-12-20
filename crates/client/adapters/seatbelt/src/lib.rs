use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumage_client_app::{Limit, Sandbox, SandboxError, SandboxPolicy};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seatbelt {
    program: PathBuf,
}

impl Seatbelt {
    pub fn at(program: impl Into<PathBuf>) -> Self {
        Self { program: program.into() }
    }

    pub fn found() -> Result<Self, SandboxError> {
        if !cfg!(target_os = "macos") {
            return Err(SandboxError::Unsupported);
        }
        Ok(Self::at("/usr/bin/sandbox-exec"))
    }

    pub fn command(&self, policy: &SandboxPolicy, program: impl AsRef<Path>, arguments: &[OsString]) -> Result<Command, SandboxError> {
        let profile = profile(policy)?;
        let mut command = Command::new(&self.program);
        command.arg("-p").arg(profile).arg(program.as_ref()).args(arguments);
        Ok(command)
    }
}

impl Sandbox for Seatbelt {
    fn confine(&self, policy: &SandboxPolicy) -> Result<(), SandboxError> {
        let mut probe = self.command(policy, "/usr/bin/true", &[])?;
        let output = probe.output().map_err(|error| SandboxError::LimitNotApplied {
            limit: Limit::Workspace, reason: format!("sandbox-exec could not start: {error}"),
        })?;
        if output.status.success() { return Ok(()); }
        Err(SandboxError::LimitNotApplied { limit: Limit::Workspace, reason: String::from_utf8_lossy(&output.stderr).trim().to_owned() })
    }
}

fn profile(policy: &SandboxPolicy) -> Result<String, SandboxError> {
    let mut writable = Vec::new();
    for (limit, paths) in [(Limit::Workspace, std::slice::from_ref(&policy.workspace)), (Limit::BuildOutput, &policy.build_output), (Limit::HarnessLogin, &policy.harness_login)] {
        for path in paths {
            if !path.is_absolute() { return Err(SandboxError::LimitNotApplied { limit, reason: format!("{} is not an absolute path", path.display()) }); }
            writable.push(format!("(subpath \"{}\"))", path.display()));
        }
    }
    let mut readonly = Vec::new();
    for path in &policy.tools {
        if !path.is_absolute() { return Err(SandboxError::LimitNotApplied { limit: Limit::Tools, reason: format!("{} is not an absolute path", path.display()) }); }
        readonly.push(format!("(subpath \"{}\")", path.display()));
    }
    Ok(format!("(version 1)(allow default)(deny file-write*)(allow file-write* (require-all (literal \"/dev/null\") (literal \"/dev/null\")))(allow file-write* (require-any {}))(deny file-read* (require-any (subpath \"$HOME/.ssh\") (subpath \"$HOME/.aws\")))(allow file-read*)(allow network*)", writable.join(" ")))
}
