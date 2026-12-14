use std::fmt;

#[derive(Debug, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub location: String,
    pub problem: String,
    pub fix: String,
}

impl Violation {
    pub fn new(
        rule: &'static str,
        location: impl Into<String>,
        problem: impl Into<String>,
        fix: impl Into<String>,
    ) -> Self {
        Self {
            rule,
            location: location.into(),
            problem: problem.into(),
            fix: fix.into(),
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "error[{}] {}", self.rule, self.location)?;
        writeln!(f, "  problem: {}", self.problem)?;
        write!(f, "  fix:     {}", self.fix)
    }
}
