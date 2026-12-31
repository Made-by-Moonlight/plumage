mod governor;
mod list;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Output;

use plumage_client_app::{Program, ServiceError, ServiceManager, ServiceState};
use plumage_kernel::Fault;
use tokio::process::Command;

pub use governor::SystemdGovernor;
pub use list::BadServices;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Unit {
    name: String,
    file: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemdUnits {
    server: Option<Unit>,
    roost: Option<Unit>,
    icon: Option<Unit>,
    systemctl: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    Known(ServiceState),
    Unknown,
}

fn unavailable(error: std::io::Error) -> ServiceError {
    ServiceError::Unavailable(Fault::new(error))
}

fn refusal(output: &Output) -> ServiceError {
    let said = String::from_utf8_lossy(&output.stderr);
    let first = said.lines().map(str::trim).find(|line| !line.is_empty());
    let words = first.map_or_else(
        || format!("systemctl ended with {}", output.status),
        ToOwned::to_owned,
    );
    ServiceError::Refused(words)
}

fn read(shown: &str) -> Found {
    let property = |name: &str| {
        let mut lines = shown.lines();
        lines.find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
    };
    let state = match property("ActiveState") {
        Some("inactive" | "failed") | None => ServiceState::Stopped,
        Some("deactivating") => ServiceState::Stopping,
        Some(_) => ServiceState::Running,
    };
    match (property("LoadState"), state) {
        (None | Some("not-found"), ServiceState::Stopped) => Found::Unknown,
        (Some("masked"), ServiceState::Stopped) => Found::Known(ServiceState::NotInstalled),
        (_, state) => Found::Known(state),
    }
}

impl SystemdUnits {
    fn unit(&self, program: Program) -> Option<&Unit> {
        match program {
            Program::Server => self.server.as_ref(),
            Program::Roost => self.roost.as_ref(),
            Program::Icon => self.icon.as_ref(),
        }
    }

    fn needed(&self, program: Program) -> Result<&Unit, ServiceError> {
        let missing = || ServiceError::Refused("this machine has no service for it".to_owned());
        self.unit(program).ok_or_else(missing)
    }

    async fn ask(&self, options: &[&str], operand: &OsStr) -> Result<Output, ServiceError> {
        let output = Command::new(&self.systemctl)
            .arg("--user")
            .args(options)
            .arg("--")
            .arg(operand)
            .output()
            .await
            .map_err(unavailable)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(refusal(&output))
        }
    }

    async fn find(&self, unit: &Unit) -> Result<Found, ServiceError> {
        let options = ["show", "--property=LoadState,ActiveState"];
        let output = self.ask(&options, unit.name.as_ref()).await?;
        Ok(read(&String::from_utf8_lossy(&output.stdout)))
    }

    async fn link_for_now(&self, file: &Path) -> Result<(), ServiceError> {
        let linked = self.ask(&["link", "--runtime"], file.as_os_str()).await;
        linked.map(|_| ())
    }
}

impl ServiceManager for SystemdUnits {
    async fn state(&self, program: Program) -> Result<ServiceState, ServiceError> {
        let Some(unit) = self.unit(program) else {
            return Ok(ServiceState::NotInstalled);
        };
        Ok(match self.find(unit).await? {
            Found::Known(state) => state,
            Found::Unknown if unit.file.is_file() => ServiceState::Stopped,
            Found::Unknown => ServiceState::NotInstalled,
        })
    }

    async fn start(&self, program: Program) -> Result<(), ServiceError> {
        let unit = self.needed(program)?;
        match self.find(unit).await? {
            Found::Known(_) => {}
            Found::Unknown => self.link_for_now(&unit.file).await?,
        }
        self.ask(&["start"], unit.name.as_ref()).await.map(|_| ())
    }

    async fn stop(&self, program: Program) -> Result<(), ServiceError> {
        let unit = self.needed(program)?;
        self.ask(&["stop"], unit.name.as_ref()).await?;
        match self.find(unit).await? {
            Found::Unknown | Found::Known(ServiceState::NotInstalled | ServiceState::Stopped) => {
                Ok(())
            }
            Found::Known(ServiceState::Running | ServiceState::Stopping) => Err(
                ServiceError::Refused("something started it again".to_owned()),
            ),
        }
    }

    async fn restart(&self, program: Program) -> Result<(), ServiceError> {
        let unit = self.needed(program)?;
        let options = ["restart", "--no-block"];
        self.ask(&options, unit.name.as_ref()).await.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, read_to_string, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;

    use plumage_client_app::{Program, ServiceError, ServiceManager, ServiceState};
    use tempfile::TempDir;

    use super::{Found, SystemdUnits, read};

    struct Pretend {
        folder: TempDir,
        units: SystemdUnits,
    }

    impl Pretend {
        fn systemctl(script: &str) -> Self {
            let folder = tempfile::tempdir().unwrap();
            let path = |name: &str| folder.path().join(name);
            let list = format!("roost={}", path("roost.service").display());
            let mut units = SystemdUnits::from_list(&list).unwrap();
            units.systemctl = path("systemctl");
            let whole = format!(
                "#!/bin/sh\ncd {}\necho \"$*\" >> asked\n{script}\n",
                folder.path().display()
            );
            write(&units.systemctl, whole).unwrap();
            set_permissions(&units.systemctl, Permissions::from_mode(0o755)).unwrap();
            Self { folder, units }
        }

        fn asked(&self) -> Vec<String> {
            let asked = read_to_string(self.folder.path().join("asked")).unwrap();
            let here = format!("{}/", self.folder.path().display());
            asked.lines().map(|line| line.replace(&here, "")).collect()
        }
    }

    const LOOK: &str = "--user show --property=LoadState,ActiveState -- roost.service";

    #[tokio::test]
    async fn links_a_unit_that_systemd_does_not_know_before_starting_it() {
        let unknown = Pretend::systemctl("echo LoadState=not-found; echo ActiveState=inactive");
        let units = &unknown.units;
        let state = units.state(Program::Roost).await.unwrap();
        assert_eq!(state, ServiceState::NotInstalled);
        write(unknown.folder.path().join("roost.service"), "").unwrap();
        let state = units.state(Program::Roost).await.unwrap();
        assert_eq!(state, ServiceState::Stopped);
        units.start(Program::Roost).await.unwrap();
        let link = "--user link --runtime -- roost.service";
        let start = "--user start -- roost.service";
        assert_eq!(unknown.asked(), [LOOK, LOOK, LOOK, link, start]);

        let known = Pretend::systemctl("echo LoadState=loaded; echo ActiveState=inactive");
        known.units.start(Program::Roost).await.unwrap();
        assert_eq!(known.asked(), [LOOK, start]);
    }

    #[tokio::test]
    async fn a_stop_has_to_leave_nothing_running() {
        let stop = "--user stop -- roost.service";
        let gone = Pretend::systemctl("echo LoadState=loaded; echo ActiveState=failed");
        gone.units.stop(Program::Roost).await.unwrap();
        assert_eq!(gone.asked(), [stop, LOOK]);

        let back = Pretend::systemctl("echo LoadState=loaded; echo ActiveState=activating");
        let error = back.units.stop(Program::Roost).await.unwrap_err();
        assert_eq!(error.to_string(), "something started it again");

        let cancelled = Pretend::systemctl("echo >&2; echo Job canceled. >&2; exit 1");
        let error = cancelled.units.stop(Program::Roost).await.unwrap_err();
        assert_eq!(error.to_string(), "Job canceled.");
    }

    #[tokio::test]
    async fn touches_nothing_that_the_package_did_not_name() {
        let pretend = Pretend::systemctl("exit 1");
        let units = &pretend.units;
        let state = units.state(Program::Server).await.unwrap();
        assert_eq!(state, ServiceState::NotInstalled);
        for refused in [
            units.start(Program::Icon).await,
            units.stop(Program::Server).await,
        ] {
            assert!(matches!(refused, Err(ServiceError::Refused(_))));
        }
        assert!(!pretend.folder.path().join("asked").exists());
        let silent = units.state(Program::Roost).await.unwrap_err();
        assert!(silent.to_string().starts_with("systemctl ended with"));

        let mut nowhere = units.clone();
        nowhere.systemctl = "/nowhere/systemctl".into();
        let missing = nowhere.state(Program::Roost).await;
        assert!(matches!(missing, Err(ServiceError::Unavailable(_))));
    }

    #[test]
    fn reads_what_systemd_says_of_a_unit() {
        let known = Found::Known;
        for (load, active, found) in [
            ("loaded", "active", known(ServiceState::Running)),
            ("loaded", "activating", known(ServiceState::Running)),
            ("loaded", "deactivating", known(ServiceState::Stopping)),
            ("loaded", "inactive", known(ServiceState::Stopped)),
            ("loaded", "failed", known(ServiceState::Stopped)),
            ("masked", "inactive", known(ServiceState::NotInstalled)),
            ("not-found", "active", known(ServiceState::Running)),
            ("not-found", "inactive", Found::Unknown),
        ] {
            let shown = format!("LoadState={load}\nActiveState={active}\n");
            assert_eq!(read(&shown), found, "{shown}");
        }
        assert_eq!(read(""), Found::Unknown);
    }
}
