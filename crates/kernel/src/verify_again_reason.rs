use std::fmt;

/// Why work that was verified is verified once more before it can land.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VerifyAgainReason {
    /// The work's own diff changed after its verification passed.
    DiffChanged,
}

impl VerifyAgainReason {
    pub fn as_str(self) -> &'static str {
        match self {
            VerifyAgainReason::DiffChanged => "diff-changed",
        }
    }
}

impl fmt::Display for VerifyAgainReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
