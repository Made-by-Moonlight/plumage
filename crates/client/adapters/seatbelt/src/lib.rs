use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumage_client_app::{Limit, Sandbox, SandboxError, SandboxPolicy, Wrapped};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
const SYSTEM_READABLE: [&str; 11] = [
    "/usr",
    "/bin",
    "/sbin",
    "/System",
    "/Library",
    "/private/etc",
    "/private/var/db",
    "/dev",
    "/etc",
    "/var/db",
    "/private/var/select",
];
const DEVICES_WRITABLE: [&str; 4] = ["/dev/null", "/dev/zero", "/dev/tty", "/dev/dtracehelper"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seatbelt {
    program: PathBuf,
}

impl Seatbelt {
    pub fn at(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    pub fn found() -> Result<Self, SandboxError> {
        if cfg!(target_os = "macos") && Path::new(SANDBOX_EXEC).is_file() {
            return Ok(Self::at(SANDBOX_EXEC));
        }
        Err(SandboxError::Unsupported)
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
        command.current_dir(&policy.workspace);
        Ok(command)
    }
}

impl Sandbox for Seatbelt {
    fn wrap(
        &self,
        policy: &SandboxPolicy,
        program: &Path,
        arguments: &[OsString],
    ) -> Result<Wrapped, SandboxError> {
        let mut line: Vec<OsString> = vec!["-p".into(), profile(policy)?.into(), program.into()];
        line.extend(arguments.iter().cloned());
        Ok(Wrapped {
            program: self.program.clone(),
            arguments: line,
        })
    }

    fn confine(&self, policy: &SandboxPolicy) -> Result<(), SandboxError> {
        let mut probe = self.command(policy, "/usr/bin/true", &[])?;
        let output = probe
            .output()
            .map_err(|error| SandboxError::LimitNotApplied {
                limit: Limit::Workspace,
                reason: format!("sandbox-exec could not start: {error}"),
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
        false
    }
}

fn resolved(limit: Limit, path: &Path) -> Result<String, SandboxError> {
    if !path.is_absolute() {
        return Err(SandboxError::LimitNotApplied {
            limit,
            reason: format!("{} is not an absolute path", path.display()),
        });
    }
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let text = real.to_string_lossy();
    if text.contains('"') || text.contains('\\') {
        return Err(SandboxError::LimitNotApplied {
            limit,
            reason: format!("{} has a quote or backslash in it", path.display()),
        });
    }
    Ok(text.into_owned())
}

fn subpaths(paths: impl IntoIterator<Item = String>) -> String {
    paths
        .into_iter()
        .map(|path| format!("(subpath \"{path}\")"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn profile(policy: &SandboxPolicy) -> Result<String, SandboxError> {
    let mut readable: Vec<String> = SYSTEM_READABLE.map(String::from).to_vec();
    let mut writable = vec![resolved(Limit::Workspace, &policy.workspace)?];
    for path in policy
        .tools
        .iter()
        .chain(&policy.changing_tools)
        .chain(&policy.mirrors)
    {
        readable.push(resolved(Limit::Mirrors, path)?);
    }
    for own in &policy.harness_login {
        writable.push(resolved(Limit::HarnessLogin, &own.person)?);
    }
    for path in &policy.build_output {
        writable.push(resolved(Limit::BuildOutput, path)?);
    }
    readable.extend(writable.iter().cloned());
    let devices = DEVICES_WRITABLE
        .map(|device| format!("(literal \"{device}\")"))
        .join(" ");
    Ok(format!(
        "(version 1)\n\
         (allow default)\n\
         (deny file-read-data)\n\
         (allow file-read-data {readable})\n\
         (deny file-write*)\n\
         (allow file-write* {writable} {devices})\n",
        readable = subpaths(readable),
        writable = subpaths(writable),
    ))
}

#[cfg(test)]
mod tests {
    use plumage_client_app::Sandbox;

    use super::{SANDBOX_EXEC, Seatbelt};

    #[test]
    fn the_session_works_in_the_persons_own_folders_so_no_login_is_copied() {
        assert!(!Seatbelt::at(SANDBOX_EXEC).puts_copies_in_place());
    }
}
