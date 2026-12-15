use std::collections::HashMap;
use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use plumage_client_app::{AgentAnswer, AgentCall};
use tokio::sync::Semaphore;

use crate::token::Fingerprint;

const CALLS_PER_SESSION: usize = 4;

pub(crate) type Answering<'a> = Pin<Box<dyn Future<Output = Option<AgentAnswer>> + Send + 'a>>;

pub(crate) trait Answers: Send + Sync {
    fn answer(&self, call: AgentCall) -> Answering<'_>;
}

#[derive(Clone)]
pub(crate) struct Entry {
    pub(crate) agent: Arc<dyn Answers>,
    pub(crate) calls: Arc<Semaphore>,
}

#[derive(Clone, Default)]
pub(crate) struct Sessions(Arc<Mutex<HashMap<Fingerprint, Entry>>>);

impl fmt::Debug for Sessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sessions").finish_non_exhaustive()
    }
}

impl Sessions {
    pub(crate) fn add(&self, token: Fingerprint, agent: Arc<dyn Answers>) {
        let entry = Entry {
            agent,
            calls: Arc::new(Semaphore::new(CALLS_PER_SESSION)),
        };
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(token, entry);
    }

    pub(crate) fn remove(&self, token: &Fingerprint) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(token);
    }

    pub(crate) fn find(&self, token: &Fingerprint) -> Option<Entry> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(token)
            .cloned()
    }
}
