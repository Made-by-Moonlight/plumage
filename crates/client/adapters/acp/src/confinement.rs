use std::env::{split_paths, vars_os};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use plumage_client_app::{
    CommandAccess, McpServer, RELAY_SOCKET_VARIABLE, Sandbox, SandboxError, SandboxPolicy,
    Toolchain,
};
use tokio::process::Command;

use crate::lookup::is_program;

const COMPILER_CACHE: &str = "SCCACHE_DIR";
const PATH: &str = "PATH";
const EVERY_PROGRAM_NEEDS: [&str; 27] = [
    PATH,
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TERM",
    "COLORTERM",
    "TZ",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_STATE_HOME",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "all_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
];
const LOCALE: &str = "LC_";
const CACHES: [(&str, &str); 2] = [("CARGO_HOME", "cargo"), ("PUB_CACHE", "pub")];
const HOMEBREW_MARKS: [&str; 2] = ["Cellar", "opt"];
const HOMEBREW_PROGRAMS: [&str; 10] = [
    "bin",
    "sbin",
    "Cellar",
    "Caskroom",
    "opt",
    "lib",
    "libexec",
    "share",
    "etc",
    "Frameworks",
];

#[derive(Clone, Default)]
struct Environment(Vec<(OsString, OsString)>);

impl fmt::Debug for Environment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_list()
            .entries(self.0.iter().map(|(name, _)| name))
            .finish()
    }
}

impl Environment {
    fn value(&self, wanted: &str) -> Option<&OsStr> {
        self.0
            .iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value.as_os_str())
    }

    fn passed<'a>(
        &'a self,
        login_env: &'a [String],
    ) -> impl Iterator<Item = (&'a OsString, &'a OsString)> {
        self.0
            .iter()
            .filter(move |(name, _)| {
                let name = name.to_string_lossy();
                EVERY_PROGRAM_NEEDS.contains(&name.as_ref())
                    || name.starts_with(LOCALE)
                    || login_env.iter().any(|login| *login == name)
            })
            .map(|(name, value)| (name, value))
    }
}

#[derive(Debug, Clone)]
pub struct Confinement {
    sandbox: Arc<dyn Sandbox>,
    home: PathBuf,
    build_output: Vec<PathBuf>,
    tools: Vec<PathBuf>,
    caches: Option<PathBuf>,
    environment: Environment,
}

pub struct Launch<'a> {
    pub workspace: &'a Path,
    pub toolchain: &'a Toolchain,
    pub login_files: &'a [String],
    pub login_env: &'a [String],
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

fn homebrew_prefix(path: &Path) -> Option<&Path> {
    path.ancestors()
        .find(|folder| HOMEBREW_MARKS.iter().all(|mark| folder.join(mark).is_dir()))
}

fn with_what_it_leads_to(path: PathBuf) -> Vec<PathBuf> {
    let real = path.canonicalize().into_iter();
    let mut reached: Vec<PathBuf> = std::iter::once(path).chain(real).collect();
    let prefixes: Vec<PathBuf> = reached
        .iter()
        .filter_map(|path| homebrew_prefix(path))
        .map(Path::to_path_buf)
        .collect();
    for prefix in prefixes {
        reached.extend(HOMEBREW_PROGRAMS.map(|folder| prefix.join(folder)));
    }
    reached
}

fn folder_of(target: PathBuf) -> Option<PathBuf> {
    if target.is_dir() {
        return Some(target);
    }
    target.parent().map(Path::to_path_buf)
}

fn links_out_of(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_symlink()))
        .filter_map(|entry| entry.path().canonicalize().into_iter().next())
        .filter(|target| !target.starts_with(folder))
        .filter_map(folder_of)
        .collect()
}

fn located(program: &Path, path: &OsStr) -> Option<PathBuf> {
    if program.is_absolute() {
        return Some(program.to_path_buf());
    }
    if program.components().count() != 1 {
        return None;
    }
    split_paths(path)
        .map(|folder| folder.join(program))
        .find(|candidate| is_program(candidate))
}

fn program_folders(program: &Path) -> Vec<PathBuf> {
    let Some(own) = program
        .canonicalize()
        .into_iter()
        .find_map(|real| real.parent().map(Path::to_path_buf))
    else {
        return Vec::new();
    };
    let mut folders = links_out_of(&own);
    folders.insert(0, own);
    folders
}

fn command_folders(command: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = command
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    folders.extend(program_folders(command));
    folders
}

impl Confinement {
    pub fn new(sandbox: Arc<dyn Sandbox>, home: impl Into<PathBuf>) -> Self {
        Self {
            sandbox,
            home: home.into(),
            build_output: Vec::new(),
            tools: Vec::new(),
            caches: None,
            environment: Environment(vars_os().collect()),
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

    #[must_use]
    pub fn with_caches(mut self, folder: impl Into<PathBuf>) -> Self {
        self.caches = Some(folder.into());
        self
    }

    #[must_use]
    pub fn with_environment(
        mut self,
        variables: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Self {
        self.environment = Environment(variables.into_iter().collect());
        self
    }

    fn cache_variables(&self) -> Vec<(&'static str, PathBuf)> {
        let Some(caches) = &self.caches else {
            return Vec::new();
        };
        CACHES
            .iter()
            .map(|(name, folder)| (*name, caches.join(folder)))
            .collect()
    }

    pub fn policy(&self, launch: &Launch<'_>, scratch: &Path) -> SandboxPolicy {
        let servers = launch.mcp_servers;
        let inherited = self.environment.value(PATH).unwrap_or_default();
        let searched = launch.toolchain.path_before(inherited);
        let own_folders = located(launch.program, &searched)
            .map(|program| program_folders(&program))
            .unwrap_or_default();
        let tools = launch
            .toolchain
            .folders()
            .iter()
            .cloned()
            .chain(split_paths(inherited))
            .chain(own_folders)
            .chain(self.tools.iter().cloned())
            .chain(launch.command.map(|access| access.command.folder.clone()))
            .chain(
                servers
                    .iter()
                    .flat_map(|server| command_folders(Path::new(&server.command))),
            )
            .flat_map(with_what_it_leads_to);
        let from_toolchain = launch
            .toolchain
            .variables()
            .iter()
            .filter(|variable| variable.name == COMPILER_CACHE)
            .map(|variable| PathBuf::from(&variable.value));
        let relay_sockets = servers
            .iter()
            .flat_map(|server| server.env.iter())
            .filter(|variable| variable.name == RELAY_SOCKET_VARIABLE)
            .map(|variable| PathBuf::from(&variable.value));
        let build_output = self
            .build_output
            .iter()
            .cloned()
            .chain(from_toolchain)
            .chain(self.cache_variables().into_iter().map(|(_, folder)| folder))
            .chain(relay_sockets)
            .chain(launch.command.map(|access| access.command.socket.clone()))
            .chain([scratch.to_path_buf()]);
        let login_values = launch
            .login_env
            .iter()
            .filter_map(|name| self.environment.value(name))
            .map(PathBuf::from);
        let harness_login = launch
            .login_files
            .iter()
            .map(|file| self.home.join(file))
            .chain(login_values);
        SandboxPolicy {
            workspace: launch.workspace.to_path_buf(),
            build_output: existing_and_absolute(build_output),
            harness_login: existing_and_absolute(harness_login),
            tools: existing_and_absolute(tools),
        }
    }

    pub fn command(&self, launch: &Launch<'_>, scratch: &Path) -> Result<Command, SandboxError> {
        let caches = self.cache_variables();
        for (_, folder) in &caches {
            drop(fs::create_dir_all(folder));
        }
        let policy = self.policy(launch, scratch);
        let wrapped = self
            .sandbox
            .wrap(&policy, launch.program, launch.arguments)?;
        let mut command = Command::new(wrapped.program);
        command
            .args(wrapped.arguments)
            .current_dir(launch.workspace)
            .env_clear()
            .envs(self.environment.passed(launch.login_env))
            .envs(caches);
        Ok(command)
    }

    pub fn check(&self, workspace: &Path) -> Result<(), SandboxError> {
        let toolchain = Toolchain::default();
        let launch = Launch {
            workspace,
            toolchain: &toolchain,
            login_files: &[],
            login_env: &[],
            mcp_servers: &[],
            command: None,
            program: Path::new("/usr/bin/env"),
            arguments: &[],
        };
        self.sandbox.confine(&self.policy(&launch, workspace))
    }
}
