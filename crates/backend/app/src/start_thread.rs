use std::collections::BTreeSet;

use plumage_kernel::{
    Awaited, DecisionId, Fault, Message, PlumeName, Prose, RepoName, Tag, Thread, ThreadId,
    ThreadKind, Title,
};

use crate::{Clock, ItemStoreError, ThreadChange, ThreadStore, UpdateError};

/// A thread a person starts. A designer answers in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewThread {
    /// Left out, it is named after the first words of `first` until somebody names it.
    pub title: Option<Title>,
    pub tags: BTreeSet<Tag>,
    pub repo: Option<RepoName>,
    /// Other repos that work drafted in it reads.
    pub reads: BTreeSet<RepoName>,
    pub by: PlumeName,
    /// What they say first, if anything.
    pub first: Option<Prose>,
    /// Decisions of other threads, such as the big picture's, that it follows from.
    pub follows: BTreeSet<DecisionId>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartThreadError {
    #[error("other threads kept taking the names this one could have; try again")]
    Contended,
    #[error("there is no decision {0} to follow")]
    UnknownDecision(DecisionId),
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

const MOST_NAMES: u32 = 100;

/// Starts a feature thread, named after its title, or after the first words said in it. A second
/// thread with the same title is numbered. It may follow decisions of other threads, which must
/// exist. Starting the very same thread again, as after a lost reply, gives the one started.
pub struct StartThread<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore, C: Clock> StartThread<'_, S, C> {
    pub async fn run(&self, new: NewThread) -> Result<Thread, StartThreadError> {
        for followed in &new.follows {
            let stored = self
                .store
                .thread(followed.thread())
                .await
                .map_err(unavailable)?;
            let known = stored.is_some_and(|stored| stored.thread.decision(followed).is_some());
            if !known {
                return Err(StartThreadError::UnknownDecision(followed.clone()));
            }
        }
        self.start(&new).await
    }

    /// Starts it without looking at what it follows, which the caller knows to be there.
    pub(crate) async fn start(&self, new: &NewThread) -> Result<Thread, StartThreadError> {
        let now = self.clock.now();
        let title = match (&new.title, &new.first) {
            (Some(title), _) => title.clone(),
            (None, Some(first)) => Title::from_words(first.as_str()),
            (None, None) => Title::from_words(""),
        };
        let untitled = new.title.is_none();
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
            let id = ThreadId::from_title(title.as_str(), number);
            if let Some(stored) = self.store.thread(&id).await.map_err(unavailable)? {
                let thread = stored.thread;
                let repeated = thread.title == title
                    && thread.untitled == untitled
                    && thread.started_by == new.by
                    && thread.tags == new.tags
                    && thread.repo == new.repo
                    && thread.reads == new.reads
                    && thread.follows == new.follows
                    && thread.kind == ThreadKind::Feature
                    && thread.decisions.is_empty()
                    && said(&thread);
                if repeated {
                    return Ok(thread);
                }
                continue;
            }
            let thread = Thread {
                opened_for: None,
                id,
                title: title.clone(),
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
                design_agent: true,
                awaited: messages.first().map(|first| Awaited {
                    asked_at: first.at,
                    hold: None,
                }),
                proposals: Vec::new(),
                untitled,
                kind: ThreadKind::Feature,
                follows: new.follows.clone(),
                issues: BTreeSet::new(),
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
