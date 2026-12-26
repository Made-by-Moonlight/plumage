#[cfg(test)]
mod sandbox {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_client_acp::{AcpHarnesses, Confinement, Limits, Reach};
    use plumage_client_app::{
        GitIdentity, HarnessDefinition, Harnesses, InstructionChannel, PermissionPolicy,
        SandboxPolicy, SessionLaunch, Toolchain,
    };
    use plumage_roost::system_sandbox;
    use tempfile::TempDir;
    use tokio::time::timeout;

    const LIMITS: Limits = Limits {
        start_up_call: Duration::from_secs(10),
        close: Duration::from_secs(1),
        before_kill: Duration::from_millis(200),
    };
    const SECRET: &str = "planted-token";

    fn helper() -> PathBuf {
        let test = std::env::current_exe().unwrap();
        test.ancestors()
            .map(|folder| folder.join("examples/roost_helper"))
            .find(|helper| helper.is_file())
            .unwrap()
    }

    fn launch(workspace: &TempDir, credential: &TempDir) -> SessionLaunch {
        let secret = credential.path().join("credentials");
        fs::write(&secret, SECRET).unwrap();
        SessionLaunch {
            harness: HarnessDefinition {
                name: "reader".to_owned(),
                command: helper().to_string_lossy().into_owned(),
                args: vec!["reader".to_owned(), secret.to_string_lossy().into_owned()],
                instructions: InstructionChannel::FirstPrompt,
                mode: None,
                mcp_tools: Vec::new(),
                tested: true,
                bundle: None,
                install: "install reader".to_owned(),
                login: "log in to reader".to_owned(),
                build_env: Vec::new(),
                env: Vec::new(),
            },
            workspace: workspace.path().to_owned(),
            mcp_servers: Vec::new(),
            instructions: String::new(),
            model: None,
            mode: None,
            permissions: PermissionPolicy::AllowOnly(Vec::new()),
            resume: None,
            toolchain: Toolchain::default(),
            builds: false,
            command: None,
            identity: GitIdentity {
                name: "Test".to_owned(),
                email: "test@localhost".to_owned(),
            },
        }
    }

    fn confinement() -> Option<Confinement> {
        let sandbox = system_sandbox().ok()?;
        let probe = TempDir::new().ok()?;
        let policy = SandboxPolicy {
            workspace: probe.path().to_owned(),
            build_output: Vec::new(),
            harness_login: Vec::new(),
            tools: Vec::new(),
        };
        sandbox.confine(&policy).ok()?;
        let reach = Reach {
            tools: vec![helper().parent().unwrap().to_owned()],
            ..Reach::default()
        };
        Some(Confinement::new(sandbox, reach))
    }

    async fn what_the_agent_saw(harnesses: AcpHarnesses) -> String {
        let workspace = TempDir::new().unwrap();
        let credential = TempDir::new_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let launch = launch(&workspace, &credential);
        let session = timeout(
            Duration::from_secs(20),
            harnesses.start(&launch, Arc::new(())),
        )
        .await
        .unwrap();
        assert!(session.is_ok(), "{:?}", session.err());
        fs::read_to_string(workspace.path().join("report")).unwrap()
    }

    #[tokio::test]
    async fn an_agent_in_the_sandbox_cannot_read_a_planted_credential() {
        let Some(confinement) = confinement() else {
            return;
        };
        let confined = AcpHarnesses::new(LIMITS).confined_by(confinement);
        assert_eq!(what_the_agent_saw(confined).await, "denied");
    }

    #[tokio::test]
    async fn an_agent_outside_the_sandbox_reads_the_same_credential() {
        let Some(_) = confinement() else {
            return;
        };
        assert_eq!(what_the_agent_saw(AcpHarnesses::new(LIMITS)).await, SECRET);
    }
}
