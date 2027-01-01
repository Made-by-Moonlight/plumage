use std::env::{split_paths, vars_os};
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use plumage_client_app::{
    CommandAccess, Keyring, KeyringError, KeyringLogin, Limit, McpServer, OwnCopy,
    RELAY_SOCKET_VARIABLE, Sandbox, SandboxError, SandboxPolicy, Toolchain,
};
use tokio::process::Command;

use crate::logins::{Logins, PersonsLogin};
use crate::lookup::is_program;

const COMPILER_CACHE: &str = "SCCACHE_DIR";
const PATH: &str = "PATH";
const EVERY_PROGRAM_NEEDS: [&str; 34] = [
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
    "MISE_DATA_DIR",
    "MISE_CONFIG_DIR",
    "MISE_CACHE_DIR",
    "MISE_STATE_DIR",
    "MISE_TRUSTED_CONFIG_PATHS",
    "MISE_ENV",
    "MISE_RUSTUP_HOME",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "all_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
];
const FILE_URL: &str = "file://";
const LOCALE: &str = "LC_";
const CARGO_HOME: &str = "CARGO_HOME";
const CACHES: [(&str, &str); 2] = [(CARGO_HOME, "cargo"), ("PUB_CACHE", "pub")];
const MISE_CARGO_HOME: &str = "MISE_CARGO_HOME";
const PERSONS_CARGO: &str = ".cargo";
const CARGO_PROGRAMS: &str = "bin";
const OWN_COPIES: &str = "own";
const SWITCHED_ON: &str = "1";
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
    changing_tools: Vec<PathBuf>,
    caches: Option<PathBuf>,
    mirrors: Option<PathBuf>,
    keyring: Option<Arc<dyn Keyring>>,
    environment: Environment,
}

struct Owned {
    person: PathBuf,
    login: Vec<PathBuf>,
}

pub struct Prepared {
    pub command: Command,
    pub logins: Logins,
}

pub struct Launch<'a> {
    pub workspace: &'a Path,
    pub toolchain: &'a Toolchain,
    pub own_files: &'a [String],
    pub login_files: &'a [String],
    pub login_env: &'a [String],
    pub login_keyring: Option<&'a KeyringLogin>,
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

fn located_at(url: &str) -> Option<PathBuf> {
    let path = match url.strip_prefix(FILE_URL) {
        Some(encoded) => decoded(encoded)?,
        None => PathBuf::from(url),
    };
    let plain = path
        .components()
        .all(|part| !matches!(part, Component::ParentDir | Component::CurDir));
    (path.is_absolute() && plain).then_some(path)
}

fn decoded(encoded: &str) -> Option<PathBuf> {
    let mut bytes = Vec::new();
    let mut rest = encoded.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let high = char::from(rest.next()?).to_digit(16)?;
        let low = char::from(rest.next()?).to_digit(16)?;
        bytes.push(u8::try_from(high * 16 + low).unwrap_or_default());
    }
    Some(PathBuf::from(OsString::from_vec(bytes)))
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
            changing_tools: Vec::new(),
            caches: None,
            mirrors: None,
            keyring: None,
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
    pub fn with_changing_tools(mut self, folders: impl IntoIterator<Item = PathBuf>) -> Self {
        self.changing_tools.extend(folders);
        self
    }

    #[must_use]
    pub fn with_caches(mut self, folder: impl Into<PathBuf>) -> Self {
        self.caches = Some(folder.into());
        self
    }

    #[must_use]
    pub fn with_mirrors(mut self, folder: impl Into<PathBuf>) -> Self {
        self.mirrors = Some(folder.into());
        self
    }

    #[must_use]
    pub fn with_keyring(mut self, keyring: Arc<dyn Keyring>) -> Self {
        self.keyring = Some(keyring);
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

    fn absolute_variable(&self, name: &str) -> Option<PathBuf> {
        self.environment
            .value(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }

    fn persons_cargo(&self) -> Option<PathBuf> {
        self.caches.as_ref()?;
        let named = self
            .absolute_variable(MISE_CARGO_HOME)
            .or_else(|| self.absolute_variable(CARGO_HOME));
        Some(named.unwrap_or_else(|| self.home.join(PERSONS_CARGO)))
    }

    fn mirrors_of(&self, workspace: &Path) -> Vec<PathBuf> {
        let Some(root) = &self.mirrors else {
            return Vec::new();
        };
        let Ok(config) = fs::read_to_string(workspace.join(".git").join("config")) else {
            return Vec::new();
        };
        config
            .lines()
            .filter_map(|line| line.trim().strip_prefix("url"))
            .filter_map(|rest| rest.trim_start().strip_prefix('='))
            .filter_map(|value| located_at(value.trim().trim_matches('"')))
            .filter_map(|path| {
                let Ok(inside) = path.strip_prefix(root) else {
                    return None;
                };
                inside.components().next().map(|mirror| root.join(mirror))
            })
            .collect()
    }

    fn owned(&self, launch: &Launch<'_>) -> Vec<Owned> {
        let login_files: Vec<&Path> = launch.login_files.iter().map(Path::new).collect();
        let mut names_inside: Vec<PathBuf> = Vec::new();
        let mut owned: Vec<Owned> = launch
            .own_files
            .iter()
            .map(|own| {
                let login: Vec<PathBuf> = login_files
                    .iter()
                    .flat_map(|file| file.strip_prefix(own))
                    .map(Path::to_path_buf)
                    .collect();
                names_inside.extend(
                    login
                        .iter()
                        .filter(|name| !name.as_os_str().is_empty())
                        .cloned(),
                );
                Owned {
                    person: self.home.join(own),
                    login,
                }
            })
            .collect();
        for person in launch
            .login_env
            .iter()
            .filter_map(|name| self.absolute_variable(name))
        {
            if !owned.iter().any(|own| own.person == person) {
                owned.push(Owned {
                    person,
                    login: names_inside.clone(),
                });
            }
        }
        owned.retain(|own| own.person.exists());
        owned
    }

    fn own_copies(&self, launch: &Launch<'_>, scratch: &Path) -> Vec<(OwnCopy, Vec<PathBuf>)> {
        let copies = scratch.join(OWN_COPIES);
        self.owned(launch)
            .into_iter()
            .enumerate()
            .map(|(index, own)| {
                let copy = OwnCopy {
                    person: own.person,
                    copy: copies.join(index.to_string()),
                };
                (copy, own.login)
            })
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
            .chain(self.persons_cargo().map(|cargo| cargo.join(CARGO_PROGRAMS)))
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
        SandboxPolicy {
            workspace: launch.workspace.to_path_buf(),
            build_output: existing_and_absolute(build_output),
            harness_login: self
                .own_copies(launch, scratch)
                .into_iter()
                .map(|(copy, _)| copy)
                .collect(),
            tools: existing_and_absolute(tools),
            changing_tools: existing_and_absolute(self.changing_tools.iter().cloned()),
            mirrors: existing_and_absolute(self.mirrors_of(launch.workspace)),
        }
    }

    fn persons_login(&self, login: &KeyringLogin) -> PersonsLogin {
        let in_a_file = PersonsLogin::File(self.home.join(&login.file));
        let Some(keyring) = &self.keyring else {
            return in_a_file;
        };
        match keyring.secret(&login.entry) {
            Err(KeyringError::NoKeyring { .. }) => in_a_file,
            Ok(_)
            | Err(
                KeyringError::NoEntry(_) | KeyringError::Locked(_) | KeyringError::Refused { .. },
            ) => PersonsLogin::Keyring {
                keyring: Arc::clone(keyring),
                entry: login.entry.clone(),
            },
        }
    }

    fn kept_logins(&self, launch: &Launch<'_>, scratch: &Path) -> Vec<(PersonsLogin, PathBuf)> {
        let inside = |folder: &Path, name: &Path| {
            if name.as_os_str().is_empty() {
                return folder.to_path_buf();
            }
            folder.join(name)
        };
        let copies = self.own_copies(launch, scratch);
        let mut kept: Vec<(PersonsLogin, PathBuf)> = copies
            .iter()
            .flat_map(|(copy, login)| {
                login.iter().map(|name| {
                    let person = PersonsLogin::File(inside(&copy.person, name));
                    (person, inside(&copy.copy, name))
                })
            })
            .collect();
        if let Some(login) = launch.login_keyring {
            let file = self.home.join(&login.file);
            let copy = copies.iter().find_map(|(copy, _)| {
                let Ok(name) = file.strip_prefix(&copy.person) else {
                    return None;
                };
                (!name.as_os_str().is_empty()).then(|| copy.copy.join(name))
            });
            kept.extend(copy.map(|copy| (self.persons_login(login), copy)));
        }
        kept
    }

    fn cargo_cache(&self) -> Option<(PathBuf, PathBuf)> {
        let persons = self.persons_cargo()?.join(CARGO_PROGRAMS);
        let cache = self
            .cache_variables()
            .into_iter()
            .find(|(name, _)| *name == CARGO_HOME)?
            .1;
        Some((cache, persons))
    }

    fn link_persons_cargo_programs(&self) {
        let Some((cache, persons)) = self.cargo_cache() else {
            return;
        };
        let programs = cache.join(CARGO_PROGRAMS);
        let linked = fs::read_link(&programs);
        if linked.as_ref().is_ok_and(|target| *target == persons) {
            return;
        }
        if linked.is_ok() {
            drop(fs::remove_file(&programs));
        }
        drop(std::os::unix::fs::symlink(&persons, &programs));
    }

    fn logins(
        &self,
        launch: &Launch<'_>,
        scratch: &Path,
        policy: &SandboxPolicy,
    ) -> io::Result<Logins> {
        if !self.sandbox.puts_copies_in_place() {
            return Ok(Logins::default());
        }
        Logins::prepare(&policy.harness_login, self.kept_logins(launch, scratch))
    }

    fn file_switch<'a>(&self, launch: &Launch<'a>) -> Option<(&'a str, &'static str)> {
        let login = launch.login_keyring?;
        self.sandbox
            .puts_copies_in_place()
            .then_some((login.file_switch.as_str(), SWITCHED_ON))
    }

    pub fn command(&self, launch: &Launch<'_>, scratch: &Path) -> Result<Prepared, SandboxError> {
        let caches = self.cache_variables();
        for (_, folder) in &caches {
            drop(fs::create_dir_all(folder));
        }
        self.link_persons_cargo_programs();
        let policy = self.policy(launch, scratch);
        let logins = self.logins(launch, scratch, &policy).map_err(|error| {
            SandboxError::LimitNotApplied {
                limit: Limit::HarnessLogin,
                reason: format!("the session's own copy of its login could not be made: {error}"),
            }
        })?;
        let wrapped = self
            .sandbox
            .wrap(&policy, launch.program, launch.arguments)?;
        let mut command = Command::new(wrapped.program);
        command
            .args(wrapped.arguments)
            .current_dir(launch.workspace)
            .env_clear()
            .envs(self.environment.passed(launch.login_env))
            .envs(caches)
            .envs(
                self.cargo_cache()
                    .map(|(cache, _)| (MISE_CARGO_HOME, cache)),
            )
            .envs(self.file_switch(launch));
        Ok(Prepared { command, logins })
    }

    pub fn check(&self, workspace: &Path) -> Result<(), SandboxError> {
        let toolchain = Toolchain::default();
        let launch = Launch {
            workspace,
            toolchain: &toolchain,
            own_files: &[],
            login_files: &[],
            login_env: &[],
            login_keyring: None,
            mcp_servers: &[],
            command: None,
            program: Path::new("/usr/bin/env"),
            arguments: &[],
        };
        self.sandbox.confine(&self.policy(&launch, workspace))
    }
}
