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
        CommandAccess, EnvVar, McpServer, PlumageCommand, RELAY_SOCKET_VARIABLE, SandboxPolicy,
        Toolchain,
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
            login_files: &[],
            login_env: asked.login_env,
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
            .chain(&policy.harness_login)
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
    fn a_harness_reaches_the_login_its_variables_name_and_gets_those_variables() {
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
        assert_eq!(policy.harness_login, std::slice::from_ref(&login));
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
            login_files: &[],
            login_env,
            mcp_servers: &[],
            command: None,
            program: Path::new("/usr/bin/env"),
            arguments: &[],
        };
        let command = confinement
            .command(&launch, &room.folder("scratch"))
            .unwrap();
        let set: Vec<(OsString, Option<OsString>)> = command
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
        let writable = policy.build_output.iter().chain(&policy.harness_login);
        assert!(!writable.into_iter().any(|path| installed.starts_with(path)));
    }
}
