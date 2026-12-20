use std::collections::BTreeSet;

use plumage_backend_domain::{ProposalError, thread};
use plumage_kernel::{Fault, ItemName, PlumeName, ProposalId, Ruling, Thread};

use crate::draft_work::on_board;
use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{
    Clock, ItemStore, ItemStoreError, NewThread, StartThread, StartThreadError, ThreadStore,
};

#[derive(Debug, thiserror::Error)]
pub enum AcceptProposalError {
    #[error("there is no proposal with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("{by} already took or put aside this proposal")]
    AlreadyHandled { by: PlumeName, accepted: bool },
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor drafted in this thread")]
    UnknownNeed(ItemName),
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person takes what a designer proposed: the decision is recorded under their name, as they
/// worded it if they edited it, the drafts become ordinary drafts, and each feature thread it
/// splits out is started by them, following its decisions and the one recorded. Taking it again,
/// as after a lost answer, changes nothing.
pub struct AcceptProposal<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ItemStore + ThreadStore, C: Clock> AcceptProposal<'_, S, C> {
    pub async fn run(
        &self,
        id: &ProposalId,
        by: &PlumeName,
        edited: Option<&Ruling>,
    ) -> Result<Thread, AcceptProposalError> {
        let now = self.clock.now();
        let on_board =
            on_board(self.store)
                .await
                .map_err(|ItemStoreError::Unavailable(fault)| {
                    AcceptProposalError::Unavailable(fault)
                })?;
        let accepted = rewrite(self.store, id.thread(), |current| {
            if done_by(current, id, by, true) {
                return Ok(Rewrite::Unchanged(current.clone()));
            }
            let (accepted, _) = thread::accept(current, id, by, now, edited.cloned(), &on_board)?;
            Ok(Rewrite::thread(accepted.clone(), accepted))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound | Failed::Refused(ProposalError::NoSuchProposal(_)) => {
                AcceptProposalError::NotFound
            }
            Failed::Refused(ProposalError::Closed(closed)) => {
                AcceptProposalError::Closed { by: closed.by }
            }
            Failed::Refused(ProposalError::OnlyProposes(only)) => {
                AcceptProposalError::OnlyProposes { by: only.by }
            }
            Failed::Refused(ProposalError::AlreadyHandled { by, accepted }) => {
                AcceptProposalError::AlreadyHandled { by, accepted }
            }
            Failed::Refused(ProposalError::NameTaken(name)) => AcceptProposalError::NameTaken(name),
            Failed::Refused(ProposalError::UnknownNeed(name)) => {
                AcceptProposalError::UnknownNeed(name)
            }
            Failed::Contended => AcceptProposalError::Contended,
            Failed::Unavailable(fault) => AcceptProposalError::Unavailable(fault),
        })?;
        let splits = accepted.proposal(id).map(|it| it.threads.clone());
        let start = StartThread {
            store: self.store,
            clock: self.clock,
        };
        for split in splits.unwrap_or_default() {
            let new = NewThread {
                title: Some(split.title),
                tags: BTreeSet::new(),
                repo: None,
                reads: BTreeSet::new(),
                by: by.clone(),
                first: Some(split.about),
                follows: split.follows,
            };
            start.start(&new).await.map_err(|error| match error {
                StartThreadError::Contended | StartThreadError::UnknownDecision(_) => {
                    AcceptProposalError::Contended
                }
                StartThreadError::Unavailable(fault) => AcceptProposalError::Unavailable(fault),
            })?;
        }
        Ok(accepted)
    }
}

fn done_by(thread: &Thread, id: &ProposalId, by: &PlumeName, accepted: bool) -> bool {
    let handled = thread.proposal(id).and_then(|it| it.handled.as_ref());
    handled.is_some_and(|handled| &handled.by == by && handled.accepted == accepted)
}

#[derive(Debug, thiserror::Error)]
pub enum DiscardProposalError {
    #[error("there is no proposal with this id")]
    NotFound,
    #[error("{by} closed this thread; reopen it first")]
    Closed { by: PlumeName },
    #[error("{by} answers in this thread as its designer, so it may only propose")]
    OnlyProposes { by: PlumeName },
    #[error("{by} already took or put aside this proposal")]
    AlreadyHandled { by: PlumeName, accepted: bool },
    #[error("others kept writing in this thread; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person puts aside what a designer proposed. Doing it again changes nothing.
pub struct DiscardProposal<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ThreadStore, C: Clock> DiscardProposal<'_, S, C> {
    pub async fn run(
        &self,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<Thread, DiscardProposalError> {
        let now = self.clock.now();
        rewrite(self.store, id.thread(), |current| {
            if done_by(current, id, by, false) {
                return Ok(Rewrite::Unchanged(current.clone()));
            }
            let discarded = thread::discard_proposal(current, id, by, now)?;
            Ok(Rewrite::thread(discarded.clone(), discarded))
        })
        .await
        .map_err(|failed| match failed {
            Failed::NotFound | Failed::Refused(ProposalError::NoSuchProposal(_)) => {
                DiscardProposalError::NotFound
            }
            Failed::Refused(ProposalError::Closed(closed)) => {
                DiscardProposalError::Closed { by: closed.by }
            }
            Failed::Refused(ProposalError::OnlyProposes(only)) => {
                DiscardProposalError::OnlyProposes { by: only.by }
            }
            Failed::Refused(ProposalError::AlreadyHandled { by, accepted }) => {
                DiscardProposalError::AlreadyHandled { by, accepted }
            }
            Failed::Refused(ProposalError::NameTaken(_) | ProposalError::UnknownNeed(_)) => {
                DiscardProposalError::Contended
            }
            Failed::Contended => DiscardProposalError::Contended,
            Failed::Unavailable(fault) => DiscardProposalError::Unavailable(fault),
        })
    }
}
