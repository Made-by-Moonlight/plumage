use crate::{PlumeName, Remark, UnixMillis};

/// Why and by whom a person took an item off the work. The item stays on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withdrawal {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub reason: Remark,
}

/// A part of an item a person can change once it is on the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ItemField {
    Outcome,
    Checks,
    Needs,
    Paths,
    OutOfScope,
    Tags,
    Reads,
    Repo,
    Level,
    Priority,
    Project,
    HoldForApproval,
}

/// One field a person changed, with what it held before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldChange {
    pub field: ItemField,
    pub was: Vec<String>,
}

/// The fields one person changed at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemEdit {
    pub by: PlumeName,
    pub at: UnixMillis,
    pub changes: Vec<FieldChange>,
}
