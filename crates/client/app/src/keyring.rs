/// One entry of the desktop's keyring, found by the attributes it was stored with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyringEntry {
    pub service: String,
    pub username: String,
}

impl std::fmt::Display for KeyringEntry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "the keyring's {} entry for {}",
            self.service, self.username
        )
    }
}

/// A login a harness keeps in the desktop's keyring. A sandboxed session cannot reach the
/// keyring, so the roost reads this one entry and hands it in as a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyringLogin {
    pub entry: KeyringEntry,
    /// The file under the home folder, inside the harness's own files, where the harness reads
    /// the same login when it is told to keep it in a file, and where it keeps it on a machine
    /// without a keyring.
    pub file: String,
    /// The variable that, set to `1`, tells the harness to keep its login in [`file`](Self::file)
    /// and not look for a keyring.
    pub file_switch: String,
}

/// The keyring did not give or take an entry.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyringError {
    /// There is no session bus or no keyring service on it.
    #[error("this machine has no keyring that the roost can reach: {reason}")]
    NoKeyring { reason: String },
    #[error("{0} is not there")]
    NoEntry(KeyringEntry),
    /// The person has not unlocked the keyring since they logged in.
    #[error("{0} is locked")]
    Locked(KeyringEntry),
    #[error("the keyring refused {entry}: {reason}")]
    Refused { entry: KeyringEntry, reason: String },
}

/// The desktop's keyring, which holds the secrets of every program of the person's. Only the
/// roost reaches it, and only for the entries harnesses name; a session never does.
pub trait Keyring: std::fmt::Debug + Send + Sync {
    /// The secret of the entry.
    fn secret(&self, entry: &KeyringEntry) -> Result<Vec<u8>, KeyringError>;

    /// Puts `secret` in place of the secret of the entry. An entry that is not there is not made.
    fn replace(&self, entry: &KeyringEntry, secret: &[u8]) -> Result<(), KeyringError>;
}
