use std::time::Duration;

/// A moment in time, as milliseconds since the Unix epoch.
///
/// Pure crates never read the clock; they receive one of these from a `Clock` port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UnixMillis(i64);

impl UnixMillis {
    pub const fn new(millis: i64) -> Self {
        Self(millis)
    }

    pub const fn get(self) -> i64 {
        self.0
    }

    #[must_use]
    pub fn plus(self, duration: Duration) -> Self {
        let millis = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
        Self(self.0.saturating_add(millis))
    }

    /// How long ago `earlier` was, seen from `self`. Zero if `earlier` is in the future.
    pub fn since(self, earlier: Self) -> Duration {
        let millis = self.0.saturating_sub(earlier.0);
        Duration::from_millis(u64::try_from(millis).unwrap_or(0))
    }
}

/// How long a roost may go without asking for work in a repo before the repo counts as unserved.
pub const ROOST_SILENT: Duration = Duration::from_mins(10);

#[cfg(test)]
mod tests {
    use super::UnixMillis;
    use std::time::Duration;

    #[test]
    fn adds_and_measures_durations() {
        let start = UnixMillis::new(1_000);
        let later = start.plus(Duration::from_secs(2));

        assert_eq!(later, UnixMillis::new(3_000));
        assert_eq!(later.since(start), Duration::from_secs(2));
        assert_eq!(start.since(later), Duration::ZERO);
    }

    #[test]
    fn saturates_instead_of_overflowing() {
        assert_eq!(
            UnixMillis::new(i64::MAX).plus(Duration::from_secs(1)),
            UnixMillis::new(i64::MAX)
        );
    }
}
