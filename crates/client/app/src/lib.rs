//! What a person or plume can do with the board, whatever screen or command line drives it.

mod board;
mod port;

pub use board::{
    ActOnClaimError, AddItemError, AssignItemError, BoardActions, ClaimItemError, LoadBoardError,
    ShowItemError,
};
pub use plumage_client_domain::{
    BoardView, Brief, Card, CardState, Column, ColumnKind, ItemDetail, Links, ProgressEntry,
    WorkResult, age_label,
};
pub use port::{Assignee, BoardApi, BoardApiError, ClaimAction, Draft, Snapshot};
