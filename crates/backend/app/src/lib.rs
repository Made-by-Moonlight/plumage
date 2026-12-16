//! Board use cases and the ports they drive.

mod act_on_claim;
mod add_item;
mod allow_item;
mod assign_item;
mod claim_item;
mod get_item;
mod list_board;
mod ports;
mod report_checks;
mod save_progress;
mod submit_item;

pub use act_on_claim::{ActOnClaim, ActOnClaimError, ClaimAction};
pub use add_item::{AddItem, AddItemError, NewItem};
pub use allow_item::{AllowItem, AllowItemError};
pub use assign_item::{AssignItem, AssignItemError};
pub use claim_item::{ClaimItem, ClaimItemError};
pub use get_item::{GetItem, GetItemError, ItemView};
pub use list_board::{Board, ListBoard, ListBoardError};
pub use ports::{
    Change, Clock, Detail, InsertError, ItemStore, ItemStoreError, Revision, Stored, TakeError,
    UpdateError,
};
pub use report_checks::{CheckReport, ReportChecks, ReportChecksError};
pub use save_progress::{SaveProgress, SaveProgressError};
pub use submit_item::{Submission, SubmitItem, SubmitItemError};

/// How many times a use case rereads an item after losing a race to update it.
pub const MAX_ATTEMPTS: usize = 3;
