#[cfg(test)]
mod sessions {
    use std::fs::{read_dir, read_to_string};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use nix::sys::signal::kill;
    use nix::unistd::Pid;
    use plumage_client_acp::{AcpHarnesses, AcpSession, Confinement, Limits, shipped_definitions};
    use plumage_client_app::{
        EnvVar, GitIdentity, HarnessDefinition, HarnessEvent, HarnessSession, Harnesses,
        InstructionChannel, McpServer, McpToolMark, PermissionPolicy, PromptError, SandboxError,
        SessionId, SessionLaunch, StartSessionError, ToolKind, Toolchain, ToolchainVariable,
        TurnEnd, full_reason,
    };
    use plumage_client_testing::FakeSandbox;
    use plumage_client_testing::harness_contract::{self, WAIT, WORK};
    use plumage_kernel::TokenUsage;
    use serde_json::{Value, json};
    use tempfile::TempDir;
    use tokio::time::timeout;

    const LIMITS: Limits = Limits {
        start_up_call: Duration::from_secs(5),
        close: Duration::from_secs(1),
        before_kill: Duration::from_millis(200),
    };
    const SOON: Duration = Duration::from_secs(10);

    fn unconfined() -> Confinement {
        Confinement::new(Arc::new(FakeSandbox::new()), "/nonexistent")
    }

    #[tokio::test]
    async fn a_session_starts_inside_a_policy_with_its_workspace_login_and_tools() {
        let (workspace, home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        std::fs::write(home.path().join(".fake-login"), "x").unwrap();
        let mut launch = launch(&workspace, &[]);
        launch.harness.own_files = vec![".fake-login".to_owned(), ".missing".to_owned()];
        let sandbox = FakeSandbox::new();
        let confinement = Confinement::new(Arc::new(sandbox.clone()), home.path());
        let session = AcpHarnesses::new(LIMITS, confinement)
            .start(&launch, Arc::new(()))
            .await
            .unwrap();
        session.stop().await.unwrap();
        let policies = sandbox.wrapped();
        assert_eq!(policies.len(), 1);
        assert_eq!(policies[0].workspace, workspace.path());
        let persons: Vec<&Path> = policies[0]
            .harness_login
            .iter()
            .map(|own| own.person.as_path())
            .collect();
        assert_eq!(persons, [home.path().join(".fake-login")]);
        let program = Path::new(env!("CARGO_BIN_EXE_fake-harness"));
        assert!(
            policies[0]
                .tools
                .contains(&program.parent().unwrap().to_path_buf())
        );
    }

    #[tokio::test]
    async fn a_session_does_not_start_when_the_sandbox_cannot_confine_it() {
        let workspace = TempDir::new().unwrap();
        let sandbox = FakeSandbox::new();
        sandbox.fail_next_wrap(SandboxError::Unsupported);
        let confinement = Confinement::new(Arc::new(sandbox), "/nonexistent");
        let refused = AcpHarnesses::new(LIMITS, confinement)
            .start(&launch(&workspace, &[]), Arc::new(()))
            .await;
        assert!(matches!(
            refused,
            Err(StartSessionError::LimitNotApplied(
                SandboxError::Unsupported
            ))
        ));
        assert!(!workspace.path().join("received.jsonl").exists());
    }

    fn launch(workspace: &TempDir, behaviour: &[&str]) -> SessionLaunch {
        SessionLaunch {
            harness: HarnessDefinition {
                name: "fake".to_owned(),
                command: env!("CARGO_BIN_EXE_fake-harness").to_owned(),
                args: behaviour.iter().map(|arg| (*arg).to_owned()).collect(),
                instructions: InstructionChannel::SystemPrompt,
                mode: None,
                mcp_tools: vec![McpToolMark {
                    at: "/name".to_owned(),
                    is: "mcp__{server}__{tool}".to_owned(),
                }],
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
            workspace: workspace.path().to_owned(),
            mcp_servers: vec![McpServer {
                name: "plumage".to_owned(),
                command: "plumage-mcp".to_owned(),
                args: vec!["--stdio".to_owned()],
                env: vec![EnvVar {
                    name: "PLUMAGE_TOKEN".to_owned(),
                    value: "t0ken".to_owned(),
                }],
                always_allowed: true,
            }],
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
            command: None,
            mirrors: Vec::new(),
        }
    }

    async fn start(launch: &SessionLaunch) -> Result<AcpSession, StartSessionError> {
        timeout(
            SOON,
            AcpHarnesses::new(LIMITS, unconfined()).start(launch, Arc::new(())),
        )
        .await
        .unwrap()
    }

    async fn failure(launch: &SessionLaunch) -> StartSessionError {
        start(launch)
            .await
            .map(|session| session.id().clone())
            .unwrap_err()
    }

    fn received(workspace: &Path, method: &str) -> Vec<Value> {
        read_to_string(workspace.join("received.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|message| message["method"] == method)
            .map(|message| message["params"].clone())
            .collect()
    }

    fn stubborn_children(workspace: &TempDir) -> Vec<Pid> {
        read_dir(workspace.path().join("pids"))
            .unwrap()
            .map(|file| {
                let pid = read_to_string(file.unwrap().path()).unwrap();
                Pid::from_raw(pid.parse().unwrap())
            })
            .collect()
    }

    fn assert_gone(pids: &[Pid]) {
        let deadline = Instant::now() + Duration::from_secs(2);
        while pids.iter().any(|pid| kill(*pid, None).is_ok()) {
            assert!(Instant::now() < deadline, "{pids:?} are still running");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[tokio::test]
    async fn keeps_the_harness_contract() {
        let workspace = TempDir::new().unwrap();
        let launch = launch(&workspace, &[]);
        assert_eq!(
            harness_contract::run(&AcpHarnesses::new(LIMITS, unconfined()), &launch).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn keeps_the_contract_through_garbage_and_unknown_messages() {
        let workspace = TempDir::new().unwrap();
        let launch = launch(&workspace, &["clutter"]);
        assert_eq!(
            harness_contract::run(&AcpHarnesses::new(LIMITS, unconfined()), &launch).await,
            Ok(())
        );
    }

    #[tokio::test]
    async fn opens_the_session_in_the_workspace_with_its_servers_model_and_mode() {
        let workspace = TempDir::new().unwrap();
        let session = start(&SessionLaunch {
            instructions: "You are a builder.".to_owned(),
            model: Some("large".to_owned()),
            mode: Some("auto".to_owned()),
            ..launch(&workspace, &[])
        })
        .await
        .unwrap();

        let opened = received(workspace.path(), "session/new");
        assert_eq!(
            opened,
            [json!({
                "cwd": workspace.path(),
                "mcpServers": [{
                    "name": "plumage",
                    "command": "plumage-mcp",
                    "args": ["--stdio"],
                    "env": [{ "name": "PLUMAGE_TOKEN", "value": "t0ken" }],
                }],
                "systemPrompt": {
                    "mode": "append",
                    "content": [{ "type": "text", "text": "You are a builder." }],
                },
            })]
        );
        let id = session.id().as_str();
        assert_eq!(
            received(workspace.path(), "session/set_config_option"),
            [
                json!({ "sessionId": id, "configId": "llm", "value": "large" }),
                json!({ "sessionId": id, "configId": "mode", "value": "auto" }),
            ]
        );
    }

    #[tokio::test]
    async fn only_a_build_gets_the_settings_that_let_codex_write_its_git_folder() {
        let codex = shipped_definitions()
            .unwrap()
            .into_iter()
            .find(|harness| harness.name == "codex")
            .unwrap();
        let writable_git =
            r#"CODEX_CONFIG={"sandbox_workspace_write":{"writable_roots":[".git"]}}"#;
        for builds in [true, false] {
            let workspace = TempDir::new().unwrap();
            let mut launch = launch(&workspace, &["environment"]);
            launch.harness.build_env = codex.build_env.clone();
            launch.builds = builds;
            let session = start(&launch).await.unwrap();
            session.stop().await.unwrap();

            let environment = read_to_string(workspace.path().join("environment")).unwrap();
            let has_it = environment.lines().any(|line| line == writable_git);
            assert_eq!(has_it, builds, "{environment}");
        }
    }

    #[tokio::test]
    async fn no_session_keeps_notes_that_a_later_verifier_would_start_with() {
        let claude = shipped_definitions()
            .unwrap()
            .into_iter()
            .find(|harness| harness.name == "claude")
            .unwrap();
        for builds in [true, false] {
            let workspace = TempDir::new().unwrap();
            let mut launch = launch(&workspace, &["environment"]);
            launch.harness.env = claude.env.clone();
            launch.builds = builds;
            let session = start(&launch).await.unwrap();
            session.stop().await.unwrap();

            let environment = read_to_string(workspace.path().join("environment")).unwrap();
            assert!(
                environment
                    .lines()
                    .any(|line| line == "CLAUDE_CODE_DISABLE_AUTO_MEMORY=1"),
                "{environment}"
            );
        }
    }

    #[test]
    fn a_session_sees_only_the_variables_it_needs_and_those_the_person_set() {
        let workspace = TempDir::new().unwrap();
        let test = std::env::current_exe().unwrap();
        let asked = std::process::Command::new(test)
            .args([
                "--exact",
                "sessions::writes_its_variables",
                "--ignored",
                "--nocapture",
            ])
            .env("WRITE_VARIABLES_IN", workspace.path())
            .env("PLANTED_SECRET", "hunter2")
            .env("FAKE_LOGIN", "logged in")
            .env("LANG", "C.UTF-8")
            .output()
            .unwrap();
        assert!(asked.status.success(), "{asked:?}");
        let written = read_to_string(workspace.path().join("environment")).unwrap();
        let has = |line: &str| written.lines().any(|written| written == line);
        for kept in ["LANG=C.UTF-8", "FAKE_LOGIN=logged in", "PERSON_SET=yes"] {
            assert!(has(kept), "{kept}: {written}");
        }
        assert!(!written.contains("hunter2"), "{written}");
        assert!(!written.contains("WRITE_VARIABLES_IN"), "{written}");
    }

    #[tokio::test]
    #[ignore = "run by a_session_sees_only_the_variables_it_needs_and_those_the_person_set"]
    async fn writes_its_variables() {
        let folder = std::env::var_os("WRITE_VARIABLES_IN").unwrap();
        let workspace = TempDir::new().unwrap();
        let mut launch = launch(&workspace, &["environment"]);
        launch.workspace = folder.into();
        launch.harness.login_env = vec!["FAKE_LOGIN".to_owned()];
        let person = ToolchainVariable::parse("PERSON_SET=yes").unwrap();
        launch.toolchain = Toolchain::default().with_variables([person]);
        let session = start(&launch).await.unwrap();
        session.stop().await.unwrap();
    }

    #[tokio::test]
    async fn uses_the_definition_s_mode_and_the_older_way_to_set_it() {
        let workspace = TempDir::new().unwrap();
        let mut launch = launch(&workspace, &["modes-only"]);
        launch.harness.mode = Some("auto".to_owned());
        let session = start(&launch).await.unwrap();
        assert_eq!(
            received(workspace.path(), "session/set_mode"),
            [json!({ "sessionId": session.id().as_str(), "modeId": "auto" })]
        );
    }

    #[tokio::test]
    async fn puts_instructions_in_front_of_the_first_prompt_when_there_is_no_other_way() {
        for (behaviour, channel) in [
            ("bare", InstructionChannel::SystemPrompt),
            ("", InstructionChannel::FirstPrompt),
        ] {
            let workspace = TempDir::new().unwrap();
            let mut launch = launch(&workspace, &[behaviour]);
            launch.harness.instructions = channel;
            launch.instructions = "You are a builder.".to_owned();
            let session = start(&launch).await.unwrap();
            session.prompt("one").await.unwrap();
            session.prompt("two").await.unwrap();

            let opened = received(workspace.path(), "session/new");
            assert_eq!(opened[0].get("systemPrompt"), None);
            let prompts: Vec<Value> = received(workspace.path(), "session/prompt")
                .iter()
                .map(|params| params["prompt"][0]["text"].clone())
                .collect();
            assert_eq!(prompts, ["You are a builder.\n\none", "two"]);
        }
    }

    #[tokio::test]
    async fn sends_instructions_through_a_vendor_extension() {
        let workspace = TempDir::new().unwrap();
        let mut launch = launch(&workspace, &[]);
        launch.harness.instructions = InstructionChannel::MetaExtension {
            vendor: "antigravity".to_owned(),
        };
        launch.instructions = "You are a builder.".to_owned();
        start(&launch).await.unwrap();
        assert_eq!(
            received(workspace.path(), "session/new")[0]["_meta"],
            json!({ "antigravity": { "systemPrompt": { "append": "You are a builder." } } })
        );
    }

    #[tokio::test]
    async fn refuses_a_workspace_that_is_not_an_absolute_directory() {
        let workspace = TempDir::new().unwrap();
        for bad in [workspace.path().join("missing"), "relative".into()] {
            let launch = SessionLaunch {
                workspace: bad.clone(),
                ..launch(&workspace, &[])
            };
            assert!(matches!(
                failure(&launch).await,
                StartSessionError::BadWorkspace(path) if path == bad
            ));
        }
    }

    #[tokio::test]
    async fn says_when_the_command_does_not_exist() {
        let workspace = TempDir::new().unwrap();
        let mut launch = launch(&workspace, &[]);
        launch.harness.command = "no-such-harness".to_owned();
        assert!(matches!(
            failure(&launch).await,
            StartSessionError::Missing(missing) if missing.install == "install fake"
        ));
        launch.harness.command = "/no/such/harness".to_owned();
        let failure = failure(&launch).await;
        assert!(matches!(
            &failure,
            StartSessionError::CannotLaunch { command, .. } if command == "/no/such/harness"
        ));
        assert!(full_reason(&failure).contains("No such file"));
    }

    #[tokio::test]
    async fn a_session_ends_when_its_program_is_removed_by_an_upgrade() {
        let workspace = TempDir::new().unwrap();
        let mut launch = launch(&workspace, &[]);
        let program = workspace.path().join("harness");
        std::fs::copy(&launch.harness.command, &program).unwrap();
        launch.harness.command = program.to_str().unwrap().to_owned();
        let session = start(&launch).await.unwrap();
        assert!(matches!(session.prompt(WORK).await, Ok(TurnEnd::Finished)));
        let remove = async { std::fs::remove_file(&program).unwrap() };
        let (end, ()) = tokio::join!(timeout(SOON, session.prompt(WAIT)), remove);
        assert!(matches!(end, Ok(Err(PromptError::HarnessGone))));
        session.stop_now().await.unwrap();
    }

    #[tokio::test]
    async fn reports_the_last_words_of_a_harness_that_exits_while_starting() {
        let workspace = TempDir::new().unwrap();
        assert!(matches!(
            failure(&launch(&workspace, &["exits-at-start"])).await,
            StartSessionError::Exited { last_words } if last_words == "no licence found"
        ));
    }

    #[tokio::test]
    async fn gives_up_on_a_harness_that_is_silent_and_leaves_nothing_behind() {
        let quick = AcpHarnesses::new(
            Limits {
                start_up_call: Duration::from_millis(500),
                ..LIMITS
            },
            unconfined(),
        );
        let workspace = TempDir::new().unwrap();
        let silent = quick
            .start(&launch(&workspace, &["silent-at-start"]), Arc::new(()))
            .await;
        assert!(matches!(silent, Err(StartSessionError::TimedOut)));

        let halfway = quick
            .start(&launch(&workspace, &["silent-when-opening"]), Arc::new(()))
            .await;
        assert!(matches!(halfway, Err(StartSessionError::TimedOut)));
        assert_gone(&stubborn_children(&workspace));
    }

    #[tokio::test]
    async fn leaves_nothing_behind_when_starting_is_abandoned() {
        let workspace = TempDir::new().unwrap();
        let launch = launch(&workspace, &["silent-when-opening"]);
        let harnesses = AcpHarnesses::new(LIMITS, unconfined());
        let pid_file = workspace.path().join("pids/orphan");
        tokio::select! {
            started = harnesses.start(&launch, Arc::new(())) => panic!("{:?}", started.map(|_| ())),
            () = async {
                while !pid_file.is_file() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            } => {}
        }
        assert_gone(&stubborn_children(&workspace));
    }

    #[tokio::test]
    async fn names_each_reason_a_harness_refuses_to_start() {
        let workspace = TempDir::new().unwrap();
        assert!(matches!(
            failure(&launch(&workspace, &["logged-out"])).await,
            StartSessionError::LoginRequired(needed) if needed.login == "log in to fake"
        ));
        assert!(matches!(
            failure(&launch(&workspace, &["old-protocol"])).await,
            StartSessionError::Misbehaved(_)
        ));
        assert!(matches!(
            failure(&launch(&workspace, &["forgets-session-id"])).await,
            StartSessionError::Misbehaved(_)
        ));
        let resuming = SessionLaunch {
            resume: Some(SessionId::new("session-1")),
            ..launch(&workspace, &["bare"])
        };
        assert!(matches!(
            failure(&resuming).await,
            StartSessionError::CannotResume
        ));
        let forgotten = SessionLaunch {
            harness: launch(&workspace, &[]).harness,
            ..resuming
        };
        assert!(matches!(
            failure(&forgotten).await,
            StartSessionError::Refused(reason) if reason == "Resource not found"
        ));
    }

    #[tokio::test]
    async fn names_the_model_or_mode_a_harness_refuses() {
        let workspace = TempDir::new().unwrap();
        for behaviour in ["", "bare"] {
            let model = SessionLaunch {
                model: Some("impossible".to_owned()),
                ..launch(&workspace, &[behaviour])
            };
            assert!(matches!(
                failure(&model).await,
                StartSessionError::ModelRefused { model, .. } if model == "impossible"
            ));
            let mode = SessionLaunch {
                mode: Some("impossible".to_owned()),
                ..launch(&workspace, &[behaviour])
            };
            assert!(matches!(
                failure(&mode).await,
                StartSessionError::ModeRefused { mode, .. } if mode == "impossible"
            ));
        }
    }

    #[tokio::test]
    async fn reports_how_each_turn_ended() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        for (reason, expected) in [
            ("end_turn", TurnEnd::Finished),
            ("max_tokens", TurnEnd::OutOfTokens),
            ("max_turn_requests", TurnEnd::OutOfRequests),
            ("refusal", TurnEnd::Refused),
            ("cancelled", TurnEnd::Cancelled),
        ] {
            assert!(matches!(
                session.prompt(&format!("end {reason}")).await,
                Ok(end) if end == expected
            ));
        }
        assert!(matches!(
            session.prompt("end wandered_off").await,
            Err(PromptError::Misbehaved(_))
        ));
        assert!(matches!(
            session.prompt("fail quota exceeded").await,
            Err(PromptError::Failed(reason)) if reason == "quota exceeded"
        ));
        assert!(matches!(
            session.prompt("fail Usage limit reached, resets at 5pm").await,
            Err(PromptError::UsageLimit(said)) if said.contains("resets at 5pm")
        ));
        assert!(matches!(
            session
                .prompt("fail Individual quota reached. Resets in 2h30m16s")
                .await,
            Err(PromptError::UsageLimit(said)) if said.contains("Resets in 2h30m16s")
        ));
        assert!(matches!(
            session.prompt("log-out").await,
            Err(PromptError::LoginRequired(needed)) if needed.harness == "fake"
        ));
        assert!(matches!(session.prompt(WORK).await, Ok(TurnEnd::Finished)));
    }

    #[tokio::test]
    async fn adds_up_the_tokens_the_harness_reports_and_reports_none_it_did_not() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        assert_eq!(session.usage(), None);

        assert!(matches!(
            session.prompt("end end_turn").await,
            Ok(TurnEnd::Finished)
        ));
        assert_eq!(session.usage(), None);

        assert!(matches!(
            session.prompt("spend 100 20 7").await,
            Ok(TurnEnd::Finished)
        ));
        assert!(matches!(
            session.prompt("spend 1 2 3").await,
            Ok(TurnEnd::Finished)
        ));
        assert!(matches!(
            session.prompt("end end_turn").await,
            Ok(TurnEnd::Finished)
        ));
        assert_eq!(
            session.usage(),
            Some(TokenUsage {
                input: 101,
                output: 22,
                cache_read: 10,
                cache_write: 0,
            })
        );
    }

    #[tokio::test]
    async fn a_silent_turn_stays_open_until_the_caller_stops_it() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        let before = session.last_activity();
        let silent = timeout(
            Duration::from_millis(300),
            session.prompt("ignore-everything"),
        );
        assert!(silent.await.is_err());
        assert!(matches!(
            session.prompt(WORK).await,
            Err(PromptError::TurnInProgress)
        ));
        let prompted = session.last_activity();
        assert!(prompted >= before);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(session.last_activity(), prompted);
        session.stop().await.unwrap();
        assert!(matches!(
            session.prompt(WORK).await,
            Err(PromptError::HarnessGone)
        ));
    }

    #[tokio::test]
    async fn thoughts_arrive_as_thoughts_in_each_shape_a_harness_sends_them() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        session.prompt("think").await.unwrap();
        for shape in ["one ", "two ", "three"] {
            assert_eq!(
                session.next_event().await,
                Some(HarnessEvent::Thought(shape.to_owned()))
            );
        }
    }

    #[tokio::test]
    async fn a_harness_that_closes_its_output_ends_the_turn() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        let end = timeout(SOON, session.prompt("close-output")).await.unwrap();
        assert!(matches!(end, Err(PromptError::HarnessGone)));
    }

    #[tokio::test]
    async fn a_child_holding_the_output_open_does_not_hide_that_the_harness_exited() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        let end = timeout(SOON, session.prompt("leave-child own-group"))
            .await
            .unwrap();
        assert!(matches!(end, Err(PromptError::HarnessGone)));
        drop(session);
        assert_gone(&stubborn_children(&workspace));
    }

    #[tokio::test]
    async fn activity_moves_on_with_updates_that_are_not_events() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &["clutter"])).await.unwrap();
        let before = session.last_activity();
        tokio::time::sleep(Duration::from_millis(20)).await;
        session.prompt("anything").await.unwrap();
        assert!(session.last_activity() > before);
    }

    const OPTIONS: &str = r#"[{"optionId":"always","kind":"allow_always"},{"optionId":"yes","kind":"allow_once"},{"optionId":"no","kind":"reject_once"}]"#;

    async fn asked(session: &AcpSession, earlier: &Value, call: &Value) -> String {
        let request =
            format!("ask {{\"earlier\":{earlier},\"toolCall\":{call},\"options\":{OPTIONS}}}");
        session.prompt(&request).await.unwrap();
        let answer = loop {
            if let HarnessEvent::Text(answer) = session.next_event().await.unwrap() {
                break answer;
            }
        };
        let answer: Value = serde_json::from_str(&answer).unwrap();
        answer["outcome"]["optionId"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn answers_permission_requests_by_policy_except_for_plumage_tools() {
        let workspace = TempDir::new().unwrap();
        let session = start(&SessionLaunch {
            permissions: PermissionPolicy::AllowOnly(vec![ToolKind::Read]),
            ..launch(&workspace, &[])
        })
        .await
        .unwrap();

        let whoami = json!({ "toolCallId": "1", "name": "mcp__plumage__whoami", "kind": "other" });
        assert_eq!(asked(&session, &Value::Null, &whoami).await, "yes");
        let read = json!({ "toolCallId": "2", "title": "Read a.rs", "kind": "read" });
        assert_eq!(asked(&session, &Value::Null, &read).await, "yes");
        let submit = json!({ "toolCallId": "4", "name": "mcp__plumage__submit", "title": "plumage: submit" });
        assert_eq!(
            asked(&session, &submit, &json!({ "toolCallId": "4" })).await,
            "yes"
        );
        assert_eq!(
            asked(&session, &submit, &json!({ "toolCallId": "5" })).await,
            "no"
        );
        let shell = json!({ "toolCallId": "3", "name": "Bash", "title": "mcp__plumage__whoami", "kind": "execute", "rawInput": { "command": "mcp__plumage__whoami" } });
        assert_eq!(asked(&session, &Value::Null, &shell).await, "no");
    }

    #[tokio::test]
    async fn refuses_permission_once_a_turn_is_being_cancelled() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        let request = format!("ask {{\"toolCall\":{{}},\"options\":{OPTIONS}}}");
        let (end, ()) = tokio::join!(session.prompt(&request), async {
            session.cancel();
        });
        assert!(matches!(end, Ok(TurnEnd::Finished)));
        assert!(matches!(
            session.next_event().await,
            Some(HarnessEvent::Text(answer)) if answer == r#"{"outcome":{"outcome":"cancelled"}}"#
        ));
    }

    #[tokio::test]
    async fn answers_requests_it_does_not_know_with_an_error() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        session.prompt("request fs/read_text_file").await.unwrap();
        assert!(matches!(
            session.next_event().await,
            Some(HarnessEvent::Text(answer)) if answer.contains("-32601")
        ));
    }

    const EVERY_KIND: &str = "spawn child own-group orphan scrubbed";

    #[tokio::test]
    async fn stopping_ends_children_that_ignore_signals_or_left_their_group() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        session.prompt(EVERY_KIND).await.unwrap();
        let children = stubborn_children(&workspace);
        assert_eq!(children.len(), 4);
        assert!(children.iter().all(|pid| kill(*pid, None).is_ok()));

        session.stop_now().await.unwrap();
        assert_gone(&children);
    }

    #[tokio::test]
    async fn dropping_a_session_ends_every_process() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        session.prompt(EVERY_KIND).await.unwrap();
        let children = stubborn_children(&workspace);
        assert_eq!(children.len(), 4);
        drop(session);
        assert_gone(&children);
    }

    #[tokio::test]
    async fn children_outliving_a_crashed_harness_are_still_ended() {
        let workspace = TempDir::new().unwrap();
        let session = start(&launch(&workspace, &[])).await.unwrap();
        session
            .prompt("spawn child own-group orphan")
            .await
            .unwrap();
        let end = session.prompt(harness_contract::CRASH).await;
        assert!(matches!(end, Err(PromptError::HarnessGone)));
        let children = stubborn_children(&workspace);
        session.stop_now().await.unwrap();
        assert_gone(&children);
    }

    #[tokio::test]
    async fn stopping_one_session_leaves_others_alone() {
        let (here, there) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let stopped = start(&launch(&here, &[])).await.unwrap();
        let kept = start(&launch(&there, &[])).await.unwrap();
        kept.prompt("spawn orphan").await.unwrap();
        stopped.stop_now().await.unwrap();
        assert!(
            stubborn_children(&there)
                .iter()
                .all(|pid| kill(*pid, None).is_ok())
        );
        assert!(matches!(kept.prompt(WORK).await, Ok(TurnEnd::Finished)));
        kept.stop_now().await.unwrap();
        assert_gone(&stubborn_children(&there));
    }

    #[tokio::test]
    async fn the_caller_can_watch_and_cancel_from_another_task() {
        let workspace = TempDir::new().unwrap();
        let session = std::sync::Arc::new(start(&launch(&workspace, &[])).await.unwrap());
        let watching = tokio::spawn({
            let session = std::sync::Arc::clone(&session);
            async move {
                let event = session.next_event().await;
                session.cancel();
                event
            }
        });
        let end = timeout(SOON, session.prompt(WAIT)).await.unwrap();
        assert!(matches!(end, Ok(TurnEnd::Cancelled)));
        assert_eq!(
            watching.await.unwrap(),
            Some(HarnessEvent::Text("waiting".to_owned()))
        );
    }

    #[test]
    fn every_shipped_definition_names_its_mcp_tools_by_server() {
        for harness in shipped_definitions().unwrap() {
            assert!(
                harness
                    .mcp_tools
                    .iter()
                    .all(|mark| mark.is.contains("{server}")),
                "{}",
                harness.name
            );
        }
    }
}
