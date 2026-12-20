use std::future::Future;

use plumage_client_domain::{BrainView, Found};
use plumage_kernel::Fault;

/// The most entries a search brings back.
pub const MOST_FOUND: usize = 200;

/// Every answer the brain's server can give.
#[derive(Debug, thiserror::Error)]
pub enum BrainApiError {
    #[error("could not reach the server")]
    Unreachable(#[source] Fault),
    #[error("this server keeps no brain")]
    NotServed,
    #[error("the server cannot reach its brain")]
    Unavailable,
    #[error("the server answered in a way this client does not understand")]
    BadResponse(#[source] Fault),
}

/// The brain as the server serves it.
pub trait BrainApi: Send + Sync {
    /// Every page of the server's local copy of the brain.
    fn brain(&self) -> impl Future<Output = Result<BrainView, BrainApiError>> + Send;

    /// The entries that best answer the query, best first, at most `limit`.
    fn search(
        &self,
        query: &str,
        limit: usize,
    ) -> impl Future<Output = Result<Found, BrainApiError>> + Send;
}

/// Loading the brain failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadBrainError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("this server keeps no brain")]
    NoBrain,
    #[error("the server cannot reach its brain")]
    BrainUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Searching the brain failed.
#[derive(Debug, thiserror::Error)]
pub enum SearchEntriesError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("this server keeps no brain")]
    NoBrain,
    #[error("the server cannot reach its brain")]
    BrainUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// What a person does with the brain: read it and search it.
pub struct BrainActions<'a, A> {
    pub api: &'a A,
}

impl<A: BrainApi> BrainActions<'_, A> {
    pub async fn load(&self) -> Result<BrainView, LoadBrainError> {
        self.api.brain().await.map_err(|error| match error {
            BrainApiError::Unreachable(fault) => LoadBrainError::ServerUnreachable(fault),
            BrainApiError::NotServed => LoadBrainError::NoBrain,
            BrainApiError::Unavailable => LoadBrainError::BrainUnavailable,
            BrainApiError::BadResponse(fault) => LoadBrainError::ServerMisbehaved(Some(fault)),
        })
    }

    /// What the words find, or `None` for words that are blank, which find nothing in particular.
    pub async fn search(&self, query: &str) -> Result<Option<Found>, SearchEntriesError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(None);
        }
        self.api
            .search(query, MOST_FOUND)
            .await
            .map(Some)
            .map_err(|error| match error {
                BrainApiError::Unreachable(fault) => SearchEntriesError::ServerUnreachable(fault),
                BrainApiError::NotServed => SearchEntriesError::NoBrain,
                BrainApiError::Unavailable => SearchEntriesError::BrainUnavailable,
                BrainApiError::BadResponse(fault) => {
                    SearchEntriesError::ServerMisbehaved(Some(fault))
                }
            })
    }
}
