#[cfg(test)]
#[cfg(target_os = "macos")]
mod confinement {
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;

    use plumage_client_app::{Limit, OwnCopy, Sandbox, SandboxError, SandboxPolicy};
    use plumage_client_seatbelt::Seatbelt;

    const MISSING: &str = "these tests need macOS's /usr/bin/sandbox-exec";

    fn available() -> Seatbelt {
        let seatbelt = Seatbelt::found().unwrap_or_else(|_| panic!("{MISSING}"));
        let home = tempfile::tempdir().expect("home");
        if let Err(error) = seatbelt.confine(&policy(home.path())) {
            panic!("{MISSING}, which did not start: {error}");
        }
        seatbelt
    }

    fn policy(workspace: &Path) -> SandboxPolicy {
        SandboxPolicy {
            workspace: workspace.to_path_buf(),
            build_output: Vec::new(),
            harness_login: Vec::new(),
            tools: Vec::new(),
            changing_tools: Vec::new(),
            mirrors: Vec::new(),
        }
    }

    fn shell(seatbelt: &Seatbelt, policy: &SandboxPolicy, script: &str) -> bool {
        let arguments: Vec<OsString> = vec!["-c".into(), script.into()];
        seatbelt
            .command(policy, "/bin/sh", &arguments)
            .expect("command")
            .status()
            .expect("run")
            .success()
    }

    #[test]
    fn cannot_read_credentials_outside_the_workspace() {
        let seatbelt = available();
        let outside = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).expect("outside");
        let secret = outside.path().join("credentials");
        fs::write(&secret, "token").expect("secret");
        let workspace = tempfile::tempdir().expect("workspace");
        let policy = policy(workspace.path());

        assert!(!shell(
            &seatbelt,
            &policy,
            &format!("cat {}", secret.display())
        ));
    }

    #[test]
    fn cannot_write_outside_the_workspace() {
        let seatbelt = available();
        let outside = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).expect("outside");
        let target = outside.path().join("escaped");
        let workspace = tempfile::tempdir().expect("workspace");
        let policy = policy(workspace.path());

        shell(
            &seatbelt,
            &policy,
            &format!("echo x > {}", target.display()),
        );

        assert!(!target.exists());
    }

    #[test]
    fn can_write_inside_the_workspace() {
        let seatbelt = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let policy = policy(workspace.path());

        assert!(shell(&seatbelt, &policy, "echo x > inside"));

        assert!(workspace.path().join("inside").exists());
    }

    #[test]
    fn can_write_build_output_and_read_login_and_tools() {
        let seatbelt = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let output = tempfile::tempdir().expect("output");
        let login = tempfile::tempdir().expect("login");
        let tools = tempfile::tempdir().expect("tools");
        fs::write(login.path().join("session"), "x").expect("session");
        fs::write(tools.path().join("tool"), "x").expect("tool");
        let mut policy = policy(workspace.path());
        policy.build_output.push(output.path().to_path_buf());
        policy.harness_login.push(OwnCopy {
            person: login.path().to_path_buf(),
            copy: login.path().join("copy"),
        });
        policy.tools.push(tools.path().to_path_buf());

        let script = format!(
            "echo x > {out}/built && cat {login}/session && cat {tools}/tool && ! echo y > {tools}/new",
            out = output.path().display(),
            login = login.path().display(),
            tools = tools.path().display(),
        );

        assert!(shell(&seatbelt, &policy, &script));
        assert!(output.path().join("built").exists());
    }

    #[test]
    fn relative_paths_are_a_limit_not_applied() {
        let seatbelt = available();
        let mut policy = policy(Path::new("/tmp"));
        policy.tools.push("relative".into());

        let refused = seatbelt.confine(&policy);

        assert!(matches!(
            refused,
            Err(SandboxError::LimitNotApplied {
                limit: Limit::Tools,
                ..
            })
        ));
    }
}
