use plumage_client_domain::{BoardView, Card, ItemDetail};
use plumage_kernel::{Fault, ItemName, PlumeName};

use crate::{Assignee, BoardApi, BoardApiError, ClaimAction, Draft, ProgressNote, Submission};

/// Loading the board failed.
#[derive(Debug, thiserror::Error)]
pub enum LoadBoardError {
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    /// The server gave an answer that makes no sense for this request; `None` when it was a
    /// well-formed error meant for some other request.
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Reading one item in full failed.
#[derive(Debug, thiserror::Error)]
pub enum ShowItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

#[derive(Debug, thiserror::Error)]
pub enum AddItemError {
    #[error("a work item needs an outcome: one sentence saying what is true once it is done")]
    MissingOutcome,
    #[error("there is no item named {0} to link to")]
    UnknownLinkedItem(ItemName),
    #[error("an item with this name exists")]
    AlreadyExists,
    #[error("the item to verify does not exist")]
    UnknownVerifiedItem,
    #[error("a verification can only verify work")]
    VerifiesAVerification,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

#[derive(Debug, thiserror::Error)]
pub enum ClaimItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("this item is done")]
    AlreadyDone,
    #[error("a plume cannot verify work it built")]
    OwnWork,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Assigning a plume an item failed. Having nothing for it to do is not a failure.
#[derive(Debug, thiserror::Error)]
pub enum AssignItemError {
    #[error("other plumes kept taking the items this one could have; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

#[derive(Debug, thiserror::Error)]
pub enum ActOnClaimError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed before it was renewed; claim it again")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Adding a note to an item failed.
#[derive(Debug, thiserror::Error)]
pub enum SaveProgressError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Recording a submission failed.
#[derive(Debug, thiserror::Error)]
pub enum SubmitItemError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("the claim lapsed")]
    LeaseExpired,
    #[error("this item is done")]
    AlreadyDone,
    #[error("other plumes kept changing this item; try again")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("could not reach the server")]
    ServerUnreachable(#[source] Fault),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("the server answered in a way this client does not understand")]
    ServerMisbehaved(#[source] Option<Fault>),
}

/// Everything the client can do with the board.
pub struct BoardActions<'a, A> {
    pub api: &'a A,
}

impl<A: BoardApi> BoardActions<'_, A> {
    pub async fn load(&self) -> Result<BoardView, LoadBoardError> {
        let snapshot = self.api.snapshot().await.map_err(|error| match error {
            BoardApiError::Unreachable(fault) => LoadBoardError::ServerUnreachable(fault),
            BoardApiError::BoardUnavailable => LoadBoardError::BoardUnavailable,
            BoardApiError::BadResponse(fault) => LoadBoardError::ServerMisbehaved(Some(fault)),
            BoardApiError::NotFound
            | BoardApiError::AlreadyExists
            | BoardApiError::UnknownVerifiedItem
            | BoardApiError::VerifiesAVerification
            | BoardApiError::MissingOutcome
            | BoardApiError::UnknownLinkedItem(_)
            | BoardApiError::ClaimedByOther { .. }
            | BoardApiError::ItemDone
            | BoardApiError::OwnWork
            | BoardApiError::NotClaimed
            | BoardApiError::LeaseExpired
            | BoardApiError::Contended
            | BoardApiError::InvalidFields(_) => LoadBoardError::ServerMisbehaved(None),
        })?;
        Ok(BoardView::arrange(snapshot.now, snapshot.cards))
    }

    pub async fn show(&self, name: &ItemName) -> Result<ItemDetail, ShowItemError> {
        self.api.detail(name).await.map_err(|error| match error {
            BoardApiError::NotFound => ShowItemError::NotFound,
            BoardApiError::InvalidFields(fields) => ShowItemError::InvalidFields(fields),
            BoardApiError::Unreachable(fault) => ShowItemError::ServerUnreachable(fault),
            BoardApiError::BoardUnavailable => ShowItemError::BoardUnavailable,
            BoardApiError::BadResponse(fault) => ShowItemError::ServerMisbehaved(Some(fault)),
            BoardApiError::AlreadyExists
            | BoardApiError::UnknownVerifiedItem
            | BoardApiError::VerifiesAVerification
            | BoardApiError::MissingOutcome
            | BoardApiError::UnknownLinkedItem(_)
            | BoardApiError::ClaimedByOther { .. }
            | BoardApiError::ItemDone
            | BoardApiError::OwnWork
            | BoardApiError::NotClaimed
            | BoardApiError::LeaseExpired
            | BoardApiError::Contended => ShowItemError::ServerMisbehaved(None),
        })
    }

    pub async fn add(&self, draft: &Draft) -> Result<Card, AddItemError> {
        self.api.add(draft).await.map_err(|error| match error {
            BoardApiError::AlreadyExists => AddItemError::AlreadyExists,
            BoardApiError::UnknownVerifiedItem => AddItemError::UnknownVerifiedItem,
            BoardApiError::MissingOutcome => AddItemError::MissingOutcome,
            BoardApiError::UnknownLinkedItem(item) => AddItemError::UnknownLinkedItem(item),
            BoardApiError::VerifiesAVerification => AddItemError::VerifiesAVerification,
            BoardApiError::InvalidFields(fields) => AddItemError::InvalidFields(fields),
            BoardApiError::Unreachable(fault) => AddItemError::ServerUnreachable(fault),
            BoardApiError::BoardUnavailable => AddItemError::BoardUnavailable,
            BoardApiError::BadResponse(fault) => AddItemError::ServerMisbehaved(Some(fault)),
            BoardApiError::NotFound
            | BoardApiError::ClaimedByOther { .. }
            | BoardApiError::ItemDone
            | BoardApiError::OwnWork
            | BoardApiError::NotClaimed
            | BoardApiError::LeaseExpired
            | BoardApiError::Contended => AddItemError::ServerMisbehaved(None),
        })
    }

    pub async fn claim(&self, name: &ItemName, plume: &PlumeName) -> Result<Card, ClaimItemError> {
        self.api
            .claim(name, plume)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => ClaimItemError::NotFound,
                BoardApiError::ClaimedByOther { by } => ClaimItemError::ClaimedByOther { by },
                BoardApiError::ItemDone => ClaimItemError::AlreadyDone,
                BoardApiError::OwnWork => ClaimItemError::OwnWork,
                BoardApiError::Contended => ClaimItemError::Contended,
                BoardApiError::InvalidFields(fields) => ClaimItemError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => ClaimItemError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => ClaimItemError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => ClaimItemError::ServerMisbehaved(Some(fault)),
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::NotClaimed
                | BoardApiError::LeaseExpired => ClaimItemError::ServerMisbehaved(None),
            })
    }

    pub async fn assign_item(&self, assignee: &Assignee) -> Result<Option<Card>, AssignItemError> {
        self.api
            .assign_item(assignee)
            .await
            .map_err(|error| match error {
                BoardApiError::Contended => AssignItemError::Contended,
                BoardApiError::InvalidFields(fields) => AssignItemError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => AssignItemError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => AssignItemError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => AssignItemError::ServerMisbehaved(Some(fault)),
                BoardApiError::NotFound
                | BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::ClaimedByOther { .. }
                | BoardApiError::ItemDone
                | BoardApiError::OwnWork
                | BoardApiError::NotClaimed
                | BoardApiError::LeaseExpired => AssignItemError::ServerMisbehaved(None),
            })
    }

    pub async fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> Result<Card, ActOnClaimError> {
        self.api
            .act(name, plume, action)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => ActOnClaimError::NotFound,
                BoardApiError::NotClaimed => ActOnClaimError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => ActOnClaimError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => ActOnClaimError::LeaseExpired,
                BoardApiError::ItemDone => ActOnClaimError::AlreadyDone,
                BoardApiError::Contended => ActOnClaimError::Contended,
                BoardApiError::InvalidFields(fields) => ActOnClaimError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => ActOnClaimError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => ActOnClaimError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => ActOnClaimError::ServerMisbehaved(Some(fault)),
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::OwnWork => ActOnClaimError::ServerMisbehaved(None),
            })
    }

    pub async fn save_progress(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        note: &ProgressNote,
    ) -> Result<(), SaveProgressError> {
        self.api
            .save_progress(name, plume, note)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => SaveProgressError::NotFound,
                BoardApiError::NotClaimed => SaveProgressError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => SaveProgressError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => SaveProgressError::LeaseExpired,
                BoardApiError::ItemDone => SaveProgressError::AlreadyDone,
                BoardApiError::Contended => SaveProgressError::Contended,
                BoardApiError::InvalidFields(fields) => SaveProgressError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => SaveProgressError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => SaveProgressError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => {
                    SaveProgressError::ServerMisbehaved(Some(fault))
                }
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::OwnWork => SaveProgressError::ServerMisbehaved(None),
            })
    }

    pub async fn submit(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        submission: &Submission,
    ) -> Result<(), SubmitItemError> {
        self.api
            .submit(name, plume, submission)
            .await
            .map_err(|error| match error {
                BoardApiError::NotFound => SubmitItemError::NotFound,
                BoardApiError::NotClaimed => SubmitItemError::NotClaimed,
                BoardApiError::ClaimedByOther { by } => SubmitItemError::ClaimedByOther { by },
                BoardApiError::LeaseExpired => SubmitItemError::LeaseExpired,
                BoardApiError::ItemDone => SubmitItemError::AlreadyDone,
                BoardApiError::Contended => SubmitItemError::Contended,
                BoardApiError::InvalidFields(fields) => SubmitItemError::InvalidFields(fields),
                BoardApiError::Unreachable(fault) => SubmitItemError::ServerUnreachable(fault),
                BoardApiError::BoardUnavailable => SubmitItemError::BoardUnavailable,
                BoardApiError::BadResponse(fault) => SubmitItemError::ServerMisbehaved(Some(fault)),
                BoardApiError::AlreadyExists
                | BoardApiError::UnknownVerifiedItem
                | BoardApiError::VerifiesAVerification
                | BoardApiError::MissingOutcome
                | BoardApiError::UnknownLinkedItem(_)
                | BoardApiError::OwnWork => SubmitItemError::ServerMisbehaved(None),
            })
    }
}
