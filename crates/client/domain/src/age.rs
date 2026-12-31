use std::time::Duration;

use plumage_kernel::UnixMillis;

pub fn age_label(now: UnixMillis, then: UnixMillis) -> String {
    let age = now.since(then);
    let secs = age.as_secs();
    if age < Duration::from_secs(60) {
        format!("{secs} s")
    } else if age < Duration::from_hours(1) {
        format!("{} min", secs / 60)
    } else if age < Duration::from_hours(48) {
        format!("{} h", secs / 3600)
    } else {
        format!("{} d", secs / 86_400)
    }
}

pub fn span_label(span: Duration) -> String {
    let secs = span.as_secs();
    if span < Duration::from_mins(1) {
        format!("{secs} s")
    } else if span < Duration::from_hours(1) {
        format!("{} min", secs / 60)
    } else if span < Duration::from_hours(48) {
        two_units(secs / 3600, "h", (secs % 3600) / 60, "min")
    } else {
        two_units(secs / 86_400, "d", (secs % 86_400) / 3600, "h")
    }
}

fn two_units(big: u64, big_unit: &str, small: u64, small_unit: &str) -> String {
    if small == 0 {
        format!("{big} {big_unit}")
    } else {
        format!("{big} {big_unit} {small} {small_unit}")
    }
}

#[cfg(test)]
mod tests {
    use plumage_kernel::UnixMillis;

    use std::time::Duration;

    use super::{age_label, span_label};

    fn ago(secs: i64) -> String {
        age_label(UnixMillis::new(secs * 1000), UnixMillis::new(0))
    }

    #[test]
    fn picks_the_coarsest_useful_unit() {
        assert_eq!(ago(0), "0 s");
        assert_eq!(ago(59), "59 s");
        assert_eq!(ago(60), "1 min");
        assert_eq!(ago(3599), "59 min");
        assert_eq!(ago(3600), "1 h");
        assert_eq!(ago(47 * 3600), "47 h");
        assert_eq!(ago(48 * 3600), "2 d");
    }

    #[test]
    fn treats_future_times_as_now() {
        assert_eq!(age_label(UnixMillis::new(0), UnixMillis::new(5000)), "0 s");
    }

    #[test]
    fn spans_read_as_two_units_at_most() {
        let span = |secs| span_label(Duration::from_secs(secs));
        assert_eq!(span(59), "59 s");
        assert_eq!(span(20 * 60), "20 min");
        assert_eq!(span(3600 + 12 * 60), "1 h 12 min");
        assert_eq!(span(2 * 3600), "2 h");
        assert_eq!(span(3 * 86_400 + 5 * 3600), "3 d 5 h");
    }
}
