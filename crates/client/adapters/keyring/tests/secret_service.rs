#[cfg(test)]
mod secret_service {
    use std::collections::{BTreeMap, HashMap};
    use std::sync::{Arc, Mutex, PoisonError};

    use plumage_client_app::{Keyring, KeyringEntry, KeyringError};
    use plumage_client_keyring::SecretService;
    use tempfile::TempDir;
    use tokio::net::UnixListener;
    use zbus::connection::Builder;
    use zbus::{Guid, OwnedObjectPath, OwnedVariant, interface};

    type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

    const SESSION: &str = "/org/freedesktop/secrets/session/1";
    const KIND: &str = "text/plain; charset=utf8";

    struct Stored {
        attributes: BTreeMap<String, String>,
        value: Vec<u8>,
        kind: String,
        locked: bool,
    }

    #[derive(Default)]
    struct Shelf {
        items: Vec<Stored>,
        read: Vec<usize>,
        written: Vec<usize>,
        plain_sessions: usize,
        closed: usize,
    }

    type Shared = Arc<Mutex<Shelf>>;

    fn opened(shared: &Shared) -> std::sync::MutexGuard<'_, Shelf> {
        shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn item_path(index: usize) -> OwnedObjectPath {
        OwnedObjectPath::try_from(format!("/org/freedesktop/secrets/collection/login/{index}"))
            .unwrap()
    }

    struct Bus(String);

    #[interface(name = "org.freedesktop.DBus")]
    impl Bus {
        fn hello(&self) -> String {
            self.0.clone()
        }
    }

    struct Service(Shared);

    #[interface(name = "org.freedesktop.Secret.Service")]
    impl Service {
        fn open_session(
            &self,
            algorithm: &str,
            input: OwnedVariant,
        ) -> (OwnedVariant, OwnedObjectPath) {
            drop(input);
            if algorithm == "plain" {
                opened(&self.0).plain_sessions += 1;
            }
            let path = OwnedObjectPath::try_from(SESSION).unwrap();
            (
                OwnedVariant::try_from(zbus::Variant::from("")).unwrap(),
                path,
            )
        }

        fn search_items(
            &self,
            attributes: HashMap<String, String>,
        ) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
            let kept = opened(&self.0);
            let wanted: BTreeMap<String, String> = attributes.into_iter().collect();
            let matching = kept
                .items
                .iter()
                .enumerate()
                .filter(|(_, item)| item.attributes == wanted);
            let (locked, unlocked): (Vec<_>, Vec<_>) = matching.partition(|(_, item)| item.locked);
            let paths = |found: Vec<(usize, &Stored)>| {
                found.into_iter().map(|(at, _)| item_path(at)).collect()
            };
            (paths(unlocked), paths(locked))
        }
    }

    struct Item(Shared, usize);

    #[interface(name = "org.freedesktop.Secret.Item")]
    impl Item {
        fn get_secret(&self, session: OwnedObjectPath) -> (Secret,) {
            let mut kept = opened(&self.0);
            kept.read.push(self.1);
            let item = &kept.items[self.1];
            ((session, Vec::new(), item.value.clone(), item.kind.clone()),)
        }

        fn set_secret(&self, secret: Secret) {
            let mut kept = opened(&self.0);
            kept.written.push(self.1);
            let (_, _, value, kind) = secret;
            let item = &mut kept.items[self.1];
            item.value = value;
            item.kind = kind;
        }
    }

    struct Session(Shared);

    #[interface(name = "org.freedesktop.Secret.Session")]
    impl Session {
        fn close(&self) {
            opened(&self.0).closed += 1;
        }
    }

    fn agy() -> KeyringEntry {
        KeyringEntry {
            service: "gemini".to_owned(),
            username: "antigravity".to_owned(),
        }
    }

    fn stored(service: &str, username: &str, value: &str, locked: bool) -> Stored {
        Stored {
            attributes: BTreeMap::from([
                ("service".to_owned(), service.to_owned()),
                ("username".to_owned(), username.to_owned()),
            ]),
            value: value.as_bytes().to_vec(),
            kind: KIND.to_owned(),
            locked,
        }
    }

    struct Desktop {
        _folder: TempDir,
        address: String,
        shelf: Shared,
    }

    fn desktop(items: Vec<Stored>) -> Desktop {
        served(Some(items))
    }

    fn served(keyring: Option<Vec<Stored>>) -> Desktop {
        let has_keyring = keyring.is_some();
        let items = keyring.unwrap_or_default();
        let folder = TempDir::new().unwrap();
        let socket = folder.path().join("bus");
        let listener = UnixListener::bind(&socket).unwrap();
        let count = items.len();
        let shelf: Shared = Arc::new(Mutex::new(Shelf {
            items,
            ..Shelf::default()
        }));
        let serving = Arc::clone(&shelf);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mut builder = Builder::unix_stream(stream.into_std().unwrap())
                    .server(Guid::generate())
                    .p2p()
                    .serve_at("/org/freedesktop/DBus", Bus(":1.1".to_owned()));
                if has_keyring {
                    builder = builder
                        .serve_at("/org/freedesktop/secrets", Service(Arc::clone(&serving)))
                        .serve_at(SESSION, Session(Arc::clone(&serving)));
                }
                for index in 0..count {
                    let item = Item(Arc::clone(&serving), index);
                    builder = builder.serve_at(item_path(index), item);
                }
                let connection = builder.build().await.unwrap();
                tokio::spawn(async move {
                    connection.closed().await;
                });
            }
        });
        Desktop {
            address: format!("unix:path={}", socket.display()),
            _folder: folder,
            shelf,
        }
    }

    async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        tokio::task::spawn_blocking(work).await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn reads_and_replaces_only_the_named_entry_and_keeps_its_kind() {
        let desktop = desktop(vec![
            stored("ssh", "id", "other secret", false),
            stored("gemini", "antigravity", r#"{"token":{}}"#, false),
            stored("gemini", "someone", "beside it", false),
        ]);
        let keyring = SecretService::at(&desktop.address);
        let reader = keyring.clone();
        let secret = blocking(move || reader.secret(&agy())).await.unwrap();
        assert_eq!(secret, br#"{"token":{}}"#);
        let writer = keyring.clone();
        blocking(move || writer.replace(&agy(), br#"{"token":{"renewed":1}}"#))
            .await
            .unwrap();
        let shelf = opened(&desktop.shelf);
        assert_eq!(shelf.items[1].value, br#"{"token":{"renewed":1}}"#);
        assert_eq!(shelf.items[1].kind, KIND);
        assert_eq!(shelf.items[0].value, b"other secret");
        assert_eq!(shelf.items[2].value, b"beside it");
        assert!(
            shelf
                .read
                .iter()
                .chain(&shelf.written)
                .all(|&item| item == 1)
        );
        assert_eq!(shelf.written, [1]);
        assert_eq!((shelf.plain_sessions, shelf.closed), (2, 2));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn says_when_the_entry_is_not_there_or_locked_and_makes_none() {
        let other = desktop(vec![stored("ssh", "id", "other secret", false)]);
        let keyring = SecretService::at(&other.address);
        let reader = keyring.clone();
        let missing = blocking(move || reader.secret(&agy())).await;
        assert_eq!(missing, Err(KeyringError::NoEntry(agy())));
        let writer = keyring.clone();
        let not_made = blocking(move || writer.replace(&agy(), b"{}")).await;
        assert_eq!(not_made, Err(KeyringError::NoEntry(agy())));
        assert_eq!(opened(&other.shelf).items.len(), 1);
        assert_eq!(opened(&other.shelf).read, Vec::<usize>::new());

        let locked = desktop(vec![stored("gemini", "antigravity", "{}", true)]);
        let keyring = SecretService::at(&locked.address);
        let locked_out = blocking(move || keyring.secret(&agy())).await;
        assert_eq!(locked_out, Err(KeyringError::Locked(agy())));
        assert_eq!(opened(&locked.shelf).read, Vec::<usize>::new());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_machine_without_a_bus_or_a_keyring_on_it_has_no_keyring() {
        let folder = TempDir::new().unwrap();
        let nowhere = format!("unix:path={}", folder.path().join("bus").display());
        let keyring = SecretService::at(nowhere);
        let found = blocking(move || keyring.secret(&agy())).await;
        assert!(
            matches!(found, Err(KeyringError::NoKeyring { .. })),
            "{found:?}"
        );

        let bare = served(None);
        let keyring = SecretService::at(&bare.address);
        let found = blocking(move || keyring.replace(&agy(), b"{}")).await;
        assert!(
            matches!(found, Err(KeyringError::NoKeyring { .. })),
            "{found:?}"
        );
    }
}
