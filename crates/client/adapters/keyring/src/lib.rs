use std::collections::HashMap;
use std::future::Future;

use plumage_client_app::{Keyring, KeyringEntry, KeyringError};
use zbus::connection::Builder;
use zbus::fdo;
use zbus::{Connection, Error, OwnedObjectPath, OwnedVariant, Variant};

const SECRETS: &str = "org.freedesktop.secrets";
const SECRETS_PATH: &str = "/org/freedesktop/secrets";
const SERVICE: &str = "org.freedesktop.Secret.Service";
const ITEM: &str = "org.freedesktop.Secret.Item";
const SESSION: &str = "org.freedesktop.Secret.Session";
const UNENCRYPTED: &str = "plain";

type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Bus {
    Session,
    At(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretService(Bus);

struct Opened {
    connection: Connection,
    session: OwnedObjectPath,
}

fn unreachable(error: &Error) -> KeyringError {
    KeyringError::NoKeyring {
        reason: error.to_string(),
    }
}

fn no_keyring_on_the_bus(error: &Error) -> bool {
    let Error::FDO(error) = error else {
        return false;
    };
    matches!(
        **error,
        fdo::Error::ServiceUnknown(_)
            | fdo::Error::NameHasNoOwner(_)
            | fdo::Error::UnknownObject(_)
            | fdo::Error::UnknownInterface(_)
            | fdo::Error::UnknownMethod(_)
    )
}

fn failed(entry: &KeyringEntry) -> impl Fn(Error) -> KeyringError + '_ {
    move |error| {
        if no_keyring_on_the_bus(&error) {
            return unreachable(&error);
        }
        KeyringError::Refused {
            entry: entry.clone(),
            reason: error.to_string(),
        }
    }
}

fn on_its_own_thread<T: Send + 'static>(
    work: impl Future<Output = Result<T, KeyringError>> + Send + 'static,
) -> Result<T, KeyringError> {
    let ran = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| KeyringError::NoKeyring {
                reason: error.to_string(),
            })?;
        runtime.block_on(work)
    });
    ran.join().unwrap_or_else(|_| {
        Err(KeyringError::NoKeyring {
            reason: "the keyring's reader stopped".to_owned(),
        })
    })
}

impl Opened {
    async fn connect(bus: Bus, entry: &KeyringEntry) -> Result<Self, KeyringError> {
        let builder = match bus {
            Bus::Session => Builder::session(),
            Bus::At(address) => Builder::address(address.as_str()),
        };
        let connection = builder.build().await.map_err(|error| unreachable(&error))?;
        let reply = connection
            .call_method(
                Some(SECRETS),
                SECRETS_PATH,
                Some(SERVICE),
                "OpenSession",
                &(UNENCRYPTED, Variant::from("")),
            )
            .await
            .map_err(failed(entry))?;
        let (_, session): (OwnedVariant, OwnedObjectPath) =
            reply.body().deserialize().map_err(failed(entry))?;
        Ok(Self {
            connection,
            session,
        })
    }

    async fn item(&self, entry: &KeyringEntry) -> Result<OwnedObjectPath, KeyringError> {
        let attributes = HashMap::from([
            ("service", entry.service.as_str()),
            ("username", entry.username.as_str()),
        ]);
        let reply = self
            .connection
            .call_method(
                Some(SECRETS),
                SECRETS_PATH,
                Some(SERVICE),
                "SearchItems",
                &(attributes,),
            )
            .await
            .map_err(failed(entry))?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            reply.body().deserialize().map_err(failed(entry))?;
        match (unlocked.into_iter().next(), locked.is_empty()) {
            (Some(item), _) => Ok(item),
            (None, false) => Err(KeyringError::Locked(entry.clone())),
            (None, true) => Err(KeyringError::NoEntry(entry.clone())),
        }
    }

    async fn secret_of(
        &self,
        item: &OwnedObjectPath,
        entry: &KeyringEntry,
    ) -> Result<Secret, KeyringError> {
        let reply = self
            .connection
            .call_method(
                Some(SECRETS),
                item.as_str(),
                Some(ITEM),
                "GetSecret",
                &(&self.session,),
            )
            .await
            .map_err(failed(entry))?;
        let (secret,): (Secret,) = reply.body().deserialize().map_err(failed(entry))?;
        Ok(secret)
    }

    async fn close(self) {
        let closed = self
            .connection
            .call_method(
                Some(SECRETS),
                self.session.as_str(),
                Some(SESSION),
                "Close",
                &(),
            )
            .await;
        drop(closed);
    }
}

impl SecretService {
    pub fn on_the_session_bus() -> Self {
        Self(Bus::Session)
    }

    pub fn at(address: impl Into<String>) -> Self {
        Self(Bus::At(address.into()))
    }

    async fn read(bus: Bus, entry: KeyringEntry) -> Result<Vec<u8>, KeyringError> {
        let opened = Opened::connect(bus, &entry).await?;
        let found = match opened.item(&entry).await {
            Ok(item) => opened.secret_of(&item, &entry).await,
            Err(error) => Err(error),
        };
        opened.close().await;
        found.map(|(_, _, value, _)| value)
    }

    async fn write(bus: Bus, entry: KeyringEntry, value: Vec<u8>) -> Result<(), KeyringError> {
        let opened = Opened::connect(bus, &entry).await?;
        let written = match opened.item(&entry).await {
            Ok(item) => match opened.secret_of(&item, &entry).await {
                Ok((_, _, _, kind)) => {
                    let secret = (&opened.session, Vec::<u8>::new(), value, kind);
                    opened
                        .connection
                        .call_method(
                            Some(SECRETS),
                            item.as_str(),
                            Some(ITEM),
                            "SetSecret",
                            &(secret,),
                        )
                        .await
                        .map(drop)
                        .map_err(failed(&entry))
                }
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        opened.close().await;
        written
    }
}

impl Keyring for SecretService {
    fn secret(&self, entry: &KeyringEntry) -> Result<Vec<u8>, KeyringError> {
        on_its_own_thread(Self::read(self.0.clone(), entry.clone()))
    }

    fn replace(&self, entry: &KeyringEntry, secret: &[u8]) -> Result<(), KeyringError> {
        on_its_own_thread(Self::write(self.0.clone(), entry.clone(), secret.to_vec()))
    }
}
