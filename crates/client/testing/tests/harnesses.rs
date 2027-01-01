#[cfg(test)]
mod harnesses {
    use std::path::PathBuf;
    use std::sync::Arc;

    use futures_executor::block_on;
    use plumage_client_app::{
        GitIdentity, HarnessDefinition, HarnessSession, Harnesses, InstructionChannel,
        KnownProcess, Limit, PermissionPolicy, PromptError, SandboxError, SaveRecordError,
        SessionLaunch, SessionMarker, SessionWitness, StartSessionError, StopSessionError,
        Toolchain, TurnEnd,
    };
    use plumage_client_testing::{
        FakeEnding, FakeHarnesses, FakeSandbox, FakeTurn, InjectedFault, harness_contract,
        login_needed,
    };
    use plumage_kernel::{Fault, UnixMillis};

    fn launch() -> SessionLaunch {
        SessionLaunch {
            harness: HarnessDefinition {
                name: "fake".to_owned(),
                command: "fake".to_owned(),
                args: Vec::new(),
                instructions: InstructionChannel::FirstPrompt,
                mode: None,
                mcp_tools: Vec::new(),
                tested: true,
                bundle: None,
                install: "install fake".to_owned(),
                login: "log in to fake".to_owned(),
                own_files: Vec::new(),
                login_files: Vec::new(),
                login_env: Vec::new(),
                login_keyring: None,
                build_env: Vec::new(),
                env: Vec::new(),
            },
            workspace: PathBuf::from("/workspace"),
            mcp_servers: Vec::new(),
            instructions: String::new(),
            model: None,
            mode: None,
            permissions: PermissionPolicy::AllowAll,
            resume: None,
            toolchain: Toolchain::default(),
            builds: true,
            identity: GitIdentity {
                name: "Test".to_owned(),
                email: "test@localhost".to_owned(),
            },
            command: None,
            mirrors: Vec::new(),
        }
    }

    #[test]
    fn the_fake_keeps_the_harness_contract() {
        let harnesses = FakeHarnesses::new();
        for (prompt, turn) in harness_contract::turns() {
            harnesses.on_prompt(prompt, turn);
        }
        assert_eq!(
            block_on(harness_contract::run(&harnesses, &launch())),
            Ok(())
        );
        assert_eq!(harnesses.running(), 0);
    }

    #[test]
    fn failures_can_be_injected() {
        let harnesses = FakeHarnesses::new();
        harnesses.fail_next_start(StartSessionError::LoginRequired(login_needed()));
        assert!(matches!(
            block_on(harnesses.start(&launch(), Arc::new(()))),
            Err(StartSessionError::LoginRequired(_))
        ));

        harnesses.on_prompt(
            "go",
            FakeTurn {
                events: Vec::new(),
                ending: FakeEnding::Fails("overloaded".to_owned()),
            },
        );
        let session = block_on(harnesses.start(&launch(), Arc::new(()))).unwrap();
        assert!(matches!(
            block_on(session.prompt("go")),
            Err(PromptError::Failed(reason)) if reason == "overloaded"
        ));

        harnesses.fail_next_stop(StopSessionError::StillRunning(vec![7]));
        assert!(matches!(
            block_on(session.stop_now()),
            Err(StopSessionError::StillRunning(pids)) if pids == [7]
        ));
        assert_eq!(harnesses.running(), 1);
        drop(session);
        assert_eq!(harnesses.running(), 0);
    }

    #[test]
    fn records_what_the_caller_did_and_when() {
        let harnesses = FakeHarnesses::new();
        let session = block_on(harnesses.start(&launch(), Arc::new(()))).unwrap();
        harnesses.set_now(UnixMillis::new(5_000));
        assert_eq!(session.last_activity(), UnixMillis::new(0));
        assert!(matches!(
            block_on(session.prompt("hello")),
            Ok(TurnEnd::Finished)
        ));
        assert_eq!(session.last_activity(), UnixMillis::new(5_000));
        assert_eq!(harnesses.prompts(), ["hello"]);
        assert_eq!(harnesses.launches(), [launch()]);
    }

    struct FullDisk;

    impl SessionWitness for FullDisk {
        fn starting(&self, _marker: &SessionMarker) -> Result<(), SaveRecordError> {
            Err(SaveRecordError::Unavailable(Fault::new(InjectedFault)))
        }

        fn running(&self, _processes: &[KnownProcess]) -> Result<(), SaveRecordError> {
            Ok(())
        }
    }

    #[test]
    fn a_session_nobody_could_find_again_is_not_started() {
        let started = block_on(FakeHarnesses::new().start(&launch(), Arc::new(FullDisk)));
        assert!(matches!(started, Err(StartSessionError::NotRecorded(_))));
    }

    #[test]
    fn a_limit_that_cannot_be_applied_stops_the_start() {
        let sandbox = FakeSandbox::new();
        let harnesses = FakeHarnesses::new();
        harnesses.confined_by(&sandbox);
        sandbox.fail_next(SandboxError::LimitNotApplied {
            limit: Limit::Workspace,
            reason: "no bubblewrap".to_owned(),
        });
        let refused = block_on(harnesses.start(&launch(), Arc::new(())));
        assert!(matches!(
            refused,
            Err(StartSessionError::LimitNotApplied(
                SandboxError::LimitNotApplied {
                    limit: Limit::Workspace,
                    ..
                }
            ))
        ));
        sandbox.fail_next(SandboxError::Unsupported);
        let unsupported = block_on(harnesses.start(&launch(), Arc::new(())));
        assert!(matches!(
            unsupported,
            Err(StartSessionError::LimitNotApplied(
                SandboxError::Unsupported
            ))
        ));
        assert_eq!(harnesses.running(), 0);
        assert!(block_on(harnesses.start(&launch(), Arc::new(()))).is_ok());
        assert_eq!(sandbox.confined()[0].workspace, PathBuf::from("/workspace"));
    }
}
