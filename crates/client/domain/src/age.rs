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

#[cfg(test)]
mod tests {
    use plumage_kernel::UnixMillis;

    use super::age_label;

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
}
