#[cfg(test)]
mod confinement {
    use std::ffi::{OsStr, OsString};
    use std::fs::{create_dir_all, write};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::os::unix::net::UnixListener;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use plumage_client_acp::{Confinement, Launch};
    use plumage_client_app::{
        CommandAccess, EnvVar, McpServer, OwnCopy, PlumageCommand, RELAY_SOCKET_VARIABLE,
        SandboxPolicy, Toolchain,
    };
    use plumage_client_testing::FakeSandbox;
    use tempfile::TempDir;

    struct Room {
        root: TempDir,
    }

    impl Room {
        fn new() -> Self {
            Self {
                root: TempDir::new().unwrap(),
            }
        }

        fn at(&self, path: &str) -> PathBuf {
            self.root.path().join(path)
        }

        fn program(&self, path: &str) -> PathBuf {
            let file = self.at(path);
            create_dir_all(file.parent().unwrap()).unwrap();
            write(&file, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file
        }

        fn folder(&self, path: &str) -> PathBuf {
            let folder = self.at(path);
            create_dir_all(&folder).unwrap();
            folder
        }

        fn link(&self, path: &str, to: &str) -> PathBuf {
            let link = self.at(path);
            create_dir_all(link.parent().unwrap()).unwrap();
            symlink(to, &link).unwrap();
            link
        }

        fn homebrew(&self) -> PathBuf {
            self.program("brew/Cellar/node/24/bin/node");
            self.link("brew/opt/node", "../Cellar/node/24");
            self.program("brew/Cellar/plumage-fake/1/libexec/harness");
            self.link(
                "brew/Cellar/plumage-fake/1/libexec/node",
                "../../../../opt/node/bin/node",
            );
            self.link("brew/opt/plumage-fake", "../Cellar/plumage-fake/1");
            self.program("brew/Cellar/plumage/1/bin/plumage-relay");
            self.program("brew/Cellar/plumage/1/bin/plumage");
            self.link(
                "brew/bin/plumage-relay",
                "../Cellar/plumage/1/bin/plumage-relay",
            );
            self.link("brew/bin/plumage", "../Cellar/plumage/1/bin/plumage");
            self.folder("brew/var/plumage-server");
            self.at("brew")
        }
    }

    fn variables(pairs: &[(&str, &OsStr)]) -> Vec<(OsString, OsString)> {
        pairs
            .iter()
            .map(|(name, value)| (OsString::from(name), value.to_os_string()))
            .collect()
    }

    fn confinement(room: &Room, environment: &[(&str, &OsStr)]) -> Confinement {
        Confinement::new(Arc::new(FakeSandbox::new()), room.folder("home"))
            .with_environment(variables(environment))
    }

    struct Asked<'a> {
        program: &'a Path,
        servers: &'a [McpServer],
        command: Option<&'a CommandAccess>,
        login_env: &'a [String],
    }

    impl<'a> Asked<'a> {
        fn program(program: &'a Path) -> Self {
            Self {
                program,
                servers: &[],
                command: None,
                login_env: &[],
            }
        }
    }

    fn policy(room: &Room, confinement: &Confinement, asked: &Asked<'_>) -> SandboxPolicy {
        let toolchain = Toolchain::default();
        let launch = Launch {
            workspace: &room.folder("workspace"),
            toolchain: &toolchain,
            own_files: &[],
            login_files: &[],
            login_env: asked.login_env,
            login_keyring: None,
            mcp_servers: asked.servers,
            command: asked.command,
            program: asked.program,
            arguments: &[],
        };
        confinement.policy(&launch, &room.folder("scratch"))
    }

    fn real(path: &Path) -> PathBuf {
        path.canonicalize().unwrap()
    }

    #[test]
    fn a_packaged_harness_reaches_the_programs_homebrew_links_it_to_but_not_its_data() {
        let room = Room::new();
        let brew = room.homebrew();
        let program = brew.join("opt/plumage-fake/libexec/harness");
        let confinement = confinement(&room, &[("PATH", OsStr::new(""))]);
        let policy = policy(&room, &confinement, &Asked::program(&program));
        for reached in ["Cellar", "opt", "bin"] {
            assert!(
                policy.tools.iter().any(|tool| *tool == brew.join(reached)),
                "{reached}: {:?}",
                policy.tools
            );
        }
        let data = brew.join("var");
        assert!(!policy.tools.iter().any(|tool| tool.starts_with(&data)));
    }

    #[test]
    fn a_harness_whose_program_links_out_of_its_own_folder_reaches_where_the_link_leads() {
        let room = Room::new();
        let elsewhere = room.program("elsewhere/bin/node");
        let program = room.program("package/libexec/harness");
        room.link("package/libexec/node", elsewhere.to_str().unwrap());
        let on_path = room.folder("package/bin");
        room.link("package/bin/harness", "../libexec/harness");
        let confinement = confinement(&room, &[("PATH", on_path.as_os_str())]);
        for asked in [program.as_path(), Path::new("harness")] {
            let policy = policy(&room, &confinement, &Asked::program(asked));
            let own = real(&room.at("package/libexec"));
            assert!(policy.tools.contains(&own), "{:?}", policy.tools);
            let led_to = real(&room.at("elsewhere/bin"));
            assert!(policy.tools.contains(&led_to), "{:?}", policy.tools);
        }
    }

    #[test]
    fn the_relay_and_the_plumage_command_reach_their_homebrew_programs() {
        let room = Room::new();
        let brew = room.homebrew();
        let server = McpServer {
            name: "plumage".to_owned(),
            command: brew.join("bin/plumage-relay").display().to_string(),
            args: Vec::new(),
            env: Vec::new(),
            always_allowed: true,
        };
        let access = access(&room, brew.join("bin"));
        let confinement = confinement(&room, &[("PATH", OsStr::new(""))]);
        let policy = policy(
            &room,
            &confinement,
            &Asked {
                servers: &[server],
                command: Some(&access),
                ..Asked::program(Path::new("/usr/bin/env"))
            },
        );
        let cellar = real(&brew.join("Cellar"));
        assert!(policy.tools.iter().any(|tool| real(tool) == cellar));
        assert!(policy.tools.contains(&brew.join("bin")));
    }

    fn access(room: &Room, folder: PathBuf) -> CommandAccess {
        CommandAccess {
            command: PlumageCommand {
                folder,
                server: "http://127.0.0.1:9".to_owned(),
                home: room.at("roost"),
                socket: room.at("roost/run/ask.sock"),
            },
            designer: "kite".parse().unwrap(),
            asked_by: None,
        }
    }

    #[test]
    fn a_designer_can_write_to_its_roosts_socket_and_nothing_else_of_the_roosts_folder() {
        let room = Room::new();
        for kept in ["roost/workspaces", "roost/records", "roost/run"] {
            room.folder(kept);
        }
        let _listening = UnixListener::bind(room.at("roost/run/ask.sock")).unwrap();
        let access = access(&room, room.folder("plumage-bin"));
        let confinement = confinement(&room, &[]);
        let policy = policy(
            &room,
            &confinement,
            &Asked {
                command: Some(&access),
                ..Asked::program(Path::new("/usr/bin/env"))
            },
        );
        let roost = room.at("roost");
        let reached: Vec<&PathBuf> = policy
            .build_output
            .iter()
            .chain(&policy.tools)
            .chain(policy.harness_login.iter().map(|own| &own.person))
            .filter(|path| roost.starts_with(path) || path.starts_with(&roost))
            .collect();
        assert_eq!(reached, [&room.at("roost/run/ask.sock")]);
    }

    #[test]
    fn of_an_mcp_servers_variables_only_the_relays_socket_is_writable() {
        let room = Room::new();
        let socket = room.at("run/roost.sock");
        create_dir_all(socket.parent().unwrap()).unwrap();
        let _listening = UnixListener::bind(&socket).unwrap();
        let other = room.folder("someone-elses");
        let variable = |name: &str, value: &Path| EnvVar {
            name: name.to_owned(),
            value: value.display().to_string(),
        };
        let server = McpServer {
            name: "plumage".to_owned(),
            command: "plumage-relay".to_owned(),
            args: Vec::new(),
            env: vec![
                variable(RELAY_SOCKET_VARIABLE, &socket),
                variable("ANOTHER_FOLDER", &other),
            ],
            always_allowed: true,
        };
        let confinement = confinement(&room, &[]);
        let policy = policy(
            &room,
            &confinement,
            &Asked {
                servers: &[server],
                ..Asked::program(Path::new("/usr/bin/env"))
            },
        );
        assert!(policy.build_output.contains(&socket));
        assert!(!policy.build_output.contains(&other));
    }

    #[test]
    fn a_harness_gets_its_own_copy_of_the_login_folder_its_variable_names_and_that_variable() {
        let room = Room::new();
        let login = room.folder("logins/claude");
        let elsewhere = room.folder("elsewhere");
        let confinement = confinement(
            &room,
            &[
                ("CLAUDE_CONFIG_DIR", login.as_os_str()),
                ("UNRELATED_FOLDER", elsewhere.as_os_str()),
            ],
        );
        let login_env = ["CLAUDE_CONFIG_DIR".to_owned()];
        let asked = Asked {
            login_env: &login_env,
            ..Asked::program(Path::new("/usr/bin/env"))
        };
        let policy = policy(&room, &confinement, &asked);
        let own = OwnCopy {
            person: login.clone(),
            copy: room.at("scratch/own/0"),
        };
        assert_eq!(policy.harness_login, [own]);
        let set = launched(&room, &confinement, &login_env);
        assert_eq!(set("CLAUDE_CONFIG_DIR"), Some(login.into_os_string()));
        assert_eq!(set("UNRELATED_FOLDER"), None);
    }

    fn launched(
        room: &Room,
        confinement: &Confinement,
        login_env: &[String],
    ) -> impl Fn(&str) -> Option<OsString> {
        let toolchain = Toolchain::default();
        let launch = Launch {
            workspace: &room.folder("workspace"),
            toolchain: &toolchain,
            own_files: &[],
            login_files: &[],
            login_env,
            login_keyring: None,
            mcp_servers: &[],
            command: None,
            program: Path::new("/usr/bin/env"),
            arguments: &[],
        };
        let command = confinement
            .command(&launch, &room.folder("scratch"))
            .unwrap();
        let set: Vec<(OsString, Option<OsString>)> = command
            .command
            .as_std()
            .get_envs()
            .map(|(name, value)| (name.to_owned(), value.map(OsStr::to_owned)))
            .collect();
        move |wanted: &str| {
            set.iter()
                .find(|(name, _)| name == wanted)
                .and_then(|(_, value)| value.clone())
        }
    }

    #[test]
    fn sessions_and_checks_get_only_the_variables_every_program_needs() {
        let room = Room::new();
        let confinement = confinement(
            &room,
            &[
                ("PATH", OsStr::new("/usr/bin")),
                ("HOME", OsStr::new("/home/me")),
                ("LC_ALL", OsStr::new("C.UTF-8")),
                ("PLANTED_SECRET", OsStr::new("hunter2")),
                ("GITHUB_TOKEN", OsStr::new("ghp_planted")),
            ],
        );
        let set = launched(&room, &confinement, &[]);
        assert_eq!(set("PATH"), Some("/usr/bin".into()));
        assert_eq!(set("HOME"), Some("/home/me".into()));
        assert_eq!(set("LC_ALL"), Some("C.UTF-8".into()));
        assert_eq!(set("PLANTED_SECRET"), None);
        assert_eq!(set("GITHUB_TOKEN"), None);
    }

    #[test]
    fn build_caches_live_in_the_roosts_folder_and_the_persons_programs_stay_read_only() {
        let room = Room::new();
        let installed = room.folder("home/.cargo/bin");
        let caches = room.at("roost/cache");
        let confinement = confinement(&room, &[])
            .with_tools([installed.clone()])
            .with_caches(&caches);
        let set = launched(&room, &confinement, &[]);
        assert_eq!(set("CARGO_HOME"), Some(caches.join("cargo").into()));
        assert_eq!(set("PUB_CACHE"), Some(caches.join("pub").into()));
        let policy = policy(
            &room,
            &confinement,
            &Asked::program(Path::new("/usr/bin/env")),
        );
        assert!(policy.build_output.contains(&caches.join("cargo")));
        assert!(policy.build_output.contains(&caches.join("pub")));
        assert!(policy.tools.contains(&installed));
        let copies = policy.harness_login.iter().map(|own| &own.person);
        let writable = policy.build_output.iter().chain(copies);
        assert!(!writable.into_iter().any(|path| installed.starts_with(path)));
    }

    #[test]
    fn a_login_in_a_folder_its_variable_names_is_copied_in_and_a_renewal_is_written_back() {
        let room = Room::new();
        let login = room.folder("logins/claude");
        std::fs::write(login.join(".credentials.json"), "first").unwrap();
        std::fs::write(login.join("settings.json"), "persons").unwrap();
        let confinement = confinement(&room, &[("CLAUDE_CONFIG_DIR", login.as_os_str())]);
        let toolchain = Toolchain::default();
        let own_files = [".claude".to_owned()];
        let login_files = [".claude/.credentials.json".to_owned()];
        let login_env = ["CLAUDE_CONFIG_DIR".to_owned()];
        let launch = Launch {
            workspace: &room.folder("workspace"),
            toolchain: &toolchain,
            own_files: &own_files,
            login_files: &login_files,
            login_env: &login_env,
            login_keyring: None,
            mcp_servers: &[],
            command: None,
            program: Path::new("/usr/bin/env"),
            arguments: &[],
        };
        let mut prepared = confinement
            .command(&launch, &room.folder("scratch"))
            .unwrap();
        let copy = room.at("scratch/own/0");
        let copied = std::fs::read_to_string(copy.join(".credentials.json")).unwrap();
        assert_eq!(copied, "first");
        assert!(!copy.join("settings.json").exists());
        write(copy.join(".credentials.json"), "renewed").unwrap();
        write(copy.join("settings.json"), "planted").unwrap();
        prepared.logins.keep();
        let kept = std::fs::read_to_string(login.join(".credentials.json")).unwrap();
        assert_eq!(kept, "renewed");
        let settings = std::fs::read_to_string(login.join("settings.json")).unwrap();
        assert_eq!(settings, "persons");
        write(login.join(".credentials.json"), "renewed by the person").unwrap();
        prepared.logins.keep();
        let seen = std::fs::read_to_string(copy.join(".credentials.json")).unwrap();
        assert_eq!(seen, "renewed by the person");
    }

    #[test]
    fn where_the_sandbox_leaves_the_persons_folders_no_login_is_copied_and_no_link_is_followed() {
        let room = Room::new();
        let login = room.folder("home/.claude");
        let secret = room.folder("home/.ssh").join("id");
        write(&secret, "secret").unwrap();
        symlink(&secret, login.join(".credentials.json")).unwrap();
        let confinement = Confinement::new(
            Arc::new(FakeSandbox::leaving_the_persons_folders()),
            room.at("home"),
        );
        let toolchain = Toolchain::default();
        let own_files = [".claude".to_owned()];
        let login_files = [".claude/.credentials.json".to_owned()];
        let launch = Launch {
            workspace: &room.folder("workspace"),
            toolchain: &toolchain,
            own_files: &own_files,
            login_files: &login_files,
            login_env: &[],
            login_keyring: None,
            mcp_servers: &[],
            command: None,
            program: Path::new("/usr/bin/env"),
            arguments: &[],
        };
        let scratch = room.folder("scratch");
        let mut prepared = confinement.command(&launch, &scratch).unwrap();
        let mut told = prepared.logins.keep();
        std::fs::remove_file(login.join(".credentials.json")).unwrap();
        write(login.join(".credentials.json"), "written by the session").unwrap();
        told.extend(prepared.logins.keep());
        drop(prepared);
        assert_eq!(told, []);
        assert!(!room.at("scratch/own").exists());
        assert_eq!(std::fs::read_to_string(&secret).unwrap(), "secret");
    }

    #[test]
    fn mise_uses_the_cache_as_cargo_home_and_finds_rust_through_the_persons_programs_alone() {
        let room = Room::new();
        let caches = room.at("roost/cache");
        let default = confinement(&room, &[]).with_caches(&caches);
        let set = launched(&room, &default, &[]);
        assert_eq!(set("MISE_CARGO_HOME"), Some(caches.join("cargo").into()));
        assert_eq!(set("CARGO_HOME"), Some(caches.join("cargo").into()));
        let programs = caches.join("cargo/bin");
        let persons = room.at("home/.cargo/bin");
        assert_eq!(std::fs::read_link(&programs).unwrap(), persons);
        let moved = room.folder("elsewhere/cargo");
        room.folder("elsewhere/cargo/bin");
        let named = confinement(&room, &[("CARGO_HOME", moved.as_os_str())]).with_caches(&caches);
        drop(launched(&room, &named, &[]));
        assert_eq!(std::fs::read_link(&programs).unwrap(), moved.join("bin"));
        let policy = policy(&room, &named, &Asked::program(Path::new("/usr/bin/env")));
        assert!(
            policy.tools.contains(&moved.join("bin")),
            "{:?}",
            policy.tools
        );
        assert!(!policy.tools.contains(&moved));
        let plain = confinement(&room, &[]);
        let without_caches = launched(&room, &plain, &[]);
        assert_eq!(without_caches("MISE_CARGO_HOME"), None);
    }
    #[test]
    fn only_the_mirrors_the_workspace_names_inside_the_mirrors_folder_are_readable() {
        let room = Room::new();
        let mirrors = room.folder("mirrors");
        let own = room.folder("mirrors/own.git");
        let other = room.folder("mirrors/other.git");
        let outside = room.folder("elsewhere/repo.git");
        let named = |urls: &[String]| {
            let config = urls
                .iter()
                .map(|url| format!("\turl = {url}"))
                .collect::<Vec<_>>()
                .join("\n");
            write(room.at("workspace/.git/config"), config).unwrap();
            let with = confinement(&room, &[]).with_mirrors(&mirrors);
            policy(&room, &with, &Asked::program(Path::new("/usr/bin/env"))).mirrors
        };
        create_dir_all(room.at("workspace/.git")).unwrap();
        let own_url = own.display().to_string();
        assert_eq!(named(&[]), Vec::<PathBuf>::new());
        assert_eq!(named(std::slice::from_ref(&own_url)), vec![own.clone()]);
        let lfs = format!("file://{}", own.display());
        assert_eq!(named(&[own_url.clone(), lfs]), vec![own.clone()]);
        let encoded = format!("file://{}", own.display()).replace("own", "%6Fwn");
        assert_eq!(named(&[encoded]), vec![own.clone()]);
        let sideways = format!("{}/../other.git", own.display());
        let urls = [
            outside.display().to_string(),
            sideways,
            "https://example.com/a.git".to_owned(),
        ];
        assert_eq!(named(&urls), Vec::<PathBuf>::new());
        assert!(other.is_dir());
    }
}
