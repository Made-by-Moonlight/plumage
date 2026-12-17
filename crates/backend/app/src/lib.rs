//! Board use cases and the ports they drive.

mod act_on_claim;
mod add_item;
mod allow_item;
mod answer_question;
mod ask_question;
mod assign_item;
mod claim_item;
mod get_item;
mod list_board;
mod list_questions;
mod on_question;
mod ports;
mod report_checks;
mod request_context;
mod save_progress;
mod submit_item;
mod withdraw_question;

pub use act_on_claim::{ActOnClaim, ActOnClaimError, ClaimAction};
pub use add_item::{AddItem, AddItemError, NewItem};
pub use allow_item::{AllowItem, AllowItemError};
pub use answer_question::{AnswerQuestion, AnswerQuestionError};
pub use ask_question::{AskQuestion, AskQuestionError};
pub use assign_item::{AssignItem, AssignItemError};
pub use claim_item::{ClaimItem, ClaimItemError};
pub use get_item::{GetItem, GetItemError, ItemView};
pub use list_board::{Board, ListBoard, ListBoardError};
pub use list_questions::{AskedQuestion, ListQuestions, ListQuestionsError, Questions};
pub use ports::{
    Change, Clock, Detail, InsertError, ItemStore, ItemStoreError, Revision, Stored, TakeError,
    UpdateError,
};
pub use report_checks::{CheckReport, ReportChecks, ReportChecksError};
pub use request_context::{RequestContext, RequestContextError};
pub use save_progress::{SaveProgress, SaveProgressError};
pub use submit_item::{Submission, SubmitItem, SubmitItemError};
pub use withdraw_question::{WithdrawQuestion, WithdrawQuestionError};

/// How many times a use case rereads an item after losing a race to update it.
pub const MAX_ATTEMPTS: usize = 3;
