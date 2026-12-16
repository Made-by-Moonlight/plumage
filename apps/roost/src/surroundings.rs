use std::env::var_os;
use std::ffi::OsStr;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use plumage_client_acp::{NotOnPath, find_command};
use plumage_client_app::{HarnessDefinition, RoostStatus};

const AGENT: &str = "SSH_AUTH_SOCK";

pub struct Surroundings {
    pub definitions: Vec<HarnessDefinition>,
    pub relay: PathBuf,
}

impl Surroundings {
    pub fn report(&self) -> Vec<String> {
        let agent = var_os(AGENT).filter(|socket| !socket.is_empty());
        let mut lines = self.harnesses(find_command);
        lines.push(ssh_agent(agent.as_deref()));
        lines
    }

    fn harnesses(&self, find: impl Fn(&str) -> Result<(), NotOnPath>) -> Vec<String> {
        let mut found = Vec::new();
        let mut missing = Vec::new();
        let mut searched = None;
        for harness in &self.definitions {
            match find(&harness.command) {
                Ok(()) => found.push(harness.name.clone()),
                Err(NotOnPath { path }) => {
                    missing.push(format!("{} (`{}`)", harness.name, harness.command));
                    searched = Some(path);
                }
            }
        }
        let summary = if found.is_empty() {
            "found no harness, so no plume can work".to_owned()
        } else {
            format!("found these harnesses: {}", found.join(", "))
        };
        let missing = searched.map(|path| {
            format!(
                "plumes cannot use these, whose programs are in no folder of the roost's PATH: {}; \
                 its PATH is {}",
                missing.join(", "),
                path.to_string_lossy()
            )
        });
        std::iter::once(summary).chain(missing).collect()
    }

    pub fn explain(&self, status: RoostStatus) -> RoostStatus {
        self.explain_with(status, find_command)
    }

    fn explain_with(
        &self,
        mut status: RoostStatus,
        find: impl Fn(&str) -> Result<(), NotOnPath>,
    ) -> RoostStatus {
        let relay_is_gone = !self.relay.is_file();
        for plume in &mut status.plumes {
            let harness = self
                .definitions
                .iter()
                .find(|harness| harness.name == plume.harness);
            if let Some(harness) = harness
                && let Err(why) = find(&harness.command)
            {
                plume.notices.push(format!(
                    "its harness cannot start, because its command is `{}`: {why}",
                    harness.command
                ));
            }
            if relay_is_gone {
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

fn ssh_agent(socket: Option<&OsStr>) -> String {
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
    use std::os::unix::net::UnixListener;

    use plumage_client_acp::{NotOnPath, find_command, shipped_definitions};
    use plumage_client_app::{Doing, PlumeStatus, RoostStatus};

    use super::{Surroundings, ssh_agent};

    fn surroundings() -> Surroundings {
        Surroundings {
            definitions: shipped_definitions().unwrap(),
            relay: std::env::current_exe().unwrap(),
        }
    }

    fn only_codex(command: &str) -> Result<(), NotOnPath> {
        if command == "codex-acp" {
            Ok(())
        } else {
            find_command("no-such-harness")
        }
    }

    fn notices(surroundings: &Surroundings, harness: &str) -> Vec<String> {
        let status = RoostStatus {
            paused: None,
            plumes: vec![PlumeStatus {
                plume: "tawny".parse().unwrap(),
                harness: harness.to_owned(),
                repo: "plumage".parse().unwrap(),
                doing: Doing::Idle,
                notices: Vec::new(),
            }],
        };
        let explained = surroundings.explain_with(status, only_codex);
        explained
            .plumes
            .into_iter()
            .flat_map(|plume| plume.notices)
            .collect()
    }

    #[test]
    fn names_each_harness_it_can_and_cannot_find() {
        let lines = surroundings().harnesses(only_codex);
        assert_eq!(lines[0], "found these harnesses: codex");
        assert_eq!(lines.len(), 2);
        assert!(lines[1].contains("claude (`claude-agent-acp`), opencode"));
        assert!(lines[1].contains("its PATH is "), "{}", lines[1]);
        let nothing = surroundings().harnesses(|_| find_command("no-such-harness"));
        assert_eq!(nothing[0], "found no harness, so no plume can work");
    }

    #[test]
    fn a_plume_says_why_it_cannot_work_before_it_has_any_work() {
        let mut surroundings = surroundings();
        assert_eq!(notices(&surroundings, "codex"), Vec::<String>::new());
        let [missing] = &notices(&surroundings, "claude")[..] else {
            panic!("expected one notice");
        };
        assert!(missing.contains("`claude-agent-acp`"), "{missing}");
        surroundings.relay = "/gone/plumage-relay".into();
        let [gone] = &notices(&surroundings, "codex")[..] else {
            panic!("expected one notice");
        };
        assert!(gone.contains("until the roost is restarted"), "{gone}");
    }

    #[test]
    fn says_whether_an_ssh_agent_answers() {
        let home = tempfile::tempdir().unwrap();
        let socket = home.path().join("agent");
        assert!(ssh_agent(None).contains("not set"));
        assert!(ssh_agent(Some(socket.as_os_str())).starts_with("git cannot use"));
        let _listener = UnixListener::bind(&socket).unwrap();
        assert!(ssh_agent(Some(socket.as_os_str())).starts_with("found the SSH agent"));
    }
}
