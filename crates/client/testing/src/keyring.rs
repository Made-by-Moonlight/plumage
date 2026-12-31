use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use plumage_client_app::{Keyring, KeyringEntry, KeyringError};

#[derive(Debug, Default)]
struct World {
    missing: bool,
    locked: bool,
    refusing: bool,
    entries: BTreeMap<(String, String), Vec<u8>>,
    read: Vec<KeyringEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct FakeKeyring(Arc<Mutex<World>>);

fn key(entry: &KeyringEntry) -> (String, String) {
    (entry.service.clone(), entry.username.clone())
}

impl FakeKeyring {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn missing() -> Self {
        let keyring = Self::default();
        keyring.world().missing = true;
        keyring
    }

    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[must_use]
    pub fn holding(self, entry: &KeyringEntry, secret: &str) -> Self {
        self.put(entry, secret);
        self
    }

    pub fn put(&self, entry: &KeyringEntry, secret: &str) {
        self.world()
            .entries
            .insert(key(entry), secret.as_bytes().to_vec());
    }

    pub fn lock(&self) {
        self.world().locked = true;
    }

    pub fn refuse(&self) {
        self.world().refusing = true;
    }

    pub fn stored(&self, entry: &KeyringEntry) -> Option<String> {
        let world = self.world();
        let secret = world.entries.get(&key(entry))?;
        Some(String::from_utf8_lossy(secret).into_owned())
    }

    pub fn read(&self) -> Vec<KeyringEntry> {
        self.world().read.clone()
    }

    fn reachable(&self, entry: &KeyringEntry) -> Result<MutexGuard<'_, World>, KeyringError> {
        let world = self.world();
        if world.missing {
            return Err(KeyringError::NoKeyring {
                reason: "no session bus".to_owned(),
            });
        }
        if world.refusing {
            return Err(KeyringError::Refused {
                entry: entry.clone(),
                reason: "refused".to_owned(),
            });
        }
        if world.locked {
            return Err(KeyringError::Locked(entry.clone()));
        }
        if !world.entries.contains_key(&key(entry)) {
            return Err(KeyringError::NoEntry(entry.clone()));
        }
        Ok(world)
    }
}

impl Keyring for FakeKeyring {
    fn secret(&self, entry: &KeyringEntry) -> Result<Vec<u8>, KeyringError> {
        let mut world = self.reachable(entry)?;
        world.read.push(entry.clone());
        Ok(world.entries.get(&key(entry)).cloned().unwrap_or_default())
    }

    fn replace(&self, entry: &KeyringEntry, secret: &[u8]) -> Result<(), KeyringError> {
        let mut world = self.reachable(entry)?;
        world.entries.insert(key(entry), secret.to_vec());
        Ok(())
    }
}
