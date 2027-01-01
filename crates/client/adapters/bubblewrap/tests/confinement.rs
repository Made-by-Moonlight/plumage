#[cfg(test)]
#[cfg(target_os = "linux")]
mod confinement {
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;

    use plumage_client_app::{Limit, OwnCopy, Sandbox, SandboxError, SandboxPolicy};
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
            changing_tools: Vec::new(),
            mirrors: Vec::new(),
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
    fn can_write_build_output_and_its_own_copy_of_the_login_and_read_tools() {
        let bubblewrap = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let output = tempfile::tempdir().expect("output");
        let person = tempfile::tempdir().expect("person");
        let copy = tempfile::tempdir().expect("copy");
        let tools = tempfile::tempdir().expect("tools");
        fs::write(person.path().join("settings"), "persons").expect("settings");
        fs::write(copy.path().join("session"), "x").expect("session");
        fs::write(tools.path().join("tool"), "x").expect("tool");
        let mut policy = policy(workspace.path());
        policy.build_output.push(output.path().to_path_buf());
        policy.harness_login.push(OwnCopy {
            person: person.path().to_path_buf(),
            copy: copy.path().to_path_buf(),
        });
        policy.tools.push(tools.path().to_path_buf());

        let script = format!(
            "echo x > {out}/built && cat {login}/session && test ! -e {login}/settings \
             && echo planted > {login}/settings && cat {tools}/tool && ! echo y > {tools}/new",
            out = output.path().display(),
            login = person.path().display(),
            tools = tools.path().display(),
        );

        assert!(shell(&bubblewrap, &policy, &script));
        assert!(output.path().join("built").exists());
        let persons = fs::read_to_string(person.path().join("settings")).expect("settings");
        assert_eq!(persons, "persons");
        assert!(copy.path().join("settings").is_file());
    }

    #[test]
    fn the_program_finds_its_own_copy_in_place_of_the_persons_login() {
        assert!(available().puts_copies_in_place());
    }

    #[test]
    fn the_copy_stays_in_place_under_a_tool_folder_around_it_and_tools_inside_it_still_run() {
        let bubblewrap = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let home = tempfile::tempdir().expect("home");
        let copy = tempfile::tempdir().expect("copy");
        let person = home.path().join(".claude");
        let inside = person.join("local/bin");
        fs::create_dir_all(&inside).expect("inside");
        fs::write(person.join("settings.json"), "persons").expect("settings");
        fs::write(inside.join("tool"), "x").expect("tool");
        let mut policy = policy(workspace.path());
        policy.tools.push(home.path().to_path_buf());
        policy.tools.push(inside.clone());
        policy.harness_login.push(OwnCopy {
            person: person.clone(),
            copy: copy.path().to_path_buf(),
        });

        let script = format!(
            "test ! -e {person}/settings.json && cat {inside}/tool",
            person = person.display(),
            inside = inside.display(),
        );

        assert!(shell(&bubblewrap, &policy, &script));
    }

    #[test]
    fn a_login_path_without_a_copy_is_absent_and_nothing_written_there_reaches_the_person() {
        let bubblewrap = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let person = tempfile::tempdir().expect("person");
        let file = person.path().join("settings.json");
        fs::write(&file, "persons").expect("settings");
        let mut policy = policy(workspace.path());
        policy.harness_login.push(OwnCopy {
            person: file.clone(),
            copy: workspace.path().join("never-made"),
        });

        let script = format!(
            "test ! -e {file} && {{ echo planted > {file}; true; }} 2>/dev/null",
            file = file.display()
        );

        assert!(shell(&bubblewrap, &policy, &script));
        assert_eq!(fs::read_to_string(&file).expect("settings"), "persons");
    }

    #[test]
    fn a_tool_that_writes_to_its_own_folder_runs_and_the_folder_does_not_change() {
        let bubblewrap = available();
        assert_eq!(bubblewrap.shortfall(), None);
        let workspace = tempfile::tempdir().expect("workspace");
        let tool = tempfile::tempdir().expect("tool");
        fs::create_dir_all(tool.path().join("bin/cache")).expect("cache");
        fs::write(tool.path().join("bin/cache/stamp"), "old").expect("stamp");
        let mut policy = policy(workspace.path());
        policy.changing_tools.push(tool.path().to_path_buf());

        let script = format!(
            "echo new > {tool}/bin/cache/stamp && test \"$(cat {tool}/bin/cache/stamp)\" = new",
            tool = tool.path().display()
        );

        assert!(shell(&bubblewrap, &policy, &script));
        let stamp = fs::read_to_string(tool.path().join("bin/cache/stamp")).expect("stamp");
        assert_eq!(stamp, "old");
    }

    const TOO_OLD: &str = "#!/bin/sh\ncase \"$*\" in\n  *--overlay-src*) echo 'bwrap: Unknown option \
                           --overlay-src' >&2; exit 1;;\nesac\nexec bwrap \"$@\"\n";

    #[test]
    fn a_bubblewrap_too_old_for_changing_tools_says_so_and_keeps_them_read_only() {
        let folder = tempfile::tempdir().expect("folder");
        let old = folder.path().join("bwrap");
        fs::write(&old, TOO_OLD).expect("write");
        let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        fs::set_permissions(&old, mode).expect("mode");
        let found = Bubblewrap::found_in(Some(folder.path().as_os_str()), None).expect("found");
        let said = found.shortfall().expect("a shortfall");
        assert!(said.contains("such as Flutter, cannot run"), "{said}");
        assert!(said.contains("Unknown option --overlay-src"), "{said}");
        assert!(said.contains("bubblewrap 0.11.0 or newer"), "{said}");
        let workspace = tempfile::tempdir().expect("workspace");
        let tool = tempfile::tempdir().expect("tool");
        let mut policy = policy(workspace.path());
        policy.changing_tools.push(tool.path().to_path_buf());
        let wrapped = found
            .wrap(&policy, Path::new("/bin/true"), &[])
            .expect("wrap");
        assert!(!wrapped.arguments.iter().any(|flag| flag == "--overlay-src"));
        let tool = OsString::from(tool.path());
        let bound = wrapped
            .arguments
            .windows(3)
            .any(|flags| flags[0] == "--ro-bind" && flags[1] == tool && flags[2] == tool);
        assert!(bound, "{:?}", wrapped.arguments);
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
    fn programs_the_system_chose_through_its_alternatives_run() {
        let bubblewrap = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let alternatives = tempfile::tempdir_in(workspace.path()).expect("alternatives");
        let chosen = Path::new("/etc/alternatives");
        let script = format!(
            "test ! -d {chosen} || ls {chosen} > {listed}/inside",
            chosen = chosen.display(),
            listed = alternatives.path().display(),
        );

        assert!(shell(&bubblewrap, &policy(workspace.path()), &script));
        if chosen.is_dir() {
            let host = std::process::Command::new("ls")
                .arg(chosen)
                .output()
                .expect("ls");
            let inside = fs::read(alternatives.path().join("inside")).expect("inside");
            assert_eq!(inside, host.stdout);
        }
    }

    #[test]
    fn whoami_names_the_person_running_it() {
        let bubblewrap = available();
        let workspace = tempfile::tempdir().expect("workspace");
        let named = |output: std::process::Output| {
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            output.stdout
        };
        let outside = std::process::Command::new("whoami")
            .output()
            .expect("whoami");
        let inside = bubblewrap
            .command(&policy(workspace.path()), "whoami", &[])
            .expect("command")
            .output()
            .expect("run");

        assert_eq!(named(inside), named(outside));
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
        assert_eq!(found.program(), system);
        assert_eq!(Bubblewrap::found_in(None, None).expect("found"), found);
    }

    #[test]
    fn a_bubblewrap_on_the_path_is_taken_before_the_system_one() {
        let folder = tempfile::tempdir().expect("folder");
        let own = folder.path().join("bwrap");
        fs::write(&own, "").expect("write");
        let found = Bubblewrap::found_in(Some(folder.path().as_os_str()), None).expect("found");
        assert_eq!(found.program(), own);
    }

    #[test]
    fn the_bubblewrap_that_homebrew_installed_is_found_when_the_path_lacks_it() {
        let empty = tempfile::tempdir().expect("folder");
        let packages = tempfile::tempdir().expect("packages");
        let brewed = packages.path().join("bubblewrap/bin/bwrap");
        fs::create_dir_all(brewed.parent().expect("folder")).expect("folder");
        fs::write(&brewed, "").expect("write");
        let found = Bubblewrap::found_in(Some(empty.path().as_os_str()), Some(packages.path()));
        assert_eq!(found.expect("found").program(), brewed);
    }
}
