use std::future::Future;

use plumage_client_domain::{Brief, Card, ItemDetail, Links};
use plumage_kernel::{Fault, ItemName, PlumeName, ReleaseReason, RepoName, Tag, Title, UnixMillis};

/// The board as the server last saw it, with the server's own clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub now: UnixMillis,
    pub cards: Vec<Card>,
}

/// A new item to put on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: ItemName,
    pub title: Title,
    /// The work item this checks; `None` makes it a work item.
    pub verifies: Option<ItemName>,
    pub tags: Vec<Tag>,
    /// The server refuses work whose brief has no outcome.
    pub brief: Brief,
    pub links: Links,
}

/// The plume to assign an item to, and what it can work on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignee {
    pub plume: PlumeName,
    /// Only items in this repo are offered.
    pub repo: RepoName,
    /// Items sharing any of these come first.
    pub tags: Vec<Tag>,
}

/// What a plume does with an item it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimAction {
    Renew,
    /// Giving up keeps the item from being assigned to the plume again.
    Release(ReleaseReason),
    Complete,
}

/// Every answer the board server can give, named by its `ErrorReason`.
#[derive(Debug, thiserror::Error)]
pub enum BoardApiError {
    #[error("there is no item with this name")]
    NotFound,
    #[error("an item with this name exists")]
    AlreadyExists,
    #[error("the item to verify does not exist")]
    UnknownVerifiedItem,
    #[error("a verification can only verify work")]
    VerifiesAVerification,
    #[error("a work item needs an outcome: one sentence saying what is true once it is done")]
    MissingOutcome,
    #[error("there is no item named {0} to link to")]
    UnknownLinkedItem(ItemName),
    #[error("{by} holds this item")]
    ClaimedByOther { by: PlumeName },
    #[error("this item is done")]
    ItemDone,
    #[error("a plume cannot verify work it built")]
    OwnWork,
    #[error("nobody holds this item")]
    NotClaimed,
    #[error("the claim lapsed before it was renewed")]
    LeaseExpired,
    #[error("other plumes kept changing this item")]
    Contended,
    #[error("the server rejected {}", .0.join(", "))]
    InvalidFields(Vec<String>),
    #[error("the server cannot reach its board")]
    BoardUnavailable,
    #[error("could not reach the server")]
    Unreachable(#[source] Fault),
    #[error("the server answered in a way this client does not understand")]
    BadResponse(#[source] Fault),
}

/// The board server. Implemented over gRPC in `client/adapters/api`.
pub trait BoardApi: Send + Sync {
    fn snapshot(&self) -> impl Future<Output = Result<Snapshot, BoardApiError>> + Send;

    fn detail(
        &self,
        name: &ItemName,
    ) -> impl Future<Output = Result<ItemDetail, BoardApiError>> + Send;

    fn add(&self, draft: &Draft) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

    fn claim(
        &self,
        name: &ItemName,
        plume: &PlumeName,
    ) -> impl Future<Output = Result<Card, BoardApiError>> + Send;

    /// The item the server picked for the plume, or the one it already holds; `None` when there is
    /// nothing for it to do now. Called by the roost when a fresh session asks `whoami`.
    fn assign_item(
        &self,
        assignee: &Assignee,
    ) -> impl Future<Output = Result<Option<Card>, BoardApiError>> + Send;

    fn act(
        &self,
        name: &ItemName,
        plume: &PlumeName,
        action: ClaimAction,
    ) -> impl Future<Output = Result<Card, BoardApiError>> + Send;
}
