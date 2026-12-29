use crate::{GateKind, Line};

/// Why verified work is not merged and waits for a person to merge it, and where its pull request
/// is. It lasts until the pull request is merged or closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeWait {
    pub why: Line,
    pub pull_request: Line,
    /// The gate the work is held at, if a gate holds it.
    pub gate: Option<GateKind>,
}
