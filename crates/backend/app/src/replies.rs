use std::collections::BTreeSet;

use plumage_backend_domain::{
    Closed, Lease, Proposed, ReplyError, TooLong, UnknownDecision, thread,
};
use plumage_kernel::{
    Craft, DecisionId, DesignerSeen, Fault, ItemName, PlumeName, PlumePresence, PlumeRole, Prose,
    RepoName, Tag, Thread, ThreadId,
};

use crate::draft_work::on_board;
use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{
    Clock, ItemStore, ItemStoreError, MAX_ATTEMPTS, PresenceStore, ThreadChange, ThreadStore,
    UpdateError,
};

#[derive(Debug, thiserror::Error)]
pub enum SwitchDesignAgentError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Turns a thread's designer on or off. Turned on, it answers what a person wrote last.
pub struct SwitchDesignAgent<'a, S> {
    pub store: &'a S,
}

impl<S: ThreadStore> SwitchDesignAgent<'_, S> {
    pub async fn run(&self, id: &ThreadId, on: bool) -> Result<Thread, SwitchDesignAgentError> {
        rewrite(self.store, id, |current| {
            if current.design_agent == on {
                return Ok(Rewrite::Unchanged(current.clone()));
            }
            let switched = thread::switch(current, on)?;
            Ok(Rewrite::thread(switched.clone(), switched))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => SwitchDesignAgentError::NotFound,
            Failed::Refused(Closed { by }) => SwitchDesignAgentError::Closed { by },
            Failed::Contended => SwitchDesignAgentError::Contended,
            Failed::Unavailable(fault) => SwitchDesignAgentError::Unavailable(fault),
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum TakeReplyError {
    #[error("other plumes kept taking replies; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Gives a designer plume the one reply it writes now, held for it on a lease: the one it holds,
/// or else the one waiting longest, whatever repo it hints at. Asking is also how people see that a designer is
/// around, so it is noted every time.
pub struct TakeReply<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: &'a Lease,
}

impl<S: ThreadStore + PresenceStore, C: Clock> TakeReply<'_, S, C> {
    pub async fn run(
        &self,
        plume: &PlumeName,
        repos: &BTreeSet<RepoName>,
        tags: &BTreeSet<Tag>,
        craft: Option<&Craft>,
    ) -> Result<Option<Thread>, TakeReplyError> {
        let now = self.clock.now();
        for repo in repos {
            let seen = DesignerSeen {
                plume: plume.clone(),
                repo: repo.clone(),
                at: now,
            };
            self.store
                .seen_designer(&seen)
                .await
                .map_err(take_unavailable)?;
        }
        let presence = PlumePresence {
            craft: craft.cloned(),
            plume: plume.clone(),
            role: PlumeRole::Designer,
            repos: repos.clone(),
            tags: tags.clone(),
            asked_at: now,
        };
        self.store
            .note_plume(&presence)
            .await
            .map_err(take_unavailable)?;
        for _ in 0..MAX_ATTEMPTS {
            let stored = self.store.threads().await.map_err(take_unavailable)?;
            let threads: Vec<Thread> = stored.iter().map(|it| it.thread.clone()).collect();
            let Some(taken) = thread::take_reply(&threads, plume, now, self.lease) else {
                return Ok(None);
            };
            let Some(revision) = stored
                .iter()
                .find(|it| it.thread.id == taken.id)
                .map(|it| it.revision)
            else {
                return Ok(None);
            };
            let change = ThreadChange {
                thread: taken,
                expected: Some(revision),
            };
            match self.store.write_thread(&change, &[]).await {
                Ok(()) => return Ok(Some(change.thread)),
                Err(UpdateError::Stale) => {}
                Err(UpdateError::Unavailable(fault)) => {
                    return Err(TakeReplyError::Unavailable(fault));
                }
            }
        }
        Err(TakeReplyError::Contended)
    }
}

fn take_unavailable(error: ItemStoreError) -> TakeReplyError {
    match error {
        ItemStoreError::Unavailable(fault) => TakeReplyError::Unavailable(fault),
    }
}

#[derive(Debug, thiserror::Error)]
pub enum KeepReplyError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("nobody waits for a reply in this thread")]
    NotAwaited,
    #[error("nobody holds the reply")]
    NotHeld,
    #[error("{by} writes this reply")]
    HeldByOther { by: PlumeName },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// Renews a designer's hold on its reply, or lets go of it so that another plume may write it.
pub struct KeepReply<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub lease: &'a Lease,
}

impl<S: ThreadStore, C: Clock> KeepReply<'_, S, C> {
    pub async fn run(
        &self,
        id: &ThreadId,
        plume: &PlumeName,
        let_go: bool,
    ) -> Result<Thread, KeepReplyError> {
        let now = self.clock.now();
        let kept = rewrite(self.store, id, |current| {
            let kept = thread::keep_reply(current, plume, now, self.lease, let_go)?;
            Ok(Rewrite::thread(kept.clone(), kept))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => KeepReplyError::NotFound,
            Failed::Refused(refusal) => match refusal {
                ReplyError::Closed(Closed { by }) => KeepReplyError::Closed { by },
                ReplyError::NotAwaited
                | ReplyError::UnknownDecision(_)
                | ReplyError::NameTaken(_)
                | ReplyError::DraftedTwice(_)
                | ReplyError::UnknownNeed(_)
                | ReplyError::NoRepo(_)
                | ReplyError::BigPicture(_)
                | ReplyError::TooLong(_) => KeepReplyError::NotAwaited,
                ReplyError::NotHeld => KeepReplyError::NotHeld,
                ReplyError::HeldByOther { by } => KeepReplyError::HeldByOther { by },
            },
            Failed::Contended => KeepReplyError::Contended,
            Failed::Unavailable(fault) => KeepReplyError::Unavailable(fault),
        })?;
        if let Some(repo) = kept.repo.clone() {
            let seen = DesignerSeen {
                plume: plume.clone(),
                repo,
                at: now,
            };
            self.store
                .seen_designer(&seen)
                .await
                .map_err(|ItemStoreError::Unavailable(fault)| KeepReplyError::Unavailable(fault))?;
        }
        Ok(kept)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReplyInThreadError {
    #[error("there is no thread with this id")]
    NotFound,
    #[error("{by} closed this thread")]
    Closed { by: PlumeName },
    #[error("nobody waits for a reply in this thread")]
    NotAwaited,
    #[error("nobody holds the reply; take it first")]
    NotHeld,
    #[error("{by} writes this reply")]
    HeldByOther { by: PlumeName },
    #[error("this thread has no decision {0}")]
    UnknownDecision(DecisionId),
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is proposed twice")]
    DraftedTwice(ItemName),
    #[error("{0} is neither on the board nor drafted in this thread")]
    UnknownNeed(ItemName),
    /// Every proposed draft names the one repo it changes, one the roost holds or one the
    /// proposal asks to add.
    #[error(
        "{0} names no repo; name the one repo it changes, from those the roost holds, or propose \
         adding the repo it lives in"
    )]
    NoRepo(ItemName),
    #[error("the big-picture thread drafts no work; propose decisions and feature threads instead")]
    BigPicture,
    /// A person reads a short reply; the detail is for when they ask for it.
    #[error(
        "the reply is over {max} characters; say it shorter, leave the detail out, and offer it if \
         the person wants it"
    )]
    TooLong { max: usize },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A designer plume answers the thread it holds the reply of. What it proposes waits for a
/// person; nothing it sends is a decision or a draft. Sending the very same reply again, as after
/// a lost answer, changes nothing.
pub struct ReplyInThread<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + ThreadStore, C: Clock> ReplyInThread<'_, S, C> {
    pub async fn run(
        &self,
        id: &ThreadId,
        plume: &PlumeName,
        text: &Prose,
        proposed: Option<&Proposed>,
    ) -> Result<Thread, ReplyInThreadError> {
        let now = self.clock.now();
        let on_board = on_board(self.store)
            .await
            .map_err(|ItemStoreError::Unavailable(fault)| ReplyInThreadError::Unavailable(fault))?;
        rewrite(self.store, id, |current| {
            let last = current.messages.last();
            if last.is_some_and(|last| last.designer && &last.by == plume && &last.text == text) {
                return Ok(Rewrite::Unchanged(current.clone()));
            }
            let replied = thread::reply(
                current,
                plume,
                now,
                text.clone(),
                proposed.cloned(),
                &on_board,
            )?;
            Ok(Rewrite::thread(replied.clone(), replied))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound => ReplyInThreadError::NotFound,
            Failed::Refused(refusal) => match refusal {
                ReplyError::Closed(Closed { by }) => ReplyInThreadError::Closed { by },
                ReplyError::NotAwaited => ReplyInThreadError::NotAwaited,
                ReplyError::NotHeld => ReplyInThreadError::NotHeld,
                ReplyError::HeldByOther { by } => ReplyInThreadError::HeldByOther { by },
                ReplyError::UnknownDecision(UnknownDecision(decision)) => {
                    ReplyInThreadError::UnknownDecision(decision)
                }
                ReplyError::NameTaken(name) => ReplyInThreadError::NameTaken(name),
                ReplyError::DraftedTwice(name) => ReplyInThreadError::DraftedTwice(name),
                ReplyError::UnknownNeed(name) => ReplyInThreadError::UnknownNeed(name),
                ReplyError::NoRepo(name) => ReplyInThreadError::NoRepo(name),
                ReplyError::BigPicture(_) => ReplyInThreadError::BigPicture,
                ReplyError::TooLong(TooLong { max }) => ReplyInThreadError::TooLong { max },
            },
            Failed::Contended => ReplyInThreadError::Contended,
            Failed::Unavailable(fault) => ReplyInThreadError::Unavailable(fault),
        })
    }
}
