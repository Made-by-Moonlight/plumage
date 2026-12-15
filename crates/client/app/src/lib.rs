//! What a person or plume can do with the board, whatever screen or command line drives it.

mod board;
mod port;

pub use board::{ActOnClaimError, AddItemError, BoardActions, ClaimItemError, LoadBoardError};
pub use plumage_client_domain::{BoardView, Card, CardState, Column, ColumnKind, age_label};
pub use port::{BoardApi, BoardApiError, ClaimAction, Draft, Snapshot};
