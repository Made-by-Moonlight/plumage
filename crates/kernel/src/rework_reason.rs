use std::fmt;

/// Why work that was verified needs putting right again before it can land.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReworkReason {
    /// The work no longer merges cleanly into the default branch.
    Conflict,
    /// The forge's checks failed for the commit.
    CiFailed,
}

impl ReworkReason {
    pub fn as_str(self) -> &'static str {
        match self {
            ReworkReason::Conflict => "conflict",
            ReworkReason::CiFailed => "ci-failed",
        }
    }
}

impl fmt::Display for ReworkReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a rework whose verification failed waits for a person instead of being fixed again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReworkStuck {
    /// The verdict names a fault the verdict before it named too.
    SameFault,
    /// The verdict names nothing to fix.
    NothingToFix,
    /// Reworks have failed three times.
    ThirdFailed,
}

/// How often verified work that cannot land goes back to be put right before a person is asked.
pub const MOST_REWORKS_TO_LAND: usize = 2;
