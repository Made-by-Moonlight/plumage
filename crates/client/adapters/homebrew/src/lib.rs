mod board;
mod offered;
mod outdated;

use std::ffi::{OsStr, OsString};
use std::fs;
use std::future::{Future, ready};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Output;

use plumage_client_app::{Packages, PackagesError, Release};
use plumage_kernel::Fault;
use tokio::process::Command;

pub const PACKAGES: [&str; 6] = [
    "plumage-server",
    "plumage",
    "plumage-tray",
    "plumage-desktop",
    "plumage-claude",
    "plumage-codex",
];

const PROGRAMS: [(&str, &str); 5] = [
    ("plumage", "plumage"),
    ("plumage", "plumage-roost"),
    ("plumage", "plumage-relay"),
    ("plumage-server", "plumage-server"),
    ("plumage-tray", "plumage-tray"),
];

const QUIET: [(&str, &str); 5] = [
    ("HOMEBREW_NO_AUTO_UPDATE", "1"),
    ("HOMEBREW_NO_INSTALL_CLEANUP", "1"),
    ("HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK", "1"),
    ("HOMEBREW_NO_ENV_HINTS", "1"),
    ("HOMEBREW_NO_ANALYTICS", "1"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Homebrew {
    prefix: PathBuf,
    brew: PathBuf,
    home: Option<PathBuf>,
    config_home: Option<OsString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kegs(Vec<(String, PathBuf)>);

fn unavailable(error: io::Error) -> PackagesError {
    PackagesError::Unavailable(Fault::new(error))
}

fn refusal(output: &Output) -> PackagesError {
    let said = String::from_utf8_lossy(&output.stderr);
    let mut lines = said.lines().map(str::trim).filter(|line| !line.is_empty());
    let error = lines.clone().find(|line| line.starts_with("Error:"));
    let words = error.or_else(|| lines.next_back()).map_or_else(
        || format!("brew ended with {}", output.status),
        ToOwned::to_owned,
    );
    PackagesError::Refused(words)
}

fn without_revision(version: &str) -> &str {
    version
        .split_once('_')
        .map_or(version, |(version, _)| version)
}

impl Homebrew {
    pub fn of_running_program() -> Option<Self> {
        match std::env::current_exe() {
            Ok(program) => Self::of_program(&program),
            Err(_unknown) => None,
        }
    }

    pub fn of_program(program: &Path) -> Option<Self> {
        let program = match fs::canonicalize(program) {
            Ok(program) => program,
            Err(_not_there) => return None,
        };
        let cellar = program
            .ancestors()
            .find(|folder| folder.ends_with("Cellar"))?;
        let prefix = cellar.parent()?.to_owned();
        let brew = prefix.join("bin/brew");
        brew.is_file().then(|| Self {
            prefix,
            brew,
            home: std::env::var_os("HOME").map(PathBuf::from),
            config_home: std::env::var_os("XDG_CONFIG_HOME"),
        })
    }

    #[must_use]
    pub fn in_environment(self, home: Option<PathBuf>, config_home: Option<OsString>) -> Self {
        Self {
            home,
            config_home,
            ..self
        }
    }

    fn config_folder(&self) -> Option<OsString> {
        if self.config_home.is_some() {
            return self.config_home.clone();
        }
        let home = self.home.as_ref()?;
        let trusted_here = home.join(".config/homebrew/trust.json").is_file();
        let read_instead = home.join(".homebrew/trust.json").is_file();
        (trusted_here && !read_instead).then(|| home.join(".config").into_os_string())
    }

    pub fn command(&self, package: &str, program: &str) -> PathBuf {
        self.opt(package).join("bin").join(program)
    }

    fn opt(&self, package: &str) -> PathBuf {
        self.prefix.join("opt").join(package)
    }

    fn keg(&self, package: &str) -> io::Result<PathBuf> {
        fs::canonicalize(self.opt(package))
    }

    fn version_of(&self, package: &str) -> Option<String> {
        self.keg(package).into_iter().find_map(|keg| {
            let name = keg.file_name()?.to_str()?;
            Some(without_revision(name).to_owned())
        })
    }

    fn installed(&self) -> Vec<&'static str> {
        let packages = PACKAGES.into_iter();
        packages
            .filter(|package| self.opt(package).is_dir())
            .collect()
    }

    async fn brew<I, S>(&self, arguments: I) -> Result<Output, PackagesError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = Command::new(&self.brew);
        match self.config_folder() {
            Some(folder) => command.env("XDG_CONFIG_HOME", folder),
            None => command.env_remove("XDG_CONFIG_HOME"),
        };
        command
            .args(arguments)
            .envs(QUIET)
            .kill_on_drop(true)
            .output()
            .await
            .map_err(unavailable)
    }

    async fn update_taps(&self) -> Result<(), PackagesError> {
        let updated = self.brew(["update", "--quiet"]).await?;
        if updated.status.success() {
            Ok(())
        } else {
            Err(refusal(&updated))
        }
    }

    async fn brew_for(&self, order: &[&str], package: &str) -> Result<(), PackagesError> {
        let output = self.brew(order.iter().chain([&package])).await?;
        if output.status.success() {
            Ok(())
        } else {
            Err(refusal(&output))
        }
    }

    async fn runs(&self, package: &str, program: &str) -> Result<(), PackagesError> {
        let does_not_run = |why: String| PackagesError::DoesNotRun {
            program: program.to_owned(),
            why,
        };
        let version = self.version_of(package);
        let version = version.ok_or_else(|| does_not_run("it is not installed".to_owned()))?;
        let output = Command::new(self.command(package, program))
            .arg("--version")
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|error| does_not_run(error.to_string()))?;
        let said = String::from_utf8_lossy(&output.stdout);
        let expected = format!("{program} {version}");
        if output.status.success() && said.trim() == expected {
            Ok(())
        } else if output.status.success() {
            Err(does_not_run(format!("it says it is {:?}", said.trim())))
        } else {
            let PackagesError::Refused(why) = refusal(&output) else {
                return Err(does_not_run(format!("it ended with {}", output.status)));
            };
            Err(does_not_run(why))
        }
    }

    async fn put_back(&self, package: &str, keg: &Path) -> Result<(), PackagesError> {
        let now = self.keg(package);
        if now.as_ref().is_ok_and(|now| now == keg) {
            return Ok(());
        }
        self.brew_for(&["unlink"], package).await?;
        if let Ok(newer) = now
            && newer.parent() == keg.parent()
        {
            fs::remove_dir_all(&newer).map_err(unavailable)?;
        }
        self.brew_for(&["link", "--overwrite"], package).await?;
        match self.keg(package) {
            Ok(now) if now == keg => Ok(()),
            Ok(_) | Err(_) => Err(PackagesError::Refused(format!(
                "{package} does not use {} again",
                keg.display()
            ))),
        }
    }
}

impl Packages for Homebrew {
    type Before = Kegs;

    async fn newer(&self) -> Result<Option<Release>, PackagesError> {
        self.update_taps().await?;
        let installed = self.installed();
        if installed.is_empty() {
            return Ok(None);
        }
        let order = ["outdated", "--formula", "--json=v2"];
        let output = self.brew(order.iter().chain(&installed)).await?;
        match outdated::read(&output.stdout) {
            Ok(found) => Ok(outdated::release(&found)),
            Err(_not_json) => Err(refusal(&output)),
        }
    }

    async fn offered(&self) -> Result<Option<String>, PackagesError> {
        self.update_taps().await?;
        let installed = self.installed();
        if installed.is_empty() {
            return Ok(None);
        }
        let order = ["info", "--json=v2"];
        let output = self.brew(order.iter().chain(&installed)).await?;
        match offered::read(&output.stdout) {
            Ok(info) => Ok(offered::version(&info)),
            Err(_not_json) => Err(refusal(&output)),
        }
    }

    fn before(&self) -> impl Future<Output = Result<Kegs, PackagesError>> {
        let installed = self.installed().into_iter();
        let kegs = installed.flat_map(|package| {
            let keg = self.keg(package);
            keg.map(|keg| (package.to_owned(), keg))
        });
        ready(Ok(Kegs(kegs.collect())))
    }

    async fn install(&self, release: &Release) -> Result<(), PackagesError> {
        let installed = self.installed();
        let order = ["upgrade", "--formula"];
        let output = self.brew(order.iter().chain(&installed)).await?;
        if !output.status.success() {
            return Err(refusal(&output));
        }
        let wanted = without_revision(&release.version);
        for (package, program) in PROGRAMS {
            if installed.contains(&package) {
                self.runs(package, program).await?;
            }
        }
        let behind = installed.iter().find(|package| {
            let is_a_program = PROGRAMS.iter().any(|(known, _)| known == *package);
            is_a_program && self.version_of(package).as_deref() != Some(wanted)
        });
        match behind {
            Some(package) => Err(PackagesError::Refused(format!(
                "{package} was not brought to {wanted}"
            ))),
            None => Ok(()),
        }
    }

    async fn roll_back(&self, before: &Kegs) -> Result<(), PackagesError> {
        let mut failure = None;
        for (package, keg) in &before.0 {
            if let Err(error) = self.put_back(package, keg).await {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

pub use board::BoardFolder;
