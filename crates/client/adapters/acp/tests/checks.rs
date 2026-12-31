#[cfg(test)]
mod checks {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;
    use std::process::Command;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use plumage_client_acp::{AcpHarnesses, CheckLimits, Confinement, Limits, ShellChecks};
    use plumage_client_app::{
        CheckEnd, CheckOrder, CheckOutcome, CheckRunner, Harnesses, KnownProcess, RunCheckError,
        SandboxError, SaveRecordError, SessionMarker, SessionTrace, SessionWitness, Toolchain,
        ToolchainVariable,
    };
    use plumage_client_testing::{FakeSandbox, check_contract};
    use tempfile::TempDir;
    use tokio::time::timeout;

    const SOON: Duration = Duration::from_secs(30);
    const SHORT: Duration = Duration::from_secs(4);
    const LIMITS: CheckLimits = CheckLimits {
        before_kill: Duration::from_millis(200),
        least_space: 0,
    };

    fn unconfined() -> Confinement {
        Confinement::new(Arc::new(FakeSandbox::new()), "/nonexistent")
    }

    #[tokio::test]
    async fn a_check_starts_inside_the_policy_of_its_folder() {
        let folder = TempDir::new().unwrap();
        let sandbox = FakeSandbox::new();
        let checks = ShellChecks::new(LIMITS, Confinement::new(Arc::new(sandbox.clone()), "/home"));
        let order = order("true", folder.path(), SOON);
        checks.run(&order, Arc::new(())).await.unwrap();
        let policies = sandbox.wrapped();
        assert_eq!(policies.len(), 1);
        assert_eq!(policies[0].workspace, folder.path());
        assert_eq!(
            policies[0].harness_login,
            Vec::<plumage_client_app::OwnCopy>::new()
        );
    }

    #[tokio::test]
    async fn a_check_does_not_start_when_the_sandbox_cannot_confine_it() {
        let folder = TempDir::new().unwrap();
        let sandbox = FakeSandbox::new();
        sandbox.fail_next_wrap(SandboxError::Unsupported);
        let checks = ShellChecks::new(LIMITS, Confinement::new(Arc::new(sandbox), "/home"));
        let order = order("touch ran", folder.path(), SOON);
        let refused = checks.run(&order, Arc::new(())).await;
        assert!(matches!(
            refused,
            Err(RunCheckError::LimitNotApplied(SandboxError::Unsupported))
        ));
        assert!(!folder.path().join("ran").exists());
    }

    fn order(command: &str, folder: &Path, limit: Duration) -> CheckOrder {
        CheckOrder {
            command: command.parse().unwrap(),
            folder: folder.to_owned(),
            limit,
            toolchain: Toolchain::default(),
        }
    }

    async fn run(command: &str, folder: &Path, limit: Duration) -> CheckOutcome {
        let order = order(command, folder, limit);
        let checks = ShellChecks::new(LIMITS, unconfined());
        let ran = timeout(SOON, checks.run(&order, Arc::new(()))).await;
        ran.unwrap().unwrap()
    }

    fn is_running(pid_file: &Path) -> bool {
        let pid = fs::read_to_string(pid_file).unwrap();
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", pid.trim()])
            .output()
            .unwrap();
        let state = String::from_utf8(state.stdout).unwrap();
        !state.trim().is_empty() && !state.trim().starts_with('Z')
    }

    async fn until_written(file: &Path) {
        let started = Instant::now();
        while !fs::read_to_string(file).is_ok_and(|text| text.ends_with('\n')) {
            assert!(started.elapsed() < SOON);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn a_check_finds_a_tool_that_is_only_in_the_roosts_toolchain() {
        let home = TempDir::new().unwrap();
        let (tools, folder) = (home.path().join("shims"), home.path().join("checkout"));
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&tools).unwrap();
        let tool = tools.join("plumage-only-in-shims");
        fs::write(&tool, "#!/bin/sh\necho found by PATH\n").unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        let command = "plumage-only-in-shims";

        let without = run(command, &folder, SOON).await;
        assert_eq!(without.end, CheckEnd::Exited(127));

        let probe = ToolchainVariable::parse("TOOLCHAIN_PROBE=set by the roost").unwrap();
        let toolchain = Toolchain::new([tools]).unwrap().with_variables([probe]);
        let checks = ShellChecks::new(LIMITS, unconfined());
        let with_toolchain = |command| CheckOrder {
            toolchain: toolchain.clone(),
            ..order(command, &folder, SOON)
        };
        let found = timeout(SOON, checks.run(&with_toolchain(command), Arc::new(()))).await;
        let found = found.unwrap().unwrap();
        assert_eq!(found.end, CheckEnd::Exited(0));
        assert_eq!(found.printed, b"found by PATH\n");

        let roosts_own = timeout(SOON, checks.run(&with_toolchain("ls /"), Arc::new(()))).await;
        assert_eq!(roosts_own.unwrap().unwrap().end, CheckEnd::Exited(0));
        let probe = with_toolchain("test \"$TOOLCHAIN_PROBE\" = 'set by the roost'");
        let probed = timeout(SOON, checks.run(&probe, Arc::new(()))).await;
        assert_eq!(probed.unwrap().unwrap().end, CheckEnd::Exited(0));
    }

    #[tokio::test]
    async fn keeps_the_contract() {
        let folder = TempDir::new().unwrap();
        let kept = check_contract::run(
            &ShellChecks::new(LIMITS, unconfined()),
            folder.path(),
            SHORT,
        )
        .await;
        assert_eq!(kept, Ok(()));
    }

    #[tokio::test]
    async fn nothing_a_check_started_outlives_it() {
        let folder = TempDir::new().unwrap();
        let at = folder.path();
        let stubborn = "trap '' TERM HUP INT; echo $$ > \"$1\"; while :; do sleep 1; done";
        let script = format!("#!/bin/sh\n{stubborn}\n");
        fs::write(at.join("stubborn"), script).unwrap();
        for (command, limit, end) in [
            (
                "sh stubborn one & sleep 0.5; echo hi",
                SOON,
                CheckEnd::Exited(0),
            ),
            (
                "sh stubborn one & sleep 0.5; exit 4",
                SOON,
                CheckEnd::Exited(4),
            ),
            ("sh stubborn one", SHORT, CheckEnd::TimedOut),
            (
                "set -m; sh stubborn one & sleep 0.5",
                SOON,
                CheckEnd::Exited(0),
            ),
        ] {
            let outcome = run(command, at, limit).await;
            assert_eq!(outcome.end, end, "{command}");
            assert!(!is_running(&at.join("one")), "{command}");
            fs::remove_file(at.join("one")).unwrap();
        }
    }

    #[tokio::test]
    async fn endless_output_is_cut_to_its_end_and_does_not_block() {
        let folder = TempDir::new().unwrap();
        let outcome = run("yes plumage", folder.path(), SHORT).await;
        assert_eq!(outcome.end, CheckEnd::TimedOut);
        assert!(outcome.printed.len() <= 1 << 20);
        assert!(outcome.printed.len() > 1 << 19);

        let counted = "i=0; while [ $i -lt 30000 ]; do i=$((i+1)); echo \"line number $i of many, \
                       which is long enough to need cutting\"; done; exit 1";
        let outcome = run(counted, folder.path(), SOON).await;
        assert_eq!(outcome.end, CheckEnd::Exited(1));
        let printed = String::from_utf8_lossy(&outcome.printed);
        assert!(printed.contains("number 30000 of") && !printed.contains("number 1 of"));
    }

    #[tokio::test]
    async fn dropping_a_check_kills_it_at_once() {
        let folder = TempDir::new().unwrap();
        let pid = folder.path().join("pid");
        let order = order(
            "trap '' TERM; echo $$ > pid; while :; do sleep 1; done",
            folder.path(),
            SOON,
        );
        let checks = ShellChecks::new(LIMITS, unconfined());
        tokio::select! {
            ran = checks.run(&order, Arc::new(())) => panic!("{ran:?}"),
            () = until_written(&pid) => {}
        }
        assert!(!is_running(&pid));
    }

    #[derive(Debug, Default)]
    struct Notebook(Mutex<Option<SessionTrace>>);

    impl SessionWitness for Notebook {
        fn starting(&self, marker: &SessionMarker) -> Result<(), SaveRecordError> {
            *self.0.lock().unwrap() = Some(SessionTrace {
                marker: marker.clone(),
                processes: Vec::new(),
            });
            Ok(())
        }

        fn running(&self, processes: &[KnownProcess]) -> Result<(), SaveRecordError> {
            if let Some(trace) = self.0.lock().unwrap().as_mut() {
                trace.processes = processes.to_vec();
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn what_was_written_down_is_enough_to_end_a_check_from_elsewhere() {
        let folder = TempDir::new().unwrap();
        let pid = folder.path().join("pid");
        let order = order("echo $$ > pid; sleep 600", folder.path(), SOON * 2);
        let notebook = Arc::new(Notebook::default());
        let checks = ShellChecks::new(LIMITS, unconfined());
        let elsewhere = async {
            until_written(&pid).await;
            let trace = notebook.0.lock().unwrap().clone().unwrap();
            let limits = Limits {
                before_kill: LIMITS.before_kill,
                ..Limits::default()
            };
            AcpHarnesses::new(limits, unconfined())
                .end_traced(&trace)
                .await
                .unwrap();
            assert!(!is_running(&pid));
        };
        let witness = Arc::<Notebook>::clone(&notebook);
        let running = async { timeout(SOON, checks.run(&order, witness)).await.unwrap() };
        let (ran, ()) = tokio::join!(running, elsewhere);
        assert_eq!(ran.unwrap().end, CheckEnd::Killed);
    }

    #[tokio::test]
    async fn a_full_disk_is_not_a_failed_check() {
        let folder = TempDir::new().unwrap();
        let checks = ShellChecks::new(
            CheckLimits {
                least_space: u64::MAX,
                ..LIMITS
            },
            unconfined(),
        );
        let order = order("touch ran", folder.path(), SOON);
        let refused = checks.run(&order, Arc::new(())).await;
        assert!(matches!(refused, Err(RunCheckError::NoSpace { left }) if left > 0));
        assert!(!folder.path().join("ran").exists());
    }

    #[tokio::test]
    async fn a_check_that_ran_out_of_space_did_not_fail_the_work() {
        let folder = TempDir::new().unwrap();
        let checks = ShellChecks::new(LIMITS, unconfined());
        for says in ["No space left on device", "Disk quota exceeded"] {
            let order = order(&format!("echo '{says}' >&2; exit 1"), folder.path(), SOON);
            let ran = checks.run(&order, Arc::new(())).await;
            assert!(matches!(ran, Err(RunCheckError::NoSpace { .. })), "{says}");
        }
        let failed = order("echo 'a real failure'; exit 1", folder.path(), SOON);
        let ran = checks.run(&failed, Arc::new(())).await.unwrap();
        assert_eq!(ran.end, CheckEnd::Exited(1));
        let passed = order("echo 'no space left on device'", folder.path(), SOON);
        let ran = checks.run(&passed, Arc::new(())).await.unwrap();
        assert_eq!(ran.end, CheckEnd::Exited(0));
    }

    #[test]
    fn a_check_sees_only_the_variables_it_needs_and_those_the_person_set() {
        let test = std::env::current_exe().unwrap();
        let asked = Command::new(test)
            .args([
                "--exact",
                "checks::prints_its_variables",
                "--ignored",
                "--nocapture",
            ])
            .env("PLUMAGE_TOKEN", "s3cret")
            .env("PLANTED_SECRET", "hunter2")
            .env("LANG", "C.UTF-8")
            .output()
            .unwrap();
        assert!(asked.status.success(), "{asked:?}");
        let printed = String::from_utf8(asked.stdout).unwrap();
        for kept in ["LANG=C.UTF-8", "PERSON_SET=by the person", "PATH="] {
            assert!(
                printed.lines().any(|line| line.starts_with(kept)),
                "{printed}"
            );
        }
        for planted in ["s3cret", "PLUMAGE_TOKEN", "hunter2", "PLANTED_SECRET"] {
            assert!(!printed.contains(planted), "{printed}");
        }
    }

    #[tokio::test]
    #[ignore = "run by a_check_sees_only_the_variables_it_needs_and_those_the_person_set"]
    async fn prints_its_variables() {
        let folder = TempDir::new().unwrap();
        let person = ToolchainVariable::parse("PERSON_SET=by the person").unwrap();
        let order = CheckOrder {
            toolchain: Toolchain::default().with_variables([person]),
            ..order("env", folder.path(), SOON)
        };
        let checks = ShellChecks::new(LIMITS, unconfined());
        let outcome = timeout(SOON, checks.run(&order, Arc::new(())))
            .await
            .unwrap()
            .unwrap();
        println!("{}", String::from_utf8_lossy(&outcome.printed));
    }
}
