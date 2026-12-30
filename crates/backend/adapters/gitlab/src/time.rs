use plumage_kernel::UnixMillis;

fn number(text: &str) -> Option<i64> {
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let Ok(found) = text.parse() else {
        return None;
    };
    Some(found)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let shifted = (month + 9) % 12;
    let of_year = (153 * shifted + 2) / 5 + day - 1;
    let of_day = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_day - 719_468
}

fn milliseconds(fraction: &str) -> Option<i64> {
    number(fraction)?;
    let kept: String = fraction.chars().take(3).collect();
    let missing = 3_usize.saturating_sub(kept.len());
    let scale = (0..missing).fold(1, |scale, _| scale * 10);
    Some(number(&kept)? * scale)
}

fn offset_minutes(zone: &str) -> Option<i64> {
    if zone == "Z" {
        return Some(0);
    }
    let sign = match zone.chars().next()? {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let (hours, minutes) = zone.get(1..)?.split_once(':')?;
    Some(sign * (number(hours)? * 60 + number(minutes)?))
}

pub(crate) fn instant(text: &str) -> Option<UnixMillis> {
    let (date, rest) = text.trim().split_once('T')?;
    let zone_at = rest.find(['Z', '+', '-'])?;
    let (clock, zone) = rest.split_at(zone_at);
    let (clock, fraction) = match clock.split_once('.') {
        Some((clock, fraction)) => (clock, milliseconds(fraction)?),
        None => (clock, 0),
    };
    let mut date = date.split('-');
    let mut clock = clock.split(':');
    let (year, month, day) = (
        number(date.next()?)?,
        number(date.next()?)?,
        number(date.next()?)?,
    );
    let (hour, minute, second) = (
        number(clock.next()?)?,
        number(clock.next()?)?,
        number(clock.next()?)?,
    );
    let fine = (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 61
        && date.next().is_none()
        && clock.next().is_none();
    let offset = offset_minutes(zone)?;
    fine.then(|| {
        let seconds =
            days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second
                - offset * 60;
        UnixMillis::new(seconds * 1_000 + fraction)
    })
}

#[cfg(test)]
mod tests {
    use plumage_kernel::UnixMillis;

    use super::instant;

    #[test]
    fn reads_the_times_gitlab_writes() {
        assert_eq!(
            instant("2026-12-29T20:45:23.123Z"),
            Some(UnixMillis::new(1_798_577_123_123))
        );
        assert_eq!(
            instant("2026-12-29T20:45:23.5Z"),
            Some(UnixMillis::new(1_798_577_123_500))
        );
        assert_eq!(
            instant("2026-12-29T21:45:23.000+01:00"),
            Some(UnixMillis::new(1_798_577_123_000))
        );
        assert_eq!(
            instant("1970-01-01T00:00:01Z"),
            Some(UnixMillis::new(1_000))
        );
    }

    #[test]
    fn refuses_what_is_not_a_time() {
        assert_eq!(instant("yesterday"), None);
        assert_eq!(instant("2026-13-01T00:00:00Z"), None);
        assert_eq!(instant("2026-12-29T20:45:23"), None);
    }
}
