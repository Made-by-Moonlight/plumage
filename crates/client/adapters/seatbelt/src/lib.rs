use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use plumage_client_app::{Limit, Sandbox, SandboxError, SandboxPolicy};

const SYSTEM_FOLDERS: [&str; 6] = [
    "/usr",
    "/bin",
    "/sbin",
    "/System",
    "/Library",
    "/private/etc",
];
const SYSTEM_WRITABLE: [&str; 2] = ["/dev/null", "/dev/tty"];
const SYSTEM_READABLE: [&str; 3] = ["/dev/urandom", "/dev/random", "/dev/zero"];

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
        let program = Path::new("/usr/bin/sandbox-exec");
        if program.is_file() {
            return Ok(Self::at(program));
        }
        Err(SandboxError::Unsupported)
    }

    pub fn command(
        &self,
        policy: &SandboxPolicy,
        program: impl AsRef<Path>,
        arguments: &[OsString],
    ) -> Result<Command, SandboxError> {
        let mut command = Command::new(&self.program);
        command.arg("-p").arg(profile(policy)?);
        command.arg(program.as_ref()).args(arguments);
        command.current_dir(&policy.workspace);
        Ok(command)
    }
}

impl Sandbox for Seatbelt {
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
}

fn resolved(limit: Limit, path: &Path) -> Result<String, SandboxError> {
    if !path.is_absolute() {
        return Err(SandboxError::LimitNotApplied {
            limit,
            reason: format!("{} is not an absolute path", path.display()),
        });
    }
    let real = path
        .canonicalize()
        .map_err(|error| SandboxError::LimitNotApplied {
            limit,
            reason: format!("{} cannot be resolved: {error}", path.display()),
        })?;
    let text = real.to_string_lossy();
    if text.contains('"') || text.contains('\\') {
        return Err(SandboxError::LimitNotApplied {
            limit,
            reason: format!("{} has a character the profile cannot hold", real.display()),
        });
    }
    Ok(text.into_owned())
}

fn allow(rules: &mut String, operation: &str, filter: &str, path: &str) {
    rules.push_str("(allow ");
    rules.push_str(operation);
    rules.push_str(" (");
    rules.push_str(filter);
    rules.push_str(" \"");
    rules.push_str(path);
    rules.push_str("\"))\n");
}

fn profile(policy: &SandboxPolicy) -> Result<String, SandboxError> {
    let mut rules = String::from(
        "(version 1)\n(deny default)\n\
         (allow process-exec)\n(allow process-fork)\n(allow signal (target self))\n\
         (allow sysctl-read)\n(allow mach-lookup)\n(allow ipc-posix-shm)\n\
         (allow network*)\n(allow file-read-metadata)\n",
    );
    for folder in SYSTEM_FOLDERS {
        allow(&mut rules, "file-read*", "subpath", folder);
    }
    for file in SYSTEM_READABLE {
        allow(&mut rules, "file-read*", "literal", file);
    }
    for file in SYSTEM_WRITABLE {
        allow(&mut rules, "file-read* file-write*", "literal", file);
    }
    let groups = [
        (Limit::Tools, "file-read*", &policy.tools),
        (
            Limit::HarnessLogin,
            "file-read* file-write*",
            &policy.harness_login,
        ),
        (
            Limit::BuildOutput,
            "file-read* file-write*",
            &policy.build_output,
        ),
    ];
    for (limit, operation, paths) in groups {
        for path in paths {
            allow(&mut rules, operation, "subpath", &resolved(limit, path)?);
        }
    }
    let workspace = resolved(Limit::Workspace, &policy.workspace)?;
    allow(&mut rules, "file-read* file-write*", "subpath", &workspace);
    Ok(rules)
}
