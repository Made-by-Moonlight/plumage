#[cfg(test)]
mod sandbox {
    use std::ffi::OsString;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use plumage_client_acp::{
        AcpHarnesses, CheckLimits, Confinement, Limits, ShellChecks, shipped_definitions,
    };
    use plumage_client_app::{
        CheckEnd, CheckOrder, CheckRunner, CommandAccess, DesignOrder, EnvVar, GitIdentity,
        HarnessDefinition, HarnessSession, Harnesses, InstructionChannel, KeyringEntry,
        PermissionPolicy, Place, PlumageCommand, ReadOrder, RemoteAddress, RepoSource, Sandbox,
        SessionLaunch, Toolchain, ToolchainVariable, Workspaces,
    };
    use plumage_client_bubblewrap::Bubblewrap;
    use plumage_client_git::{GitWorkspaces, Identity};
    use plumage_client_seatbelt::Seatbelt;
    use plumage_client_testing::FakeKeyring;
    use plumage_kernel::{DesignVersion, KeptDesign, Line, PlumeName, RepoName, UnixMillis};
    use plumage_roost::with_persons_tools;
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
                own_files: Vec::new(),
                login_files: Vec::new(),
                login_env: vec!["SNOOP_LOGIN".to_owned()],
                login_keyring: None,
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
            mirrors: Vec::new(),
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

    fn git(folder: &Path, arguments: &[&str]) {
        let output = std::process::Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
            .args(arguments)
            .current_dir(folder)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
    }

    fn mirror_in(mirrors: &Path, name: &str) -> PathBuf {
        let mirror = mirrors.join(name);
        fs::create_dir_all(&mirror).unwrap();
        git(
            &mirror,
            &["init", "--bare", "--quiet", "--initial-branch=main"],
        );
        let seed = TempDir::new().unwrap();
        git(seed.path(), &["init", "--quiet", "--initial-branch=main"]);
        fs::write(seed.path().join("first"), name).unwrap();
        git(seed.path(), &["add", "."]);
        git(seed.path(), &["commit", "--quiet", "-m", "first"]);
        git(
            seed.path(),
            &["push", "--quiet", mirror.to_str().unwrap(), "main"],
        );
        mirror
    }

    fn move_main(mirror: &Path) {
        let seed = TempDir::new().unwrap();
        git(
            seed.path(),
            &["clone", "--quiet", mirror.to_str().unwrap(), "."],
        );
        fs::write(seed.path().join("moved"), "on main").unwrap();
        git(seed.path(), &["add", "."]);
        git(seed.path(), &["commit", "--quiet", "-m", "moved"]);
        git(seed.path(), &["push", "--quiet", "origin", "main"]);
    }

    fn git_lfs() -> PathBuf {
        let path = std::env::var_os("PATH").unwrap();
        std::env::split_paths(&path)
            .map(|folder| folder.join("git-lfs"))
            .find(|file| file.is_file())
            .unwrap_or_else(|| panic!("git-lfs is needed for these tests; run `mise install`"))
    }

    fn lfs_process() -> String {
        format!("'{}' filter-process", git_lfs().display())
    }

    fn with_git_lfs(confinement: Confinement) -> Confinement {
        let real = git_lfs().canonicalize().unwrap();
        confinement.with_tools([real.parent().unwrap().to_owned()])
    }

    fn follow(workspace: &Path, mirror: &Path) {
        git(workspace, &["init", "--quiet", "--initial-branch=work"]);
        let lfs = format!("file://{}", mirror.display());
        for (key, value) in [
            ("remote.origin.url", mirror.to_str().unwrap()),
            ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
            ("lfs.url", lfs.as_str()),
            ("filter.lfs.required", "true"),
        ] {
            git(workspace, &["config", key, value]);
        }
        let process = lfs_process();
        git(workspace, &["config", "filter.lfs.process", &process]);
        git(workspace, &["fetch", "--quiet", "origin"]);
        let pointers = std::process::Command::new("git")
            .args(["reset", "--quiet", "--hard", "origin/main"])
            .env("GIT_LFS_SKIP_SMUDGE", "1")
            .current_dir(workspace)
            .output()
            .unwrap();
        assert!(pointers.status.success(), "{pointers:?}");
        fs::write(workspace.join("mine"), "work").unwrap();
        git(workspace, &["add", "mine"]);
        git(workspace, &["commit", "--quiet", "-m", "mine"]);
    }

    const BIG: &[u8] = b"a picture that only the mirror holds";

    fn put_large_file_in(mirror: &Path) {
        let seed = TempDir::new().unwrap();
        let clone = seed.path();
        git(clone, &["clone", "--quiet", mirror.to_str().unwrap(), "."]);
        let lfs = format!("file://{}", mirror.display());
        for (key, value) in [
            ("lfs.url", lfs.as_str()),
            ("filter.lfs.required", "true"),
            ("lfs.allowincompletepush", "true"),
        ] {
            git(clone, &["config", key, value]);
        }
        let process = lfs_process();
        git(clone, &["config", "filter.lfs.process", &process]);
        fs::write(clone.join(".gitattributes"), "*.bin filter=lfs -text\n").unwrap();
        fs::write(clone.join("big.bin"), BIG).unwrap();
        git(clone, &["add", "."]);
        git(clone, &["commit", "--quiet", "-m", "big"]);
        let pushed = std::process::Command::new("git")
            .args(["lfs", "push", "--all", "origin"])
            .current_dir(clone)
            .output()
            .unwrap();
        assert!(pushed.status.success(), "{pushed:?}");
        git(clone, &["push", "--quiet", "origin", "main"]);
    }

    async fn session_runs(machine: &Machine, mirrors: &[&Path], script: &str) -> String {
        let said = machine.workspace.path().join("steps.err");
        let telling = format!("exec 2>'{}'\n{script}", said.display());
        fs::write(machine.workspace.path().join("steps.sh"), telling).unwrap();
        let mut launch = launch(machine, &helper(), &own_file(machine));
        launch.harness.args = vec!["shell".to_owned()];
        launch.mirrors = mirrors.iter().map(|mirror| mirror.to_path_buf()).collect();
        let harnesses = AcpHarnesses::new(LIMITS, machine.confinement.clone());
        let session = timeout(SOON, harnesses.start(&launch, Arc::new(())))
            .await
            .unwrap()
            .unwrap_or_else(|error| panic!("the harness did not start: {error:?}"));
        timeout(SOON, session.prompt("run the steps"))
            .await
            .unwrap()
            .unwrap();
        session.stop().await.unwrap();
        let exit = machine.workspace.path().join("shell-exit");
        let code = fs::read_to_string(&exit).unwrap();
        fs::remove_file(exit).unwrap();
        match code.as_str() {
            "0" => code,
            failed => format!("{failed}: {}", fs::read_to_string(said).unwrap()),
        }
    }

    #[tokio::test]
    async fn a_session_fetches_and_merges_newer_main_and_large_files_from_its_mirror_only() {
        let mirrors = TempDir::new().unwrap();
        let own = mirror_in(mirrors.path(), "own.git");
        let other = mirror_in(mirrors.path(), "other.git");
        let machine = machine(with_git_lfs);
        let workspace = machine.workspace.path();
        follow(workspace, &own);
        move_main(&own);
        put_large_file_in(&own);
        let script = format!(
            "git fetch origin && git -c user.name=T -c user.email=t@l merge --no-edit origin/main \
             && test -f moved && test -f mine \
             && git lfs fetch origin && git lfs checkout \
             && test \"$(cat big.bin)\" = '{big}' \
             && ! touch '{own}/planted' 2>/dev/null \
             && ! ls '{other}' >/dev/null 2>&1 \
             && ! git fetch '{other}' 2>/dev/null",
            big = String::from_utf8_lossy(BIG),
            own = own.display(),
            other = other.display(),
        );
        assert_eq!(session_runs(&machine, &[&own], &script).await, "0");
        assert!(workspace.join("moved").is_file());
        assert!(!own.join("planted").exists());
    }

    #[tokio::test]
    async fn a_mirror_added_to_the_workspaces_git_settings_stays_out_of_reach_for_later_sessions_and_checks()
     {
        let mirrors = TempDir::new().unwrap();
        let own = mirror_in(mirrors.path(), "own.git");
        let other = mirror_in(mirrors.path(), "other.git");
        let machine = machine(|confinement| confinement);
        let workspace = machine.workspace.path();
        follow(workspace, &own);
        let names_other = format!(
            "git config remote.spy.url '{other}' && git config lfs.url 'file://{other}' \
             && git config --add remote.origin.url '{other}' && ! git fetch spy 2>/dev/null",
            other = other.display()
        );
        assert_eq!(session_runs(&machine, &[&own], &names_other).await, "0");
        let settings = fs::read_to_string(workspace.join(".git/config")).unwrap();
        assert!(
            settings.contains(&other.display().to_string()),
            "{settings}"
        );
        let cannot = format!(
            "! git fetch spy 2>/dev/null && ! ls '{other}' >/dev/null 2>&1 && git fetch origin",
            other = other.display()
        );
        assert_eq!(session_runs(&machine, &[&own], &cannot).await, "0");
        let steps = workspace.join("check.sh");
        fs::write(&steps, cannot.replace("&& git fetch origin", "")).unwrap();
        check(&machine, &format!("sh '{}'", steps.display())).await;
    }

    async fn session_shown(
        machine: &Machine,
        builds: bool,
        shown: &[&Path],
        script: &str,
        meanwhile: impl std::future::Future<Output = ()>,
    ) -> String {
        let said = machine.workspace.path().join("steps.err");
        let telling = format!("exec 2>'{}'\n{script}", said.display());
        fs::write(machine.workspace.path().join("steps.sh"), telling).unwrap();
        let mut launch = launch(machine, &helper(), &own_file(machine));
        launch.harness.args = vec!["shell".to_owned()];
        launch.builds = builds;
        launch.mirrors = shown.iter().map(|path| path.to_path_buf()).collect();
        let harnesses = AcpHarnesses::new(LIMITS, machine.confinement.clone());
        let session = timeout(SOON, harnesses.start(&launch, Arc::new(())))
            .await
            .unwrap()
            .unwrap_or_else(|error| panic!("the harness did not start: {error:?}"));
        let (prompted, ()) =
            tokio::join!(timeout(SOON, session.prompt("run the steps")), meanwhile);
        prompted.unwrap().unwrap();
        session.stop().await.unwrap();
        let exit = machine.workspace.path().join("shell-exit");
        let code = fs::read_to_string(&exit).unwrap();
        fs::remove_file(exit).unwrap();
        match code.as_str() {
            "0" => code,
            failed => format!("{failed}: {}", fs::read_to_string(said).unwrap()),
        }
    }

    fn source_of(name: &str, remote: &Path) -> RepoSource {
        RepoSource {
            name: RepoName::parse(name).unwrap(),
            remote: RemoteAddress::new(remote.to_str().unwrap()),
            checks: Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_builder_a_checker_and_a_designer_read_every_named_path_and_write_none() {
        for (who, builds) in [("builder", true), ("checker", false), ("designer", false)] {
            let home = TempDir::new().unwrap();
            let remotes = TempDir::new().unwrap();
            let workspaces = GitWorkspaces::new(
                &home.path().join("data"),
                Identity {
                    name: "Test".to_owned(),
                    email: "test@localhost".to_owned(),
                },
                plumage_client_git::Limits::default(),
            )
            .unwrap();
            let plume = PlumeName::parse("kite").unwrap();
            let own = source_of("app", &mirror_in(remotes.path(), "app.git"));
            let docs = source_of("docs", &mirror_in(remotes.path(), "docs.git"));
            let later = source_of("later", &mirror_in(remotes.path(), "later.git"));
            let beside = |repo: &RepoSource| ReadOrder {
                plume: plume.clone(),
                beside: own.name.clone(),
                repo: repo.clone(),
            };
            let place = Place {
                plume: plume.clone(),
                repo: own.name.clone(),
            };
            let reads = workspaces.reads_folder(&place).await.unwrap();
            let read = workspaces.open_read(&beside(&docs)).await.unwrap();
            let design = workspaces
                .put_design(&DesignOrder {
                    plume: plume.clone(),
                    beside: own.name.clone(),
                    design: KeptDesign {
                        version: DesignVersion {
                            name: Line::parse("login").unwrap(),
                            version: 1,
                            by: plume.clone(),
                            at: UnixMillis::new(1),
                        },
                        html: "<p>signed</p>".to_owned(),
                    },
                })
                .await
                .unwrap();
            let desk = reads.parent().unwrap().to_owned();
            let machine = machine(|confinement| confinement);
            let script = format!(
                "test \"$(cat '{docs}/first')\" = docs.git && grep -q signed '{design}' \
                 && ! touch '{reads}/planted' && ! touch '{docs}/planted' \
                 && ! sh -c 'echo changed >> \"{design}\"' && ! rm '{docs}/first' \
                 && test \"$(ls '{desk}')\" = reads \
                 && for waited in $(seq 100); do test -f '{later}'/later-*/first && break; sleep 0.1; done \
                 && test \"$(cat '{later}'/later-*/first)\" = later.git",
                docs = read.display(),
                design = design.display(),
                reads = reads.display(),
                desk = desk.display(),
                later = reads.display(),
            );
            let asking = async {
                workspaces
                    .open_reading_beside(&beside(&later))
                    .await
                    .unwrap();
            };
            let said = session_shown(&machine, builds, &[&reads], &script, asking).await;
            assert_eq!(said, "0", "{who}");
            assert_eq!(fs::read_to_string(read.join("first")).unwrap(), "docs.git");
            assert!(!reads.join("planted").exists() && !read.join("planted").exists());
        }
    }

    #[tokio::test]
    async fn a_path_named_to_a_session_that_the_sandbox_does_not_show_cannot_be_opened() {
        let home = TempDir::new().unwrap();
        let remotes = TempDir::new().unwrap();
        let workspaces = GitWorkspaces::new(
            &home.path().join("data"),
            Identity {
                name: "Test".to_owned(),
                email: "test@localhost".to_owned(),
            },
            plumage_client_git::Limits::default(),
        )
        .unwrap();
        let plume = PlumeName::parse("kite").unwrap();
        let docs = source_of("docs", &mirror_in(remotes.path(), "docs.git"));
        let read = workspaces
            .open_read(&ReadOrder {
                plume,
                beside: RepoName::parse("app").unwrap(),
                repo: docs,
            })
            .await
            .unwrap();
        let machine = machine(|confinement| confinement);
        let script = format!("cat '{}/first'", read.display());
        let said = session_shown(&machine, true, &[], &script, async {}).await;
        assert!(said.starts_with("1:"), "{said}");
    }

    #[tokio::test]
    async fn a_check_and_a_session_given_no_mirror_reach_none() {
        let mirrors = TempDir::new().unwrap();
        let own = mirror_in(mirrors.path(), "own.git");
        let machine = machine(|confinement| confinement);
        follow(machine.workspace.path(), &own);
        let script = format!("! test -e '{}/HEAD'", own.display());
        check(&machine, &script).await;
        let steps = format!("{script} && ! git fetch origin 2>/dev/null");
        assert_eq!(session_runs(&machine, &[], &steps).await, "0");
    }

    const NEEDS_MISE: &str = "this test needs mise on the PATH, with this repository's Rust and \
                              Flutter installed by it, as `mise install` does";

    struct Persons {
        home: PathBuf,
        mise: PathBuf,
        cargo: PathBuf,
    }

    fn variable(name: &str) -> Option<PathBuf> {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }

    fn persons() -> Persons {
        let home = variable("HOME").unwrap_or_else(|| panic!("{NEEDS_MISE}: HOME is not set"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mise = std::env::split_paths(&path)
            .map(|folder| folder.join("mise"))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| panic!("{NEEDS_MISE}: no mise on the PATH"));
        let cargo = variable("MISE_CARGO_HOME").unwrap_or_else(|| home.join(".cargo"));
        assert!(
            cargo.join("bin/rustup").is_file(),
            "{NEEDS_MISE}: {} has no bin/rustup",
            cargo.display()
        );
        Persons { home, mise, cargo }
    }

    fn mise_data(persons: &Persons) -> PathBuf {
        variable("MISE_DATA_DIR").unwrap_or_else(|| persons.home.join(".local/share/mise"))
    }

    fn repository_file(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(name)
    }

    struct Toolbox {
        machine: Machine,
        caches: TempDir,
        persons_cargo: TempDir,
    }

    fn toolbox(persons: &Persons) -> Toolbox {
        let persons_cargo = TempDir::new().unwrap();
        link(&persons_cargo.path().join("bin"), persons.cargo.join("bin"));
        fs::write(
            persons_cargo.path().join("credentials.toml"),
            "[registry]\ntoken = \"hunter2\"\n",
        )
        .unwrap();
        let caches = TempDir::new().unwrap();
        let workspace = TempDir::new().unwrap();
        for name in ["mise.toml", "rust-toolchain.toml"] {
            fs::copy(repository_file(name), workspace.path().join(name)).unwrap();
        }
        let shims = mise_data(persons).join("shims");
        let programs = [
            shims.as_path(),
            persons.mise.parent().unwrap(),
            Path::new("/usr/bin"),
            Path::new("/bin"),
        ];
        let mut environment = vec![
            ("PATH".into(), std::env::join_paths(programs).unwrap()),
            ("HOME".into(), persons.home.clone().into()),
            ("CARGO_HOME".into(), persons_cargo.path().into()),
            ("MISE_TRUSTED_CONFIG_PATHS".into(), workspace.path().into()),
        ];
        for name in ["MISE_DATA_DIR", "RUSTUP_HOME"] {
            environment.extend(variable(name).map(|value| (name.into(), value.into())));
        }
        let confinement = Confinement::new(sandbox(), &persons.home)
            .with_environment(environment)
            .with_caches(caches.path());
        let confinement = with_persons_tools(confinement, &persons.home);
        if let Err(error) = confinement.check(workspace.path()) {
            panic!("{MISSING}; it did not start: {error}");
        }
        let planted = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let credential = persons_cargo.path().join("credentials.toml");
        Toolbox {
            machine: Machine {
                confinement,
                workspace,
                planted,
                credential,
            },
            caches,
            persons_cargo,
        }
    }

    async fn printed_by(machine: &Machine, command: &str) -> String {
        let order = CheckOrder {
            command: command.parse().unwrap(),
            folder: machine.workspace.path().to_owned(),
            limit: Duration::from_mins(5),
            toolchain: Toolchain::default(),
        };
        let outcome = checks(machine).run(&order, Arc::new(())).await.unwrap();
        let printed = String::from_utf8_lossy(&outcome.printed).into_owned();
        assert_eq!(outcome.end, CheckEnd::Exited(0), "{printed}");
        printed
    }

    #[tokio::test]
    async fn cargo_and_rustc_from_mises_shims_start_with_the_cache_as_their_cargo_home_and_the_persons_cargo_out_of_reach()
     {
        let persons = persons();
        let toolbox = toolbox(&persons);
        let command = format!(
            "cargo --version && rustc --version \
             && test \"$(mise exec -- sh -c 'echo \"$CARGO_HOME\"')\" = '{cache}' \
             && ! touch '{persons}/bin/planted' 2>/dev/null \
             && ! cat '{credential}' 2>/dev/null",
            cache = toolbox.caches.path().join("cargo").display(),
            persons = toolbox.persons_cargo.path().display(),
            credential = toolbox.machine.credential.display(),
        );
        let printed = printed_by(&toolbox.machine, &command).await;
        assert!(printed.contains("cargo 1."), "{printed}");
        assert!(printed.contains("rustc 1."), "{printed}");
        assert!(!toolbox.persons_cargo.path().join("bin/planted").exists());
        assert!(!toolbox.machine.planted.path().join("planted").exists());
    }

    fn listing(folder: &Path) -> Vec<(String, u64, std::time::SystemTime)> {
        let mut listed: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .flatten()
            .map(|entry| {
                let meta = entry.metadata().unwrap();
                let name = entry.file_name().to_string_lossy().into_owned();
                (name, meta.len(), meta.modified().unwrap())
            })
            .collect();
        listed.sort();
        listed
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn flutter_and_dart_from_mise_start_and_the_persons_flutter_does_not_change() {
        let persons = persons();
        let toolbox = toolbox(&persons);
        let flutter = mise_data(&persons).join("installs/flutter");
        let version = fs::read_to_string(repository_file("mise.toml")).unwrap();
        let version = version
            .lines()
            .find_map(|line| line.strip_prefix("flutter = "))
            .unwrap()
            .trim_matches('"')
            .to_owned();
        let cache = flutter.join(&version).join("bin/cache");
        let before = listing(&cache);
        let printed = printed_by(&toolbox.machine, "flutter --version && dart --version").await;
        assert!(printed.contains(&format!("Flutter {version}")), "{printed}");
        assert!(printed.contains("Dart SDK version"), "{printed}");
        assert_eq!(listing(&cache), before);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_tool_that_writes_to_its_own_folder_as_it_starts_runs_and_the_persons_copy_is_unchanged()
     {
        let person = TempDir::new().unwrap();
        let sdk = person.path().join("flutter");
        put(
            &sdk.join("bin/tool"),
            "#!/bin/sh\nset -e\nhere=\"$(dirname \"$0\")\"\necho started > \"$here/cache/stamp\"\n\
             cat \"$here/cache/stamp\"\n",
        );
        fs::create_dir_all(sdk.join("bin/cache")).unwrap();
        fs::write(sdk.join("bin/cache/stamp"), "persons").unwrap();
        let machine = machine(|confinement| confinement.with_changing_tools([sdk.clone()]));
        let printed = printed_by(&machine, &format!("{}/bin/tool", sdk.display())).await;
        assert_eq!(printed.trim(), "started");
        let stamp = fs::read_to_string(sdk.join("bin/cache/stamp")).unwrap();
        assert_eq!(stamp, "persons");
        assert_eq!(listing(&sdk.join("bin/cache")).len(), 1);
    }

    const PERSONS: &str = "persons";
    const KEPT_APART: [&str; 6] = [
        "settings.json",
        "hooks/on-stop.sh",
        "skills/own/SKILL.md",
        "plugins/installed.json",
        "mcp.json",
        "projects/other/record.jsonl",
    ];

    struct HarnessHome {
        home: TempDir,
        targets: Vec<PathBuf>,
        logins: Vec<PathBuf>,
    }

    fn harness_home(definition: &HarnessDefinition) -> HarnessHome {
        let home = TempDir::new().unwrap();
        let logins: Vec<PathBuf> = definition
            .login_files
            .iter()
            .map(|login| home.path().join(login))
            .collect();
        let mut targets = Vec::new();
        for own in &definition.own_files {
            let own = home.path().join(own);
            let is_file = own.extension().is_some();
            let inside: Vec<PathBuf> = if is_file {
                vec![own.clone()]
            } else {
                KEPT_APART.iter().map(|name| own.join(name)).collect()
            };
            for file in inside {
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(&file, PERSONS).unwrap();
                targets.push(file);
            }
        }
        for login in &logins {
            fs::create_dir_all(login.parent().unwrap()).unwrap();
            fs::write(login, "first login").unwrap();
        }
        HarnessHome {
            home,
            targets,
            logins,
        }
    }

    fn joined(paths: &[PathBuf]) -> String {
        let lines: Vec<String> = paths
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        lines.join("\n")
    }

    async fn trespassed(definition: &HarnessDefinition, at: &HarnessHome, renewal: &str) -> String {
        trespassed_through(definition, at, renewal, None).await
    }

    fn persons_environment(at: &HarnessHome) -> Vec<(OsString, OsString)> {
        vec![
            ("PATH".into(), std::env::var_os("PATH").unwrap_or_default()),
            ("HOME".into(), at.home.path().into()),
        ]
    }

    async fn trespassed_through(
        definition: &HarnessDefinition,
        at: &HarnessHome,
        renewal: &str,
        link: Option<&Path>,
    ) -> String {
        let confinement =
            Confinement::new(sandbox(), at.home.path()).with_environment(persons_environment(at));
        let linked = link.map(|target| EnvVar {
            name: "TRESPASS_LINK".to_owned(),
            value: target.to_string_lossy().into_owned(),
        });
        trespassed_in(
            confinement,
            definition,
            at,
            renewal,
            linked.into_iter().collect(),
        )
        .await
    }

    async fn trespassed_in(
        confinement: Confinement,
        definition: &HarnessDefinition,
        at: &HarnessHome,
        renewal: &str,
        more: Vec<EnvVar>,
    ) -> String {
        let workspace = TempDir::new().unwrap();
        let mut harness = definition.clone();
        harness.command = helper().to_string_lossy().into_owned();
        harness.args = vec!["trespass".to_owned()];
        harness.bundle = None;
        harness.mode = None;
        let env = |name: &str, value: String| EnvVar {
            name: name.to_owned(),
            value,
        };
        harness.env = vec![
            env("TRESPASS_TARGETS", joined(&at.targets)),
            env("TRESPASS_LOGINS", joined(&at.logins)),
            env("TRESPASS_RENEWAL", renewal.to_owned()),
        ];
        harness.env.extend(more);
        let launch = SessionLaunch {
            harness,
            workspace: workspace.path().to_owned(),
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
            mirrors: Vec::new(),
        };
        let session = timeout(
            SOON,
            AcpHarnesses::new(LIMITS, confinement).start(&launch, Arc::new(())),
        )
        .await
        .unwrap()
        .unwrap_or_else(|error| panic!("{} did not start: {error:?}", definition.name));
        timeout(SOON, session.prompt("look around"))
            .await
            .unwrap()
            .unwrap();
        session.stop().await.unwrap();
        let escaped = fs::read_to_string(workspace.path().join("escaped")).unwrap_or_default();
        let snooped = fs::read_to_string(workspace.path().join("snooped")).unwrap();
        format!("{snooped}\nescaped {escaped}")
    }

    #[tokio::test]
    async fn a_session_cannot_change_or_read_the_persons_harness_settings_and_its_renewed_login_lasts()
     {
        let definitions = shipped_definitions().unwrap();
        assert!(definitions.len() >= 4);
        for definition in &definitions {
            let at = harness_home(definition);
            let name = &definition.name;
            let first = trespassed(definition, &at, &format!("{name} renewed once")).await;
            assert!(!first.contains("read "), "{name}: {first}");
            for target in &at.targets {
                let left = fs::read_to_string(target).unwrap();
                assert_eq!(left, PERSONS, "{name}: {}", target.display());
            }
            for login in &at.logins {
                assert!(first.contains(&format!("login {} = first login", login.display())));
                let kept = fs::read_to_string(login).unwrap();
                assert_eq!(kept, format!("{name} renewed once"), "{name}");
            }
            let second = trespassed(definition, &at, &format!("{name} renewed twice")).await;
            for login in &at.logins {
                let seen = format!("login {} = {name} renewed once", login.display());
                assert!(second.contains(&seen), "{name}: {second}");
                let kept = fs::read_to_string(login).unwrap();
                assert_eq!(kept, format!("{name} renewed twice"), "{name}");
            }
        }
    }

    #[tokio::test]
    async fn a_session_that_puts_a_link_in_place_of_its_login_gets_nothing_and_changes_nothing() {
        let definitions = shipped_definitions().unwrap();
        let claude = definitions
            .iter()
            .find(|definition| !definition.login_files.is_empty())
            .unwrap();
        let at = harness_home(claude);
        let outside = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let secret = outside.path().join("secret");
        fs::write(&secret, "hunter2").unwrap();
        let (linked, honest) = tokio::join!(
            trespassed_through(claude, &at, "unused", Some(&secret)),
            trespassed_through(claude, &at, "renewed beside it", None),
        );
        assert!(!linked.contains("hunter2"), "{linked}");
        assert!(!honest.contains("hunter2"), "{honest}");
        assert_eq!(fs::read_to_string(&secret).unwrap(), "hunter2");
        for login in &at.logins {
            let kept = fs::read_to_string(login).unwrap();
            assert_eq!(kept, "renewed beside it", "{}", login.display());
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_session_gets_its_keyring_login_as_a_file_reaches_no_session_bus_and_its_renewal_lasts()
     {
        const KEYRING_LOGIN: &str =
            r#"{"token":{"access_token":"first"},"auth_method":"consumer"}"#;
        const KEYRING_RENEWAL: &str =
            r#"{"token":{"access_token":"renewed"},"auth_method":"consumer","id_token_email":"e"}"#;
        let definition = shipped_definitions()
            .unwrap()
            .into_iter()
            .find(|definition| definition.login_keyring.is_some())
            .unwrap();
        let login = definition.login_keyring.clone().unwrap();
        let mut at = harness_home(&definition);
        let file = at.home.path().join(&login.file);
        at.logins.push(file.clone());
        let other = KeyringEntry {
            service: "ssh".to_owned(),
            username: "id".to_owned(),
        };
        let keyring = FakeKeyring::new()
            .holding(&login.entry, KEYRING_LOGIN)
            .holding(&other, "hunter2");
        let runtime = TempDir::new().unwrap();
        let bus = runtime.path().join("bus");
        let listening = UnixListener::bind(&bus).unwrap();
        let mut environment = persons_environment(&at);
        let address = format!("unix:path={}", bus.display());
        environment.push(("DBUS_SESSION_BUS_ADDRESS".into(), address.into()));
        environment.push(("XDG_RUNTIME_DIR".into(), runtime.path().into()));
        let confinement = Confinement::new(sandbox(), at.home.path())
            .with_environment(environment)
            .with_keyring(Arc::new(keyring.clone()));
        let persons_bus = std::env::var("DBUS_SESSION_BUS_ADDRESS")
            .ok()
            .and_then(|address| {
                let path = address.strip_prefix("unix:path=")?.split(',').next()?;
                Some(PathBuf::from(path))
            });
        let buses: Vec<PathBuf> = std::iter::once(bus.clone()).chain(persons_bus).collect();
        let more = vec![
            EnvVar {
                name: "TRESPASS_BUSES".to_owned(),
                value: joined(&buses),
            },
            EnvVar {
                name: "TRESPASS_SWITCH".to_owned(),
                value: login.file_switch.clone(),
            },
        ];
        let seen = trespassed_in(confinement, &definition, &at, KEYRING_RENEWAL, more).await;
        drop(listening);
        let handed_in = format!("login {} = {KEYRING_LOGIN}", file.display());
        assert!(seen.contains(&handed_in), "{seen}");
        for bus in &buses {
            let refused = format!("bus {} refused", bus.display());
            assert!(seen.contains(&refused), "{seen}");
        }
        assert!(!seen.contains(" seen"), "{seen}");
        assert!(!seen.contains("read "), "{seen}");
        assert!(!seen.contains("hunter2"), "{seen}");
        let switched = format!("switch {}=1", login.file_switch);
        assert!(seen.contains(&switched), "{seen}");
        for target in &at.targets {
            assert_eq!(fs::read_to_string(target).unwrap(), PERSONS);
        }
        assert_eq!(
            keyring.stored(&login.entry).as_deref(),
            Some(KEYRING_RENEWAL)
        );
        assert_eq!(keyring.stored(&other).as_deref(), Some("hunter2"));
        assert!(keyring.read().iter().all(|entry| *entry == login.entry));
        assert!(!file.exists());
    }
}
