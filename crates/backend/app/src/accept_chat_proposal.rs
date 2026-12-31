use plumage_backend_domain::{ChatProposalError, DefaultChecks, accept_ideas, discard_ideas};
use plumage_kernel::{Decision, Fault, ItemName, PlumeName, ProjectId, ProposalId, WorkId};

use crate::chat_ideas::on_board;
use crate::following::follow;
use crate::{
    Change, ChatStore, ChatWriteError, Clock, IdeasWrite, ItemStore, ItemStoreError, MAX_ATTEMPTS,
    UsageStore, work_ideas,
};

#[derive(Debug, thiserror::Error)]
pub enum AcceptChatProposalError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("there is no proposal with this id")]
    NotFound,
    #[error("{by} already took or put aside this proposal")]
    AlreadyHandled { by: PlumeName, accepted: bool },
    #[error("an item named {0} is on the board already")]
    NameTaken(ItemName),
    #[error("{0} is neither on the board nor proposed with it")]
    UnknownNeed(ItemName),
    #[error("{0} names no repo; name the one repo it changes")]
    NoRepo(ItemName),
    #[error("others kept writing in this work or on the board; try again")]
    Contended,
    #[error("the board is unavailable")]
    Unavailable(#[source] Fault),
}

/// What accepting a proposal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptedChatProposal {
    /// The decision it recorded, if it proposed one and an earlier accept had not.
    pub decision: Option<Decision>,
    /// The items it put on the board; none if an earlier accept already had.
    pub items: Vec<ItemName>,
}

/// A person takes what a designer proposed in a piece of work, in one step: the decision is
/// recorded as `<work>-dN` under their name, and its drafts go on the board linked to it, all or
/// none. Work in a repo that names no checks gets the server's default checks for the repo, as
/// `AddItem` gives it. Taking it again, as after a lost answer, changes nothing.
pub struct AcceptChatProposal<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
    pub default_checks: &'a DefaultChecks,
}

impl<S: ChatStore + ItemStore + UsageStore, C: Clock> AcceptChatProposal<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<AcceptedChatProposal, AcceptChatProposalError> {
        let work = id.work().clone();
        for _ in 0..MAX_ATTEMPTS {
            check_work(self.store, project, &work).await?;
            let ideas = work_ideas(self.store, project, &work)
                .await
                .map_err(unavailable)?;
            if ideas
                .proposal(id)
                .and_then(|it| it.handled.as_ref())
                .is_some_and(|handled| &handled.by == by && handled.accepted)
            {
                return Ok(AcceptedChatProposal {
                    decision: None,
                    items: Vec::new(),
                });
            }
            let board = on_board(self.store).await.map_err(unavailable)?;
            let accepted = accept_ideas(
                project,
                &ideas,
                id,
                by,
                self.clock.now(),
                &board,
                self.default_checks,
            )
            .map_err(refused)?;
            let names = accepted.items.iter().map(|it| it.name.clone()).collect();
            let changes: Vec<Change> = accepted
                .items
                .into_iter()
                .map(|item| Change::to(item, None))
                .collect();
            let write = IdeasWrite::Accept {
                proposal: id.clone(),
                decision: accepted.decision.clone(),
                sent: accepted.sent,
                handled: accepted.handled,
            };
            match self
                .store
                .write_ideas(project, &work, &write, &changes)
                .await
            {
                Ok(()) => {
                    for change in &changes {
                        follow(self.store, self.clock.now(), None, &change.item)
                            .await
                            .map_err(unavailable)?;
                    }
                    return Ok(AcceptedChatProposal {
                        decision: accepted.decision,
                        items: names,
                    });
                }
                Err(error) => {
                    if let Some(error) = written(error) {
                        return Err(error);
                    }
                }
            }
        }
        Err(AcceptChatProposalError::Contended)
    }
}

async fn check_work<S: ChatStore>(
    store: &S,
    project: &ProjectId,
    work: &WorkId,
) -> Result<(), AcceptChatProposalError> {
    let projects = store.projects().await.map_err(unavailable)?;
    if projects.iter().all(|known| &known.id != project) {
        return Err(AcceptChatProposalError::UnknownProject);
    }
    let all = store.project_work(project).await.map_err(unavailable)?;
    if all.iter().all(|found| &found.id != work) {
        return Err(AcceptChatProposalError::UnknownWork);
    }
    Ok(())
}

fn unavailable(error: ItemStoreError) -> AcceptChatProposalError {
    match error {
        ItemStoreError::Unavailable(fault) => AcceptChatProposalError::Unavailable(fault),
    }
}

fn refused(error: ChatProposalError) -> AcceptChatProposalError {
    match error {
        ChatProposalError::NoSuchProposal(_) => AcceptChatProposalError::NotFound,
        ChatProposalError::AlreadyHandled { by, accepted } => {
            AcceptChatProposalError::AlreadyHandled { by, accepted }
        }
        ChatProposalError::NameTaken(name) => AcceptChatProposalError::NameTaken(name),
        ChatProposalError::UnknownNeed(name) => AcceptChatProposalError::UnknownNeed(name),
        ChatProposalError::NoRepo(name) => AcceptChatProposalError::NoRepo(name),
    }
}

fn written(error: ChatWriteError) -> Option<AcceptChatProposalError> {
    match error {
        ChatWriteError::Changed => None,
        ChatWriteError::UnknownProject => Some(AcceptChatProposalError::UnknownProject),
        ChatWriteError::UnknownWork => Some(AcceptChatProposalError::UnknownWork),
        ChatWriteError::Unavailable(fault) => Some(AcceptChatProposalError::Unavailable(fault)),
        error @ ChatWriteError::AlreadyExists => {
            Some(AcceptChatProposalError::Unavailable(Fault::new(error)))
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DiscardChatProposalError {
    #[error("there is no project with this id")]
    UnknownProject,
    #[error("the project has no work with this id")]
    UnknownWork,
    #[error("there is no proposal with this id")]
    NotFound,
    #[error("{by} already took or put aside this proposal")]
    AlreadyHandled { by: PlumeName, accepted: bool },
    #[error("others kept writing in this work; try again")]
    Contended,
    #[error("the chat is unavailable")]
    Unavailable(#[source] Fault),
}

/// A person puts aside what a designer proposed. Doing it again changes nothing.
pub struct DiscardChatProposal<'a, S, C> {
    pub store: &'a S,
    pub clock: &'a C,
}

impl<S: ChatStore, C: Clock> DiscardChatProposal<'_, S, C> {
    pub async fn run(
        &self,
        project: &ProjectId,
        id: &ProposalId,
        by: &PlumeName,
    ) -> Result<(), DiscardChatProposalError> {
        let work = id.work().clone();
        for _ in 0..MAX_ATTEMPTS {
            let projects = self.store.projects().await.map_err(unreadable)?;
            if projects.iter().all(|known| &known.id != project) {
                return Err(DiscardChatProposalError::UnknownProject);
            }
            let all = self.store.project_work(project).await.map_err(unreadable)?;
            if all.iter().all(|found| found.id != work) {
                return Err(DiscardChatProposalError::UnknownWork);
            }
            let ideas = work_ideas(self.store, project, &work)
                .await
                .map_err(unreadable)?;
            if ideas
                .proposal(id)
                .and_then(|it| it.handled.as_ref())
                .is_some_and(|handled| &handled.by == by && !handled.accepted)
            {
                return Ok(());
            }
            let handled =
                discard_ideas(&ideas, id, by, self.clock.now()).map_err(|error| match error {
                    ChatProposalError::AlreadyHandled { by, accepted } => {
                        DiscardChatProposalError::AlreadyHandled { by, accepted }
                    }
                    ChatProposalError::NoSuchProposal(_)
                    | ChatProposalError::NameTaken(_)
                    | ChatProposalError::UnknownNeed(_)
                    | ChatProposalError::NoRepo(_) => DiscardChatProposalError::NotFound,
                })?;
            let write = IdeasWrite::Discard {
                proposal: id.clone(),
                handled,
            };
            match self.store.write_ideas(project, &work, &write, &[]).await {
                Ok(()) => return Ok(()),
                Err(ChatWriteError::Changed) => {}
                Err(ChatWriteError::UnknownProject) => {
                    return Err(DiscardChatProposalError::UnknownProject);
                }
                Err(ChatWriteError::UnknownWork) => {
                    return Err(DiscardChatProposalError::UnknownWork);
                }
                Err(ChatWriteError::Unavailable(fault)) => {
                    return Err(DiscardChatProposalError::Unavailable(fault));
                }
                Err(error @ ChatWriteError::AlreadyExists) => {
                    return Err(DiscardChatProposalError::Unavailable(Fault::new(error)));
                }
            }
        }
        Err(DiscardChatProposalError::Contended)
    }
}

fn unreadable(error: ItemStoreError) -> DiscardChatProposalError {
    match error {
        ItemStoreError::Unavailable(fault) => DiscardChatProposalError::Unavailable(fault),
    }
}
