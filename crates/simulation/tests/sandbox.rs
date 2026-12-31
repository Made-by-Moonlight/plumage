#[cfg(test)]
mod sandbox {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_client_acp::{AcpHarnesses, CheckLimits, Confinement, Limits, ShellChecks};
    use plumage_client_app::{
        CheckEnd, CheckOrder, CheckRunner, EnvVar, GitIdentity, HarnessDefinition, HarnessSession,
        Harnesses, InstructionChannel, PermissionPolicy, Sandbox, SessionLaunch, Toolchain,
    };
    use plumage_client_bubblewrap::Bubblewrap;
    use plumage_client_seatbelt::Seatbelt;
    use tempfile::TempDir;
    use tokio::time::timeout;

    const SOON: Duration = Duration::from_secs(30);
    const LIMITS: Limits = Limits {
        start_up_call: Duration::from_secs(10),
        close: Duration::from_secs(1),
        before_kill: Duration::from_millis(200),
    };

    struct Machine {
        confinement: Confinement,
        workspace: TempDir,
        planted: TempDir,
        credential: PathBuf,
    }

    fn helper() -> PathBuf {
        let test = std::env::current_exe().unwrap();
        test.ancestors()
            .map(|folder| folder.join("examples/roost_helper"))
            .find(|helper| helper.is_file())
            .unwrap()
    }

    fn sandbox() -> Option<Arc<dyn Sandbox>> {
        if cfg!(target_os = "macos") {
            Some(Arc::new(Seatbelt::found().ok()?))
        } else {
            Some(Arc::new(Bubblewrap::found().ok()?))
        }
    }

    fn machine() -> Option<Machine> {
        let home = TempDir::new().ok()?;
        let sandbox = sandbox()?;
        let confinement = Confinement::new(sandbox, home.path());
        let workspace = TempDir::new().ok()?;
        confinement.check(workspace.path()).ok()?;
        let planted = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).ok()?;
        let credential = planted.path().join("credential");
        fs::write(&credential, "hunter2").ok()?;
        Some(Machine {
            confinement,
            workspace,
            planted,
            credential,
        })
    }

    fn launch(machine: &Machine, own_file: &Path) -> SessionLaunch {
        let env = |name: &str, value: &Path| EnvVar {
            name: name.to_owned(),
            value: value.to_string_lossy().into_owned(),
        };
        SessionLaunch {
            harness: HarnessDefinition {
                name: "fake".to_owned(),
                command: helper().to_string_lossy().into_owned(),
                args: vec!["snoop".to_owned()],
                instructions: InstructionChannel::SystemPrompt,
                mode: None,
                mcp_tools: Vec::new(),
                tested: true,
                bundle: None,
                install: "install fake".to_owned(),
                login: "log in to fake".to_owned(),
                login_files: Vec::new(),
                build_env: Vec::new(),
                env: vec![
                    env("SNOOP_SECRET", &machine.credential),
                    env("SNOOP_OWN", own_file),
                ],
            },
            workspace: machine.workspace.path().to_owned(),
            mcp_servers: Vec::new(),
            command: None,
            instructions: String::new(),
            model: None,
            mode: None,
            permissions: PermissionPolicy::AllowOnly(Vec::new()),
            resume: None,
            toolchain: Toolchain::default(),
            builds: true,
            identity: GitIdentity {
                name: "Test".to_owned(),
                email: "test@localhost".to_owned(),
            },
        }
    }

    #[tokio::test]
    async fn an_agent_cannot_read_a_planted_credential_but_reads_its_own_workspace() {
        let Some(machine) = machine() else {
            return;
        };
        let own_file = machine.workspace.path().join("notes");
        fs::write(&own_file, "mine").unwrap();
        let launch = launch(&machine, &own_file);
        let session = timeout(
            SOON,
            AcpHarnesses::new(LIMITS, machine.confinement.clone()).start(&launch, Arc::new(())),
        )
        .await
        .unwrap()
        .unwrap();
        timeout(SOON, session.prompt("look around"))
            .await
            .unwrap()
            .unwrap();
        session.stop().await.unwrap();
        let said = fs::read_to_string(machine.workspace.path().join("snooped")).unwrap();
        assert_eq!(said, "SNOOP_SECRET=refused\nSNOOP_OWN=read");
        assert!(machine.planted.path().join("credential").is_file());
    }

    #[tokio::test]
    async fn a_check_cannot_see_a_planted_credential_and_writes_in_its_folder() {
        let Some(machine) = machine() else {
            return;
        };
        let checks = ShellChecks::new(
            CheckLimits {
                before_kill: Duration::from_millis(200),
                least_space: 0,
            },
            machine.confinement.clone(),
        );
        let command = format!(
            "test ! -e '{}' && echo kept > inside",
            machine.credential.display()
        );
        let order = CheckOrder {
            command: command.parse().unwrap(),
            folder: machine.workspace.path().to_owned(),
            limit: SOON,
            toolchain: Toolchain::default(),
        };
        let outcome = checks.run(&order, Arc::new(())).await.unwrap();
        assert_eq!(outcome.end, CheckEnd::Exited(0));
        assert!(machine.workspace.path().join("inside").is_file());
    }
}
