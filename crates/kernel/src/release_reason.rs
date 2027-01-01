/// Why a plume gives an item back unfinished.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReleaseReason {
    /// It could not do the item. The only reason that keeps the item from being assigned to it again.
    GaveUp,
    /// The workspace to do the item in could not be prepared.
    WorkspaceFailed,
    /// The item has to wait for smaller items split from it.
    Split,
    /// It cannot go on until a person answers a question.
    AskedQuestion,
    /// It was paused for longer than a claim may be.
    PausedTooLong,
    /// A person removed it from its machine.
    PlumeRemoved,
    /// The item has to wait: work in progress on other plumes' items changes most of the files it
    /// is about, or a verification finds no usable harness besides the one that built the work.
    /// It keeps the item from the plume for a while, but is not giving up: it never flags the item
    /// for a person.
    Overlapping,
    /// Its project was suspended, and the sessions on its items ended.
    ProjectSuspended,
    /// What the item builds on is not on the default branch. Like `Overlapping` it keeps the item
    /// from the plume for a while without counting as giving up.
    BaseMissing,
}

impl ReleaseReason {
    pub fn is_giving_up(self) -> bool {
        match self {
            ReleaseReason::GaveUp => true,
            ReleaseReason::Overlapping
            | ReleaseReason::BaseMissing
            | ReleaseReason::WorkspaceFailed
            | ReleaseReason::ProjectSuspended
            | ReleaseReason::Split
            | ReleaseReason::AskedQuestion
            | ReleaseReason::PausedTooLong
            | ReleaseReason::PlumeRemoved => false,
        }
    }

    pub fn is_holding_back(self) -> bool {
        match self {
            ReleaseReason::Overlapping | ReleaseReason::BaseMissing => true,
            ReleaseReason::GaveUp
            | ReleaseReason::WorkspaceFailed
            | ReleaseReason::ProjectSuspended
            | ReleaseReason::Split
            | ReleaseReason::AskedQuestion
            | ReleaseReason::PausedTooLong
            | ReleaseReason::PlumeRemoved => false,
        }
    }
}
