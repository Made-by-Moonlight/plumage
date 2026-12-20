use std::io;
use std::path::{Path, PathBuf};

use hmac::digest::InvalidLength;
use plumage_backend_app::BrainStoreError;
use plumage_kernel::Fault;

#[derive(Debug, thiserror::Error)]
pub enum Trouble {
    #[error("could not reach the storage")]
    Network(#[source] io::Error),
    #[error("the storage did not answer in time")]
    TimedOut,
    #[error("the storage answered {0:?}, which is not HTTP")]
    NotHttp(String),
    #[error("{method} {path} was answered {status}")]
    Status {
        method: &'static str,
        path: String,
        status: u16,
    },
    #[error("the request could not be signed")]
    Signing(#[source] InvalidLength),
    #[error("could not {action} {path}")]
    Io {
        action: &'static str,
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("the manifest line {0:?} is not `name`, a tab and an etag")]
    ManifestLine(String),
    #[error("the entry kept changing under the write")]
    KeptChanging,
}

impl Trouble {
    pub fn io(action: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.to_owned(),
            source,
        }
    }

    pub fn unavailable(self) -> BrainStoreError {
        BrainStoreError::Unavailable(Fault::new(self))
    }

    pub fn unreachable(self) -> BrainStoreError {
        BrainStoreError::Unreachable(Fault::new(self))
    }

    pub fn places_blame_on_the_network(&self) -> bool {
        matches!(self, Self::Network(_) | Self::TimedOut)
    }

    pub fn into_store_error(self) -> BrainStoreError {
        if self.places_blame_on_the_network() {
            self.unreachable()
        } else {
            self.unavailable()
        }
    }
}
