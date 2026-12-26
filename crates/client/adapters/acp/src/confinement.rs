use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use plumage_client_app::{Sandbox, SandboxError, SandboxPolicy, Toolchain};
use tokio::process::Command;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reach {
    pub tools: Vec<PathBuf>,
    pub harness_login: Vec<PathBuf>,
    pub build_output: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Confinement {
    sandbox: Arc<dyn Sandbox>,
    reach: Reach,
}

impl Confinement {
    pub fn new(sandbox: Arc<dyn Sandbox>, reach: Reach) -> Self {
        Self { sandbox, reach }
    }

    fn policy(&self, workspace: &Path, toolchain: &Toolchain, scratch: &Path) -> SandboxPolicy {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let path = toolchain.path_before(&inherited);
        let on_path = std::env::split_paths(&path);
        let existing = |paths: Vec<PathBuf>| -> Vec<PathBuf> {
            let mut kept: Vec<PathBuf> = Vec::new();
            for path in paths {
                if let Ok(real) = path.canonicalize()
                    && !kept.contains(&real)
                {
                    kept.push(real);
                }
            }
            kept
        };
        SandboxPolicy {
            workspace: workspace
                .canonicalize()
                .unwrap_or_else(|_| workspace.to_path_buf()),
            build_output: existing(
                [scratch.to_path_buf()]
                    .into_iter()
                    .chain(self.reach.build_output.iter().cloned())
                    .collect(),
            ),
            harness_login: existing(self.reach.harness_login.clone()),
            tools: existing(
                self.reach
                    .tools
                    .iter()
                    .cloned()
                    .chain(toolchain.folders().iter().cloned())
                    .chain(on_path)
                    .collect(),
            ),
        }
    }
}

pub fn command_for(
    confinement: Option<&Confinement>,
    program: &Path,
    arguments: &[OsString],
    workspace: &Path,
    toolchain: &Toolchain,
    scratch: &Path,
) -> Result<Command, SandboxError> {
    let mut command = match confinement {
        None => {
            let mut command = Command::new(program);
            command.args(arguments);
            command
        }
        Some(confinement) => {
            let policy = confinement.policy(workspace, toolchain, scratch);
            let wrapped = confinement.sandbox.wrap(&policy, program, arguments)?;
            let mut command = Command::new(wrapped.program);
            command.args(wrapped.arguments);
            command
        }
    };
    command.current_dir(workspace);
    Ok(command)
}
