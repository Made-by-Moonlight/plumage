#[cfg(test)]
#[cfg(target_os = "linux")]
mod confinement {
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;

    use plumage_client_app::{Limit, Sandbox, SandboxError, SandboxPolicy};
    use plumage_client_bubblewrap::Bubblewrap;

    const MISSING: &str = "these tests need bubblewrap: install the bubblewrap package, so that \
                           bwrap is on the PATH, and allow unprivileged user namespaces";

    fn available() -> Bubblewrap {
        let bubblewrap = Bubblewrap::found().unwrap_or_else(|_| panic!("{MISSING}"));
        let home = tempfile::tempdir().expect("home");
        if let Err(error) = bubblewrap.confine(&policy(home.path())) {
            panic!("{MISSING}; bubblewrap did not start: {error}");
        }
        bubblewrap
    }

    fn policy(workspace: &Path) -> SandboxPolicy {
        SandboxPolicy {
            workspace: workspace.to_path_buf(),
            build_output: Vec::new(),
            harness_login: Vec::new(),
            tools: Vec::new(),
        }
    }

    fn shell(bubblewrap: &Bubblewrap, policy: &SandboxPolicy, script: &str) -> bool {
        let arguments: Vec<OsString> = vec!["-c".into(), script.into()];
        bubblewrap
            .command(policy, "/bin/sh", &arguments)
            .expect("command")
            .status()
            .expect("run")
            .success()
    }

    #[test]
    fn cannot_read_credentials_outside_the_workspace() {
        let bubblewrap = available();
        let outside = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).expect("outside");
        let secret = outside.path().join("credentials");
        fs::write(&secret, "token").expect("secret");
        let workspace = tempfile::tempdir().expect("workspace");
        let policy = policy(workspace.path());

        assert!(!shell(
            &bubblewrap,
            &policy,
            &format!("cat {}", secret.display())
        ));
    }

    #[test]
    fn cannot_write_outside_the_workspace() {
        let bubblewrap = available();
        let outside = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).expect("outside");
        let target = outside.path().join("escaped");
        let workspace = tempfile::tempdir().expect("workspace");
        let policy = policy(workspace.path());

        shell(
            &bubblewrap,
            &policy,
            &format!("echo x > {}", target.display()),
        );

        assert!(!target.exists());
    }

    #[test]
    fn can_write_inside_the_workspace() {
        let bubblewrap = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let policy = policy(workspace.path());

        assert!(shell(&bubblewrap, &policy, "echo x > inside"));

        assert!(workspace.path().join("inside").exists());
    }

    #[test]
    fn can_write_build_output_and_read_login_and_tools() {
        let bubblewrap = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let output = tempfile::tempdir().expect("output");
        let login = tempfile::tempdir().expect("login");
        let tools = tempfile::tempdir().expect("tools");
        fs::write(login.path().join("session"), "x").expect("session");
        fs::write(tools.path().join("tool"), "x").expect("tool");
        let mut policy = policy(workspace.path());
        policy.build_output.push(output.path().to_path_buf());
        policy.harness_login.push(login.path().to_path_buf());
        policy.tools.push(tools.path().to_path_buf());

        let script = format!(
            "echo x > {out}/built && cat {login}/session && cat {tools}/tool && ! echo y > {tools}/new",
            out = output.path().display(),
            login = login.path().display(),
            tools = tools.path().display(),
        );

        assert!(shell(&bubblewrap, &policy, &script));
        assert!(output.path().join("built").exists());
    }

    #[test]
    fn system_folders_named_as_tools_are_already_there_even_when_they_are_links() {
        let bubblewrap = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let mut policy = policy(workspace.path());
        policy.tools = ["/bin", "/usr/bin", "/sbin", "/usr/sbin", "/lib"]
            .into_iter()
            .map(Into::into)
            .collect();

        assert!(shell(&bubblewrap, &policy, "ls /bin > /dev/null"));
    }

    #[test]
    fn relative_paths_are_a_limit_not_applied() {
        let bubblewrap = available();
        let mut policy = policy(Path::new("/tmp"));
        policy.tools.push("relative".into());

        let refused = bubblewrap.confine(&policy);

        assert!(matches!(
            refused,
            Err(SandboxError::LimitNotApplied {
                limit: Limit::Tools,
                ..
            })
        ));
    }

    #[test]
    fn a_path_without_bubblewrap_still_finds_the_one_the_system_has() {
        let system = ["/usr/bin", "/bin", "/usr/local/bin"]
            .iter()
            .map(|folder| Path::new(folder).join("bwrap"))
            .find(|candidate| candidate.is_file());
        let system = system.unwrap_or_else(|| panic!("{MISSING}"));
        let empty = tempfile::tempdir().expect("folder");
        let found = Bubblewrap::found_in(Some(empty.path().as_os_str()), None).expect("found");
        assert_eq!(found, Bubblewrap::at(system));
        assert_eq!(Bubblewrap::found_in(None, None).expect("found"), found);
    }

    #[test]
    fn a_bubblewrap_on_the_path_is_taken_before_the_system_one() {
        let folder = tempfile::tempdir().expect("folder");
        let own = folder.path().join("bwrap");
        fs::write(&own, "").expect("write");
        let found = Bubblewrap::found_in(Some(folder.path().as_os_str()), None).expect("found");
        assert_eq!(found, Bubblewrap::at(own));
    }

    #[test]
    fn the_bubblewrap_that_homebrew_installed_is_found_when_the_path_lacks_it() {
        let empty = tempfile::tempdir().expect("folder");
        let packages = tempfile::tempdir().expect("packages");
        let brewed = packages.path().join("bubblewrap/bin/bwrap");
        fs::create_dir_all(brewed.parent().expect("folder")).expect("folder");
        fs::write(&brewed, "").expect("write");
        let found = Bubblewrap::found_in(Some(empty.path().as_os_str()), Some(packages.path()));
        assert_eq!(found.expect("found"), Bubblewrap::at(brewed));
    }
}
