use std::collections::BTreeSet;

use plumage_kernel::{
    Awaited, Fault, Message, PlumeName, Prose, RepoName, Tag, Thread, ThreadId, Title,
};

use crate::{Clock, ItemStoreError, ThreadChange, ThreadStore, UpdateError};

/// A thread a person starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewThread {
    pub title: Title,
    pub tags: BTreeSet<Tag>,
    pub repo: Option<RepoName>,
    /// Other repos that work drafted in it reads.
    pub reads: BTreeSet<RepoName>,
    pub by: PlumeName,
    /// What they say first, if anything.
    pub first: Option<Prose>,
    /// Whether a designer plume answers in it.
    pub design_agent: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum StartThreadError {
    #[error("other threads kept taking the names this one could have; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

const MOST_NAMES: u32 = 100;

/// Starts a design thread, named after its title. A second thread with the same title is
/// numbered. Starting the very same thread again, as after a lost reply, gives the one started.
pub struct StartThread<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore, C: Clock> StartThread<'_, S, C> {
    pub async fn run(&self, new: NewThread) -> Result<Thread, StartThreadError> {
        let now = self.clock.now();
        let messages: Vec<Message> = new
            .first
            .iter()
            .map(|text| Message {
                by: new.by.clone(),
                at: now,
                text: text.clone(),
                designer: false,
            })
            .collect();
        let said = |thread: &Thread| {
            thread
                .messages
                .iter()
                .map(|message| (&message.by, &message.text))
                .eq(messages.iter().map(|message| (&message.by, &message.text)))
        };
        for number in 1..=MOST_NAMES {
            let id = ThreadId::from_title(new.title.as_str(), number);
            if let Some(stored) = self.store.thread(&id).await.map_err(unavailable)? {
                let thread = stored.thread;
                let repeated = thread.title == new.title
                    && thread.started_by == new.by
                    && thread.tags == new.tags
                    && thread.repo == new.repo
                    && thread.reads == new.reads
                    && thread.design_agent == new.design_agent
                    && thread.decisions.is_empty()
                    && said(&thread);
                if repeated {
                    return Ok(thread);
                }
                continue;
            }
            let thread = Thread {
                id,
                title: new.title.clone(),
                tags: new.tags.clone(),
                repo: new.repo.clone(),
                reads: new.reads.clone(),
                started_by: new.by.clone(),
                started_at: now,
                messages: messages.clone(),
                decisions: Vec::new(),
                drafts: Vec::new(),
                sent: Vec::new(),
                closed: None,
                design_agent: new.design_agent,
                awaited: messages
                    .first()
                    .filter(|_| new.design_agent)
                    .map(|first| Awaited {
                        asked_at: first.at,
                        hold: None,
                    }),
                proposals: Vec::new(),
            };
            let change = ThreadChange {
                thread,
                expected: None,
            };
            match self.store.write_thread(&change, &[]).await {
                Ok(()) => return Ok(change.thread),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(StartThreadError::Unavailable(fault));
                }
            }
        }
        Err(StartThreadError::Contended)
    }
}

fn unavailable(error: ItemStoreError) -> StartThreadError {
    match error {
        ItemStoreError::Unavailable(fault) => StartThreadError::Unavailable(fault),
    }
}
