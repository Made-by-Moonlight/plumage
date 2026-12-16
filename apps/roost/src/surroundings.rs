use std::env::var_os;
use std::ffi::OsStr;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use plumage_client_acp::Programs;
use plumage_client_app::{HarnessDefinition, RoostStatus};

const AGENT: &str = "SSH_AUTH_SOCK";

pub struct Surroundings {
    pub programs: Programs,
    pub definitions: Vec<HarnessDefinition>,
    pub relay: PathBuf,
}

impl Surroundings {
    pub fn harnesses(&self) -> Vec<String> {
        let (found, missing): (Vec<_>, Vec<_>) = self
            .definitions
            .iter()
            .partition(|harness| self.programs.find(harness).is_ok());
        if found.is_empty() {
            return none_installed(&missing);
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
        let nothing_found = !self
            .definitions
            .iter()
            .any(|harness| self.programs.find(harness).is_ok());
        if nothing_found {
            let missing: Vec<&HarnessDefinition> = self.definitions.iter().collect();
            status.advice.extend(none_installed(&missing));
        }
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

fn none_installed(missing: &[&HarnessDefinition]) -> Vec<String> {
    let path = var_os("PATH").unwrap_or_default();
    let first = "no harness is installed on this machine, so no plume can work; install one, and \
                 the roost finds it without a restart:";
    let commands = missing
        .iter()
        .map(|harness| format!("    {:<12} {}", harness.name, harness.install));
    let last = format!(
        "a harness you installed yourself must be on the roost's PATH, which is {}",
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
    use plumage_client_app::{Doing, HarnessDefinition, PlumeStatus, RoostStatus};

    use super::{Surroundings, ssh_agent_at};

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
            paused: None,
            plumes: vec![PlumeStatus {
                plume: "tawny".parse().unwrap(),
                harness: "codex".to_owned(),
                repo: "plumage".parse().unwrap(),
                doing: Doing::Idle,
                notices: Vec::new(),
            }],
            advice: Vec::new(),
        }
    }

    #[test]
    fn says_how_to_install_a_harness_until_there_is_one() {
        let home = tempfile::tempdir().unwrap();
        let surroundings = surroundings(home.path());
        let nothing = surroundings.harnesses();
        assert!(nothing[0].starts_with("no harness is installed"));
        assert!(nothing[1].ends_with("brew install made-by-moonlight/tap/plumage-claude"));
        assert_eq!(surroundings.explain(status()).advice, nothing);

        install_codex(home.path());
        let lines = surroundings.harnesses();
        assert_eq!(lines[0], "found these harnesses: codex");
        assert!(lines[1].contains("opencode (`brew install opencode`)"));
        assert_eq!(surroundings.explain(status()), status());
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
    fn says_whether_an_ssh_agent_answers() {
        let home = tempfile::tempdir().unwrap();
        let socket = home.path().join("agent");
        assert!(ssh_agent_at(None).contains("not set"));
        assert!(ssh_agent_at(Some(socket.as_os_str())).starts_with("git cannot use"));
        let _listener = UnixListener::bind(&socket).unwrap();
        assert!(ssh_agent_at(Some(socket.as_os_str())).starts_with("found the SSH agent"));
    }
}
