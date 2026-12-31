use std::env::var_os;
use std::ffi::OsStr;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use plumage_client_acp::Programs;
use plumage_client_app::{HarnessDefinition, RoostStatus, Toolchain, shim_folders};

const AGENT: &str = "SSH_AUTH_SOCK";

pub struct Surroundings {
    pub programs: Programs,
    pub definitions: Vec<HarnessDefinition>,
    pub relay: PathBuf,
    pub variable: fn(&str) -> Option<PathBuf>,
    pub workspaces: PathBuf,
    pub unconfined: Option<String>,
}

pub fn variable(name: &str) -> Option<PathBuf> {
    var_os(name).map(PathBuf::from)
}

impl Surroundings {
    pub fn harnesses(&self, toolchain: &Toolchain) -> Vec<String> {
        let (found, missing): (Vec<_>, Vec<_>) = self
            .definitions
            .iter()
            .partition(|harness| self.programs.find(harness, toolchain).is_ok());
        if found.is_empty() {
            return none_installed(&missing, toolchain);
        }
        let names: Vec<&str> = found.iter().map(|harness| harness.name.as_str()).collect();
        let mut lines = vec![format!("found these harnesses: {}", names.join(", "))];
        if !missing.is_empty() {
            let missing: Vec<String> = missing
                .iter()
                .map(|harness| format!("{} (`{}`)", harness.name, harness.install))
                .collect();
            lines.push(format!("not on this machine: {}", missing.join(", ")));
        }
        lines
    }

    pub fn explain(&self, mut status: RoostStatus) -> RoostStatus {
        status.advice.extend(self.unconfined.iter().cloned());
        let nothing_found = !self
            .definitions
            .iter()
            .any(|harness| self.programs.find(harness, &status.toolchain).is_ok());
        if nothing_found {
            let missing: Vec<&HarnessDefinition> = self.definitions.iter().collect();
            status
                .advice
                .extend(none_installed(&missing, &status.toolchain));
        }
        let offered = toolchain_advice(&status.toolchain, self.variable, &self.workspaces);
        status.advice.extend(offered);
        if !self.relay.is_file() {
            for plume in &mut status.plumes {
                plume.notices.push(format!(
                    "it cannot work until the roost is restarted: {} is gone, which happens when \
                     Plumage is upgraded",
                    self.relay.display()
                ));
            }
        }
        status
    }
}

fn toolchain_advice(
    toolchain: &Toolchain,
    variable: impl Fn(&str) -> Option<PathBuf>,
    workspaces: &Path,
) -> Vec<String> {
    if toolchain.is_empty() {
        let offered = shim_folders(variable, workspaces).into_iter();
        return offered
            .filter(|offer| offer.folder.is_dir())
            .map(|offer| offer.advice())
            .collect();
    }
    let missing = toolchain.folders().iter().filter(|folder| !folder.is_dir());
    missing
        .map(|folder| {
            format!(
                "{} is in the toolchain but is not a folder on this machine; change it with \
                 `plumage toolchain --path DIR`",
                folder.display()
            )
        })
        .collect()
}

fn none_installed(missing: &[&HarnessDefinition], toolchain: &Toolchain) -> Vec<String> {
    let path = toolchain.path_before(&var_os("PATH").unwrap_or_default());
    let first = "no harness is installed on this machine, so no plume can work; install one, and \
                 the roost finds it without a restart:";
    let commands = missing
        .iter()
        .map(|harness| format!("    {:<12} {}", harness.name, harness.install));
    let last = format!(
        "a harness you installed yourself must be on the PATH that sessions get, which is {}; add \
         its folder with `plumage toolchain --path DIR`",
        path.to_string_lossy()
    );
    std::iter::once(first.to_owned())
        .chain(commands)
        .chain([last])
        .collect()
}

pub fn ssh_agent() -> String {
    let agent = var_os(AGENT).filter(|socket| !socket.is_empty());
    ssh_agent_at(agent.as_deref())
}

fn ssh_agent_at(socket: Option<&OsStr>) -> String {
    let Some(socket) = socket else {
        return format!("{AGENT} is not set, so git cannot use an SSH agent");
    };
    let shown = socket.to_string_lossy();
    match UnixStream::connect(socket) {
        Ok(_) => format!("found the SSH agent at {shown}"),
        Err(error) => format!("git cannot use the SSH agent at {shown}: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use std::fs::{Permissions, create_dir_all, set_permissions, write};
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::path::Path;

    use plumage_client_acp::{Programs, shipped_definitions};
    use plumage_client_app::{Doing, HarnessDefinition, PlumeStatus, RoostStatus, Toolchain};

    use super::{Surroundings, ssh_agent_at, toolchain_advice};

    fn surroundings(packages: &Path) -> Surroundings {
        let definitions = shipped_definitions().unwrap().into_iter();
        Surroundings {
            programs: Programs::new(Some(packages.to_owned())),
            definitions: definitions
                .map(|harness| HarnessDefinition {
                    command: format!("no-such-{}", harness.command),
                    ..harness
                })
                .collect(),
            relay: std::env::current_exe().unwrap(),
            variable: |_| None,
            workspaces: "/workspaces".into(),
            unconfined: None,
        }
    }

    fn install_codex(packages: &Path) {
        let folder = packages.join("plumage-codex/libexec");
        create_dir_all(&folder).unwrap();
        let program = folder.join("no-such-codex-acp");
        write(&program, "").unwrap();
        set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
    }

    fn status() -> RoostStatus {
        RoostStatus {
            designer: None,
            paused: None,
            plumes: vec![PlumeStatus {
                waiting: Vec::new(),
                plume: "tawny".parse().unwrap(),
                harness: "codex".to_owned(),
                repo: None,
                doing: Doing::Idle,
                identity: None,
                notices: Vec::new(),
            }],
            advice: Vec::new(),
            toolchain: Toolchain::default(),
            identity: None,
            repos: Vec::new(),
            work_limit: None,
            resource_limit: None,
            enforcement: None,
            disk: None,
        }
    }

    #[test]
    fn says_how_to_install_a_harness_until_there_is_one() {
        let home = tempfile::tempdir().unwrap();
        let surroundings = surroundings(home.path());
        let nothing = surroundings.harnesses(&Toolchain::default());
        assert!(nothing[0].starts_with("no harness is installed"));
        assert!(nothing[1].ends_with("brew install made-by-moonlight/tap/plumage-claude"));
        assert_eq!(surroundings.explain(status()).advice, nothing);

        install_codex(home.path());
        let lines = surroundings.harnesses(&Toolchain::default());
        assert_eq!(lines[0], "found these harnesses: codex");
        assert!(lines[1].contains("opencode (`brew install opencode`)"));
        assert_eq!(surroundings.explain(status()), status());
    }

    #[test]
    fn finds_a_harness_in_a_toolchain_folder() {
        let home = tempfile::tempdir().unwrap();
        let surroundings = surroundings(&home.path().join("packages"));
        let tools = home.path().join("tools");
        create_dir_all(&tools).unwrap();
        let program = tools.join("no-such-codex-acp");
        write(&program, "").unwrap();
        set_permissions(&program, Permissions::from_mode(0o755)).unwrap();
        let nothing = surroundings.harnesses(&Toolchain::default());
        assert!(nothing[0].starts_with("no harness is installed"));
        assert!(
            nothing
                .last()
                .unwrap()
                .contains("plumage toolchain --path DIR")
        );

        let toolchain = Toolchain::new([tools]).unwrap();
        let lines = surroundings.harnesses(&toolchain);
        assert_eq!(lines[0], "found these harnesses: codex");
        let set = RoostStatus {
            toolchain,
            ..status()
        };
        assert_eq!(surroundings.explain(set.clone()), set);
    }

    #[test]
    fn the_roost_says_why_no_agent_runs_when_it_cannot_confine_them() {
        let home = tempfile::tempdir().unwrap();
        install_codex(home.path());
        let mut surroundings = surroundings(home.path());
        let why = "agents and checks cannot be confined on this machine".to_owned();
        surroundings.unconfined = Some(why.clone());
        assert_eq!(surroundings.explain(status()).advice, [why]);
    }

    #[test]
    fn a_plume_says_that_the_roost_must_be_restarted_after_an_upgrade() {
        let home = tempfile::tempdir().unwrap();
        let mut surroundings = surroundings(home.path());
        surroundings.relay = "/gone/plumage-relay".into();
        let explained = surroundings.explain(status());
        let notice = &explained.plumes[0].notices[0];
        assert!(notice.contains("until the roost is restarted"), "{notice}");
    }

    #[test]
    fn offers_a_shims_folder_that_exists_until_a_toolchain_is_set() {
        let home = tempfile::tempdir().unwrap();
        let variable = |name: &str| (name == "HOME").then(|| home.path().to_owned());
        let workspaces = home.path().join("plumage/workspaces");
        let advice = |toolchain: &Toolchain| toolchain_advice(toolchain, variable, &workspaces);
        assert_eq!(advice(&Toolchain::default()), [""; 0]);
        let shims = home.path().join(".local/share/mise/shims");
        create_dir_all(&shims).unwrap();
        let offered = advice(&Toolchain::default());
        let command = format!(
            "`plumage toolchain --path {} --env MISE_TRUSTED_CONFIG_PATHS={}`",
            shims.display(),
            workspaces.display()
        );
        assert!(offered[0].starts_with("mise's shims are in"), "{offered:?}");
        assert!(offered[0].contains(&command), "{offered:?}");
        assert_eq!(offered.len(), 1);

        let set = Toolchain::new([shims.clone()]).unwrap();
        assert_eq!(advice(&set), [""; 0]);
        let gone = Toolchain::new([home.path().join("gone")]).unwrap();
        let missing = advice(&gone);
        assert!(
            missing[0].contains("is not a folder on this machine"),
            "{missing:?}"
        );
    }

    #[test]
    fn says_whether_an_ssh_agent_answers() {
        let home = tempfile::tempdir().unwrap();
        let socket = home.path().join("agent");
        assert!(ssh_agent_at(None).contains("not set"));
        assert!(ssh_agent_at(Some(socket.as_os_str())).starts_with("git cannot use"));
        let _listener = UnixListener::bind(&socket).unwrap();
        assert!(ssh_agent_at(Some(socket.as_os_str())).starts_with("found the SSH agent"));
    }
}
