use std::collections::BTreeSet;

use plumage_backend_domain::{Acceptance, DefaultChecks, ProposalError, Replaced, thread};
use plumage_kernel::{
    DraftLabels, Fault, ItemName, PlumeName, ProposalId, Prose, Refusal, RepoName, Ruling, Thread,
};

use crate::draft_work::on_board;
use crate::rewrite::{Failed, Rewrite, rewrite};
use crate::{
    Change, Clock, ItemStore, ItemStoreError, NewThread, StartThread, StartThreadError, ThreadStore,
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
    #[error("{0} is neither on the board nor proposed with it")]
    UnknownNeed(ItemName),
    /// Name the draft's checks, or have the server given default checks for its repo.
    #[error(
        "{item} names no checks and the server has no default checks for {repo}; name its checks"
    )]
    NoChecks { item: ItemName, repo: RepoName },
    /// Name the one repo the draft changes.
    #[error("{0} names no repo; name the one repo it changes")]
    NoRepo(ItemName),
    /// Its drafts would replace drafts of other decisions, named here. Accept again replacing them.
    #[error("it replaces drafts of other decisions: {}", replaced_words(.0))]
    Replaces(Vec<Replaced>),
    #[error("others kept writing in this thread or on the board; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

fn replaced_words(replaced: &[Replaced]) -> String {
    let named: Vec<String> = replaced
        .iter()
        .map(|it| format!("{} ({})", it.name, it.decision))
        .collect();
    named.join(", ")
}

/// What accepting a proposal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedProposal {
    pub thread: Thread,
    /// The items it put on the board; none if an earlier accept already had.
    pub items: Vec<ItemName>,
}

/// A person takes what a designer proposed, in one step: the decision is recorded under their
/// name, as they worded it if they edited it, its drafts go on the board linked to it, and each
/// feature thread it splits out is started by them, following its decisions and the one recorded.
/// All of it happens or none: if any draft cannot go, nothing is taken, and the reason is noted on
/// the proposal for its designer to revise it. Drafts it would replace that carry out another
/// decision are named, and replaced only when `replaces` says the person goes on. Taking it again,
/// as after a lost answer, changes nothing.
pub struct AcceptProposal<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub default_checks: &'a DefaultChecks,
}

/// What the person accepting asks for.
pub struct Accepting<'a> {
    pub by: &'a PlumeName,
    /// The decision as they worded it, in place of the proposed one.
    pub edited: Option<&'a Ruling>,
    /// They were told which drafts of other decisions it replaces, and go on.
    pub replaces: bool,
    /// Proposed drafts as they filed them: tags, repo and the repos each reads.
    pub labels: &'a [DraftLabels],
}

impl<S: ItemStore + ThreadStore, C: Clock> AcceptProposal<'_, S, C> {
    pub async fn run(
        &self,
        id: &ProposalId,
        accepting: &Accepting<'_>,
    ) -> Result<AcceptedProposal, AcceptProposalError> {
        let by = accepting.by;
        let accepted = match self.take(id, accepting).await {
            Err(error) => {
                if cannot_go(&error)
                    && let Ok(reason) = Prose::parse(&error.to_string())
                {
                    self.note_refusal(id, by, reason).await?;
                }
                return Err(error);
            }
            Ok(accepted) => accepted,
        };
        let splits = accepted.thread.proposal(id).map(|it| it.threads.clone());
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

    async fn take(
        &self,
        id: &ProposalId,
        accepting: &Accepting<'_>,
    ) -> Result<AcceptedProposal, AcceptProposalError> {
        let now = self.clock.now();
        let by = accepting.by;
        let mut on_board = on_board_now(self.store).await?;
        let mut attempt = 0;
        loop {
            attempt += 1;
            let accepted = rewrite(self.store, id.thread(), |current| {
                if done_by(current, id, by, true) {
                    return Ok(Rewrite::Unchanged(AcceptedProposal {
                        thread: current.clone(),
                        items: Vec::new(),
                    }));
                }
                let acceptance = Acceptance {
                    by,
                    at: now,
                    edited: accepting.edited.cloned(),
                    on_board: &on_board,
                    defaults: self.default_checks,
                    replaces: accepting.replaces,
                    labels: accepting.labels,
                };
                let accepted = thread::accept(current, id, &acceptance)?;
                let names = accepted.items.iter().map(|it| it.name.clone()).collect();
                Ok(Rewrite::Write {
                    thread: Box::new(accepted.thread.clone()),
                    items: accepted
                        .items
                        .into_iter()
                        .map(|item| Change::to(item, None))
                        .collect(),
                    then: AcceptedProposal {
                        thread: accepted.thread,
                        items: names,
                    },
                })
            })
            .await;
            match accepted {
                Err(Failed::Contended) if attempt < crate::MAX_ATTEMPTS => {
                    on_board = on_board_now(self.store).await?;
                }
                other => return other.map_err(accept_failed),
            }
        }
    }

    async fn note_refusal(
        &self,
        id: &ProposalId,
        by: &PlumeName,
        reason: Prose,
    ) -> Result<(), AcceptProposalError> {
        let refusal = Refusal {
            by: by.clone(),
            at: self.clock.now(),
            reason,
        };
        rewrite(self.store, id.thread(), |current| {
            let refused = thread::refuse(current, id, refusal.clone());
            Ok::<_, ProposalError>(Rewrite::thread(refused, ()))
        })
        .await
        .map_err(accept_failed)
    }
}

fn cannot_go(error: &AcceptProposalError) -> bool {
    match error {
        AcceptProposalError::NameTaken(_)
        | AcceptProposalError::UnknownNeed(_)
        | AcceptProposalError::NoChecks { .. }
        | AcceptProposalError::NoRepo(_) => true,
        AcceptProposalError::NotFound
        | AcceptProposalError::Closed { .. }
        | AcceptProposalError::OnlyProposes { .. }
        | AcceptProposalError::AlreadyHandled { .. }
        | AcceptProposalError::Replaces(_)
        | AcceptProposalError::Contended
        | AcceptProposalError::Unavailable(_) => false,
    }
}

async fn on_board_now<S: ItemStore>(store: &S) -> Result<BTreeSet<ItemName>, AcceptProposalError> {
    on_board(store)
        .await
        .map_err(|ItemStoreError::Unavailable(fault)| AcceptProposalError::Unavailable(fault))
}

fn accept_failed(failed: Failed<ProposalError>) -> AcceptProposalError {
    match failed {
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
        Failed::Refused(ProposalError::UnknownNeed(name)) => AcceptProposalError::UnknownNeed(name),
        Failed::Refused(ProposalError::NoChecks { item, repo }) => {
            AcceptProposalError::NoChecks { item, repo }
        }
        Failed::Refused(ProposalError::NoRepo(name)) => AcceptProposalError::NoRepo(name),
        Failed::Refused(ProposalError::Replaces(replaced)) => {
            AcceptProposalError::Replaces(replaced)
        }
        Failed::Contended => AcceptProposalError::Contended,
        Failed::Unavailable(fault) => AcceptProposalError::Unavailable(fault),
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
            Failed::Refused(
                ProposalError::NameTaken(_)
                | ProposalError::UnknownNeed(_)
                | ProposalError::NoChecks { .. }
                | ProposalError::NoRepo(_)
                | ProposalError::Replaces(_),
            )
            | Failed::Contended => DiscardProposalError::Contended,
            Failed::Unavailable(fault) => DiscardProposalError::Unavailable(fault),
        })
    }
}
