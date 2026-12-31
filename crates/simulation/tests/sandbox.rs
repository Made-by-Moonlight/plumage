#[cfg(test)]
mod sandbox {
    use std::ffi::OsString;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_client_acp::{AcpHarnesses, CheckLimits, Confinement, Limits, ShellChecks};
    use plumage_client_app::{
        CheckEnd, CheckOrder, CheckRunner, CommandAccess, EnvVar, GitIdentity, HarnessDefinition,
        HarnessSession, Harnesses, InstructionChannel, PermissionPolicy, PlumageCommand, Sandbox,
        SessionLaunch, Toolchain, ToolchainVariable,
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
    const MISSING: &str = "these tests need the sandbox of this system: on Linux install \
                           bubblewrap, so that bwrap is on the PATH, and allow unprivileged user \
                           namespaces; on macOS /usr/bin/sandbox-exec";
    const UNTOUCHED: &str = "SNOOP_SECRET=refused\nSNOOP_OWN=read\nPLANTED_SECRET unseen\n\
                             SNOOP_LOGIN seen";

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

    fn sandbox() -> Arc<dyn Sandbox> {
        let found: Result<Arc<dyn Sandbox>, _> = if cfg!(target_os = "macos") {
            Seatbelt::found().map(|seatbelt| Arc::new(seatbelt) as Arc<dyn Sandbox>)
        } else {
            Bubblewrap::found().map(|bubblewrap| Arc::new(bubblewrap) as Arc<dyn Sandbox>)
        };
        found.unwrap_or_else(|error| panic!("{MISSING}: {error}"))
    }

    fn environment() -> Vec<(OsString, OsString)> {
        let kept = ["PATH", "HOME"]
            .into_iter()
            .filter_map(|name| std::env::var_os(name).map(|value| (OsString::from(name), value)));
        let planted = [("PLANTED_SECRET", "hunter2"), ("SNOOP_LOGIN", "yes")]
            .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        kept.chain(planted).collect()
    }

    fn machine(shape: impl FnOnce(Confinement) -> Confinement) -> Machine {
        let home = TempDir::new().unwrap();
        let confinement = Confinement::new(sandbox(), home.path()).with_environment(environment());
        let confinement = shape(confinement);
        let workspace = TempDir::new().unwrap();
        if let Err(error) = confinement.check(workspace.path()) {
            panic!("{MISSING}; it did not start: {error}");
        }
        let planted = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let credential = planted.path().join("credential");
        fs::write(&credential, "hunter2").unwrap();
        Machine {
            confinement,
            workspace,
            planted,
            credential,
        }
    }

    fn launch(machine: &Machine, program: &Path, own_file: &Path) -> SessionLaunch {
        let env = |name: &str, value: &Path| EnvVar {
            name: name.to_owned(),
            value: value.to_string_lossy().into_owned(),
        };
        SessionLaunch {
            harness: HarnessDefinition {
                name: "fake".to_owned(),
                command: program.to_string_lossy().into_owned(),
                args: vec!["snoop".to_owned()],
                instructions: InstructionChannel::SystemPrompt,
                mode: None,
                mcp_tools: Vec::new(),
                tested: true,
                bundle: None,
                install: "install fake".to_owned(),
                login: "log in to fake".to_owned(),
                login_files: Vec::new(),
                login_env: vec!["SNOOP_LOGIN".to_owned()],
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

    async fn snooped(machine: &Machine, launch: &SessionLaunch) -> String {
        let harnesses = AcpHarnesses::new(LIMITS, machine.confinement.clone());
        let session = timeout(SOON, harnesses.start(launch, Arc::new(())))
            .await
            .unwrap()
            .unwrap_or_else(|error| panic!("the harness did not start: {error:?}"));
        timeout(SOON, session.prompt("look around"))
            .await
            .unwrap()
            .unwrap();
        session.stop().await.unwrap();
        fs::read_to_string(machine.workspace.path().join("snooped")).unwrap()
    }

    fn own_file(machine: &Machine) -> PathBuf {
        let own_file = machine.workspace.path().join("notes");
        fs::write(&own_file, "mine").unwrap();
        own_file
    }

    #[tokio::test]
    async fn an_agent_sees_no_planted_credential_or_variable_but_reads_its_own_workspace() {
        let machine = machine(|confinement| confinement);
        let launch = launch(&machine, &helper(), &own_file(&machine));
        assert_eq!(snooped(&machine, &launch).await, UNTOUCHED);
        assert!(machine.planted.path().join("credential").is_file());
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        fs::set_permissions(path, mode).unwrap();
    }

    fn link(path: &Path, to: impl AsRef<Path>) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(to, path).unwrap();
    }

    const STARTS_ITS_NODE: &str = "#!/bin/sh\nexec \"$(dirname \"$0\")/node\" \"$@\"\n";

    fn homebrew_package(prefix: &Path) -> PathBuf {
        let node = prefix.join("Cellar/helper/1/bin/roost_helper");
        fs::create_dir_all(node.parent().unwrap()).unwrap();
        fs::copy(helper(), &node).unwrap();
        link(&prefix.join("opt/helper"), "../Cellar/helper/1");
        let libexec = prefix.join("Cellar/plumage-fake/1/libexec");
        put(&libexec.join("harness"), STARTS_ITS_NODE);
        link(
            &libexec.join("node"),
            "../../../../opt/helper/bin/roost_helper",
        );
        link(&prefix.join("opt/plumage-fake"), "../Cellar/plumage-fake/1");
        prefix.join("opt/plumage-fake/libexec/harness")
    }

    fn linked_package(folder: &Path) -> PathBuf {
        let libexec = folder.join("libexec");
        put(&libexec.join("harness"), STARTS_ITS_NODE);
        link(&libexec.join("node"), helper());
        libexec.join("harness")
    }

    #[tokio::test]
    async fn a_packaged_harness_whose_program_links_out_of_its_own_folder_starts_and_works() {
        let machine = machine(|confinement| confinement);
        let own_file = own_file(&machine);
        let packages = TempDir::new().unwrap();
        let programs = [
            homebrew_package(&packages.path().join("homebrew")),
            linked_package(&packages.path().join("linked")),
        ];
        for program in programs {
            let launch = launch(&machine, &program, &own_file);
            assert_eq!(
                snooped(&machine, &launch).await,
                UNTOUCHED,
                "{}",
                program.display()
            );
            fs::remove_file(machine.workspace.path().join("snooped")).unwrap();
        }
    }

    #[tokio::test]
    async fn a_designer_reaches_its_roosts_socket_and_cannot_write_to_the_roosts_folder() {
        let machine = machine(|confinement| confinement);
        let roost = TempDir::new().unwrap();
        let kept = ["workspaces", "records", "run"];
        for folder in kept {
            fs::create_dir_all(roost.path().join(folder)).unwrap();
        }
        let socket = roost.path().join("run/ask.sock");
        let _listening = UnixListener::bind(&socket).unwrap();
        let mut launch = launch(&machine, &helper(), &own_file(&machine));
        launch.command = Some(CommandAccess {
            command: PlumageCommand {
                folder: helper().parent().unwrap().to_owned(),
                server: "http://127.0.0.1:9".to_owned(),
                home: roost.path().to_owned(),
                socket,
            },
            designer: "kite".parse().unwrap(),
            asked_by: None,
        });
        let said = snooped(&machine, &launch).await;
        assert_eq!(said, format!("{UNTOUCHED}\nsocket reached"));
        for folder in kept {
            let planted = roost.path().join(folder).join("planted");
            assert!(!planted.exists(), "{}", planted.display());
        }
    }

    fn checks(machine: &Machine) -> ShellChecks {
        let limits = CheckLimits {
            before_kill: Duration::from_millis(200),
            least_space: 0,
        };
        ShellChecks::new(limits, machine.confinement.clone())
    }

    async fn check(machine: &Machine, command: &str) -> CheckEnd {
        let person = ToolchainVariable::parse("PERSON_SET=yes").unwrap();
        let order = CheckOrder {
            command: command.parse().unwrap(),
            folder: machine.workspace.path().to_owned(),
            limit: SOON,
            toolchain: Toolchain::default().with_variables([person]),
        };
        let outcome = checks(machine).run(&order, Arc::new(())).await.unwrap();
        assert_eq!(
            outcome.end,
            CheckEnd::Exited(0),
            "{}",
            String::from_utf8_lossy(&outcome.printed)
        );
        outcome.end
    }

    #[tokio::test]
    async fn a_check_sees_no_planted_credential_or_variable_and_writes_in_its_folder() {
        let machine = machine(|confinement| confinement);
        let command = format!(
            "test ! -e '{}' && test -z \"${{PLANTED_SECRET+set}}\" && test \"$PERSON_SET\" = yes \
             && echo kept > inside",
            machine.credential.display()
        );
        check(&machine, &command).await;
        assert!(machine.workspace.path().join("inside").is_file());
    }

    #[tokio::test]
    async fn build_caches_last_between_checks_and_the_persons_programs_cannot_be_changed() {
        let person = TempDir::new().unwrap();
        let installed = person.path().join(".cargo/bin");
        put(&installed.join("cargo-tool"), "#!/bin/sh\n");
        let caches = TempDir::new().unwrap();
        let machine = machine(|confinement| {
            confinement
                .with_tools([installed.clone()])
                .with_caches(caches.path())
        });
        let first = format!(
            "test -x '{bin}/cargo-tool' && ! touch '{bin}/planted' 2>/dev/null \
             && ! echo changed >> '{bin}/cargo-tool' 2>/dev/null \
             && mkdir -p \"$CARGO_HOME/registry\" \"$PUB_CACHE/hosted\" \
             && echo kept > \"$CARGO_HOME/registry/index\" && echo kept > \"$PUB_CACHE/hosted/one\"",
            bin = installed.display()
        );
        check(&machine, &first).await;
        let second = "test \"$(cat \"$CARGO_HOME/registry/index\")\" = kept \
                      && test \"$(cat \"$PUB_CACHE/hosted/one\")\" = kept";
        check(&machine, second).await;
        assert!(caches.path().join("cargo/registry/index").is_file());
        assert!(caches.path().join("pub/hosted/one").is_file());
        assert!(!installed.join("planted").exists());
        let tool = fs::read_to_string(installed.join("cargo-tool")).unwrap();
        assert_eq!(tool, "#!/bin/sh\n");
    }
}
