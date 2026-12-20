use std::ops::Add;

/// The tokens a harness reported for a session, counted by what they were spent on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl TokenUsage {
    pub fn total(&self) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
    }
}

impl Add for TokenUsage {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            input: self.input.saturating_add(other.input),
            output: self.output.saturating_add(other.output),
            cache_read: self.cache_read.saturating_add(other.cache_read),
            cache_write: self.cache_write.saturating_add(other.cache_write),
        }
    }
}

/// Money in millionths of a dollar, so that prices of a fraction of a cent per million tokens
/// add up without rounding.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Micros(pub u64);

impl Add for Micros {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

/// What one session cost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionCost {
    Priced(Micros),
    /// The harness reported tokens, but the price table has nothing for the model.
    Unpriced,
    /// The harness reported no tokens. That is not zero tokens.
    NotReported,
}

/// The cost of everything that worked on an item. Sessions that cannot be priced are counted, not
/// guessed at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemCost {
    pub priced: Micros,
    pub unpriced: u32,
    pub not_reported: u32,
}

impl ItemCost {
    #[must_use]
    pub fn with(self, session: SessionCost) -> Self {
        match session {
            SessionCost::Priced(cost) => Self {
                priced: self.priced + cost,
                ..self
            },
            SessionCost::Unpriced => Self {
                unpriced: self.unpriced.saturating_add(1),
                ..self
            },
            SessionCost::NotReported => Self {
                not_reported: self.not_reported.saturating_add(1),
                ..self
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ItemCost, Micros, SessionCost, TokenUsage};

    #[test]
    fn a_cost_counts_what_it_cannot_price_instead_of_adding_zero() {
        let cost = ItemCost::default()
            .with(SessionCost::Priced(Micros(7)))
            .with(SessionCost::Unpriced)
            .with(SessionCost::NotReported)
            .with(SessionCost::NotReported);
        assert_eq!(cost.priced, Micros(7));
        assert_eq!((cost.unpriced, cost.not_reported), (1, 2));
    }

    #[test]
    fn usages_add_up_by_kind() {
        let one = TokenUsage {
            input: 1,
            output: 2,
            cache_read: 3,
            cache_write: 4,
        };
        let sum = one + one;
        assert_eq!(sum.output, 4);
        assert_eq!(sum.total(), 20);
    }

    #[test]
    fn money_adds_up() {
        assert_eq!(Micros(5) + Micros(6), Micros(11));
    }
}
