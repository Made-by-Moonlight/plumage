#[cfg(test)]
mod keyring_logins {
    use std::ffi::{OsStr, OsString};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use plumage_client_acp::{Confinement, Launch, Prepared, shipped_definitions};
    use plumage_client_app::{
        HarnessDefinition, KeyringEntry, KeyringError, KeyringLogin, Toolchain,
    };
    use plumage_client_testing::{FakeKeyring, FakeSandbox};
    use tempfile::TempDir;

    const FIRST: &str = r#"{"token":{"access_token":"first-secret","refresh_token":"kept-secret"},"auth_method":"consumer"}"#;
    const RENEWED: &str = r#"{"token":{"access_token":"renewed-secret","refresh_token":"kept-secret"},"auth_method":"consumer"}"#;
    const BY_THE_PERSON: &str =
        r#"{"token":{"access_token":"persons-secret"},"auth_method":"consumer"}"#;
    const OTHER_SECRET: &str = "hunter2";

    fn harness(name: &str) -> HarnessDefinition {
        shipped_definitions()
            .unwrap()
            .into_iter()
            .find(|harness| harness.name == name)
            .unwrap()
    }

    fn keyring_login() -> KeyringLogin {
        harness("antigravity").login_keyring.unwrap()
    }

    fn other_entry() -> KeyringEntry {
        KeyringEntry {
            service: "ssh".to_owned(),
            username: "id".to_owned(),
        }
    }

    struct Room {
        root: TempDir,
    }

    impl Room {
        fn new() -> Self {
            let room = Self {
                root: TempDir::new().unwrap(),
            };
            for own in harness("antigravity").own_files {
                fs::create_dir_all(room.home().join(own)).unwrap();
            }
            room
        }

        fn home(&self) -> PathBuf {
            self.root.path().join("home")
        }

        fn scratch(&self) -> PathBuf {
            let scratch = self.root.path().join("scratch");
            fs::create_dir_all(&scratch).unwrap();
            scratch
        }

        fn persons_file(&self) -> PathBuf {
            self.home().join(keyring_login().file)
        }

        fn copy(&self) -> PathBuf {
            let file = PathBuf::from(keyring_login().file);
            let inside: PathBuf = file.components().skip(1).collect();
            self.root.path().join("scratch/own/0").join(inside)
        }
    }

    fn confinement(room: &Room, sandbox: FakeSandbox, keyring: &FakeKeyring) -> Confinement {
        let planted = [
            ("PATH", "/usr/bin"),
            ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1000/bus"),
            ("XDG_RUNTIME_DIR", "/run/user/1000"),
        ]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        Confinement::new(Arc::new(sandbox), room.home())
            .with_environment(planted)
            .with_keyring(Arc::new(keyring.clone()))
    }

    fn launched(room: &Room, confinement: &Confinement, harness: &HarnessDefinition) -> Prepared {
        let toolchain = Toolchain::default();
        let workspace = room.root.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let arguments: Vec<OsString> = harness.args.iter().map(OsString::from).collect();
        let launch = Launch {
            workspace: &workspace,
            toolchain: &toolchain,
            own_files: &harness.own_files,
            login_files: &harness.login_files,
            login_env: &harness.login_env,
            login_keyring: harness.login_keyring.as_ref(),
            mcp_servers: &[],
            command: None,
            mirrors: &[],
            program: Path::new("/usr/bin/env"),
            arguments: &arguments,
        };
        confinement.command(&launch, &room.scratch()).unwrap()
    }

    fn environment(prepared: &Prepared) -> Vec<(OsString, Option<OsString>)> {
        prepared
            .command
            .as_std()
            .get_envs()
            .map(|(name, value)| (name.to_owned(), value.map(OsStr::to_owned)))
            .collect()
    }

    fn set(prepared: &Prepared, wanted: &str) -> Option<OsString> {
        environment(prepared)
            .into_iter()
            .find(|(name, _)| name == wanted)
            .and_then(|(_, value)| value)
    }

    fn renew(path: &Path, content: &str) {
        let fresh = path.with_extension("fresh");
        fs::write(&fresh, content).unwrap();
        fs::rename(&fresh, path).unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn told(prepared: &mut Prepared) -> Vec<String> {
        let told = prepared.logins.keep();
        told.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn antigravity_gets_its_keyring_entry_as_its_token_file_and_a_renewal_goes_back_to_that_entry()
    {
        let room = Room::new();
        let login = keyring_login();
        let keyring = FakeKeyring::new()
            .holding(&login.entry, FIRST)
            .holding(&other_entry(), OTHER_SECRET);
        let confinement = confinement(&room, FakeSandbox::new(), &keyring);
        let mut prepared = launched(&room, &confinement, &harness("antigravity"));

        assert_eq!(read(&room.copy()), FIRST);
        assert_eq!(mode(&room.copy()), 0o600);
        assert_eq!(mode(&room.root.path().join("scratch/own/0")), 0o700);
        assert!(!room.persons_file().exists());
        assert_eq!(set(&prepared, &login.file_switch), Some("1".into()));
        assert_eq!(set(&prepared, "DBUS_SESSION_BUS_ADDRESS"), None);
        assert_eq!(set(&prepared, "XDG_RUNTIME_DIR"), None);
        let command_line = format!("{:?}", prepared.command.as_std());
        assert!(!command_line.contains("secret"), "{command_line}");
        let shown = format!("{:?}", prepared.logins);
        assert!(!shown.contains("secret"), "{shown}");

        renew(&room.copy(), RENEWED);
        assert_eq!(told(&mut prepared), Vec::<String>::new());
        assert_eq!(keyring.stored(&login.entry).as_deref(), Some(RENEWED));
        assert_eq!(
            keyring.stored(&other_entry()).as_deref(),
            Some(OTHER_SECRET)
        );
        assert!(!room.persons_file().exists());

        renew(&room.copy(), "export TOKEN=stolen");
        let refused = told(&mut prepared);
        assert_eq!(refused.len(), 1);
        assert!(refused[0].contains("was not written there"), "{refused:?}");
        assert!(!refused[0].contains("stolen"), "{refused:?}");
        assert_eq!(keyring.stored(&login.entry).as_deref(), Some(RENEWED));

        keyring.put(&login.entry, BY_THE_PERSON);
        renew(&room.copy(), RENEWED);
        prepared.logins.keep();
        assert_eq!(read(&room.copy()), BY_THE_PERSON);
        assert!(keyring.read().iter().all(|entry| *entry == login.entry));
        assert_ne!(keyring.read(), []);
    }

    #[test]
    fn without_a_keyring_antigravity_gets_the_token_file_it_kept_or_nothing_and_claude_its_login() {
        let room = Room::new();
        let login = keyring_login();
        let keyring = FakeKeyring::missing();
        let confinement = confinement(&room, FakeSandbox::new(), &keyring);
        let prepared = launched(&room, &confinement, &harness("antigravity"));
        assert!(!room.copy().exists());
        drop(prepared);

        fs::create_dir_all(room.persons_file().parent().unwrap()).unwrap();
        fs::write(room.persons_file(), FIRST).unwrap();
        let mut prepared = launched(&room, &confinement, &harness("antigravity"));
        assert_eq!(read(&room.copy()), FIRST);
        renew(&room.copy(), RENEWED);
        assert_eq!(told(&mut prepared), Vec::<String>::new());
        assert_eq!(read(&room.persons_file()), RENEWED);
        assert_eq!(keyring.stored(&login.entry), None);
        drop(prepared);

        let claude = harness("claude");
        let credentials = room.home().join(&claude.login_files[0]);
        fs::create_dir_all(credentials.parent().unwrap()).unwrap();
        fs::write(&credentials, r#"{"claudeAiOauth":{}}"#).unwrap();
        let scratch = room.root.path().join("scratch");
        fs::remove_dir_all(&scratch).unwrap();
        let prepared = launched(&room, &confinement, &claude);
        let inside: PathBuf = Path::new(&claude.login_files[0])
            .components()
            .skip(1)
            .collect();
        assert_eq!(
            read(&scratch.join("own/0").join(inside)),
            r#"{"claudeAiOauth":{}}"#
        );
        assert_eq!(set(&prepared, &login.file_switch), None);
    }

    #[test]
    fn without_the_entry_or_with_the_keyring_locked_antigravity_gets_no_login_at_all() {
        let room = Room::new();
        let login = keyring_login();
        fs::create_dir_all(room.persons_file().parent().unwrap()).unwrap();
        fs::write(room.persons_file(), FIRST).unwrap();

        let empty = FakeKeyring::new().holding(&other_entry(), OTHER_SECRET);
        let prepared = launched(
            &room,
            &confinement(&room, FakeSandbox::new(), &empty),
            &harness("antigravity"),
        );
        assert!(!room.copy().exists());
        assert_eq!(empty.read(), []);
        drop(prepared);

        let locked = FakeKeyring::new().holding(&login.entry, FIRST);
        locked.lock();
        let prepared = launched(
            &room,
            &confinement(&room, FakeSandbox::new(), &locked),
            &harness("antigravity"),
        );
        assert!(!room.copy().exists());
        drop(prepared);
    }

    #[test]
    fn a_renewal_the_keyring_refuses_is_said_without_the_login_and_lasts_in_the_session() {
        let room = Room::new();
        let login = keyring_login();
        let keyring = FakeKeyring::new().holding(&login.entry, FIRST);
        let mut prepared = launched(
            &room,
            &confinement(&room, FakeSandbox::new(), &keyring),
            &harness("antigravity"),
        );
        keyring.refuse();
        renew(&room.copy(), RENEWED);
        let refused = KeyringError::Refused {
            entry: login.entry.clone(),
            reason: "refused".to_owned(),
        };
        let said = told(&mut prepared);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].ends_with(&refused.to_string()), "{said:?}");
        assert!(!said[0].contains("secret"), "{said:?}");
        assert_eq!(read(&room.copy()), RENEWED);
    }

    #[test]
    fn where_the_sandbox_leaves_the_persons_folders_the_keyring_is_not_read() {
        let room = Room::new();
        let login = keyring_login();
        let keyring = FakeKeyring::new().holding(&login.entry, FIRST);
        let sandbox = FakeSandbox::leaving_the_persons_folders();
        let mut prepared = launched(
            &room,
            &confinement(&room, sandbox, &keyring),
            &harness("antigravity"),
        );
        prepared.logins.keep();
        assert_eq!(keyring.read(), []);
        assert_eq!(set(&prepared, &login.file_switch), None);
        assert!(!room.copy().exists());
    }
}
