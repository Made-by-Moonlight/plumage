use std::env::{split_paths, var_os};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use plumage_client_app::{
    CommandAccess, McpServer, Sandbox, SandboxError, SandboxPolicy, Toolchain,
};
use tokio::process::Command;

const COMPILER_CACHE: &str = "SCCACHE_DIR";

#[derive(Debug, Clone)]
pub struct Confinement {
    sandbox: Arc<dyn Sandbox>,
    home: PathBuf,
    build_output: Vec<PathBuf>,
    tools: Vec<PathBuf>,
}

pub struct Launch<'a> {
    pub workspace: &'a Path,
    pub toolchain: &'a Toolchain,
    pub login_files: &'a [String],
    pub mcp_servers: &'a [McpServer],
    pub command: Option<&'a CommandAccess>,
    pub program: &'a Path,
    pub arguments: &'a [OsString],
}

fn existing_and_absolute(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut kept: Vec<PathBuf> = Vec::new();
    for path in paths {
        if path.is_absolute() && path.exists() && !kept.contains(&path) {
            kept.push(path);
        }
    }
    kept
}

impl Confinement {
    pub fn new(sandbox: Arc<dyn Sandbox>, home: impl Into<PathBuf>) -> Self {
        Self {
            sandbox,
            home: home.into(),
            build_output: Vec::new(),
            tools: Vec::new(),
        }
    }

    #[must_use]
    pub fn with_build_output(mut self, folders: impl IntoIterator<Item = PathBuf>) -> Self {
        self.build_output.extend(folders);
        self
    }

    #[must_use]
    pub fn with_tools(mut self, folders: impl IntoIterator<Item = PathBuf>) -> Self {
        self.tools.extend(folders);
        self
    }

    pub fn policy(&self, launch: &Launch<'_>, scratch: &Path) -> SandboxPolicy {
        let servers = launch.mcp_servers;
        let inherited = var_os("PATH").unwrap_or_default();
        let on_path = split_paths(&inherited);
        let own_folder = match launch.program.canonicalize() {
            Ok(program) => program.parent().map(Path::to_path_buf),
            Err(_) => None,
        };
        let tools = launch
            .toolchain
            .folders()
            .iter()
            .cloned()
            .chain(on_path)
            .chain(own_folder)
            .chain(self.tools.iter().cloned())
            .chain(launch.command.map(|access| access.command.folder.clone()))
            .chain(servers.iter().filter_map(|server| {
                let command = PathBuf::from(&server.command);
                command.parent().map(Path::to_path_buf)
            }));
        let from_toolchain = launch
            .toolchain
            .variables()
            .iter()
            .filter(|variable| variable.name == COMPILER_CACHE)
            .map(|variable| PathBuf::from(&variable.value));
        let build_output = self
            .build_output
            .iter()
            .cloned()
            .chain(from_toolchain)
            .chain(servers.iter().flat_map(|server| {
                server
                    .env
                    .iter()
                    .map(|variable| PathBuf::from(&variable.value))
            }))
            .chain(launch.command.map(|access| access.command.home.clone()))
            .chain([scratch.to_path_buf()]);
        SandboxPolicy {
            workspace: launch.workspace.to_path_buf(),
            build_output: existing_and_absolute(build_output),
            harness_login: existing_and_absolute(
                launch.login_files.iter().map(|file| self.home.join(file)),
            ),
            tools: existing_and_absolute(tools),
        }
    }

    pub fn command(&self, launch: &Launch<'_>, scratch: &Path) -> Result<Command, SandboxError> {
        let policy = self.policy(launch, scratch);
        let wrapped = self
            .sandbox
            .wrap(&policy, launch.program, launch.arguments)?;
        let mut command = Command::new(wrapped.program);
        command
            .args(wrapped.arguments)
            .current_dir(launch.workspace);
        Ok(command)
    }

    pub fn check(&self, workspace: &Path) -> Result<(), SandboxError> {
        let toolchain = Toolchain::default();
        let launch = Launch {
            workspace,
            toolchain: &toolchain,
            login_files: &[],
            mcp_servers: &[],
            command: None,
            program: Path::new("/usr/bin/env"),
            arguments: &[],
        };
        self.sandbox.confine(&self.policy(&launch, workspace))
    }
}
