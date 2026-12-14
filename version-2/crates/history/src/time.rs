//! Date parsing for history files and launcher databases, without a date library.

/// Days since 1970-01-01 for a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn num(s: &str) -> Option<i64> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// Unix seconds from a number of seconds, a number of milliseconds (13+ digits), or a UTC
/// date such as `2024-05-01`, `2024-05-01 18:30:00` or `2024-05-01T18:30:00Z`.
/// Timezone offsets other than `Z` are not accepted, so no time is silently shifted.
pub fn parse(text: &str) -> Option<i64> {
    let t = text.trim();
    if let Some(n) = num(t) {
        return Some(if t.len() >= 13 { n / 1000 } else { n });
    }
    let t = t
        .strip_suffix('Z')
        .or_else(|| t.strip_suffix(" UTC"))
        .unwrap_or(t);
    let (date, clock) = match t.split_once(['T', ' ']) {
        Some((d, c)) => (d, Some(c)),
        None => (t, None),
    };
    let mut parts = date.split('-');
    let (y, m, d) = (
        num(parts.next()?)?,
        num(parts.next()?)?,
        num(parts.next()?)?,
    );
    if parts.next().is_some() || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let mut secs = 0;
    if let Some(clock) = clock {
        // drop fractional seconds
        let clock = clock.split('.').next()?;
        let mut parts = clock.split(':');
        let h = num(parts.next()?)?;
        let min = num(parts.next()?)?;
        let s = parts.next().map(num).unwrap_or(Some(0))?;
        if parts.next().is_some() || h > 23 || min > 59 || s > 60 {
            return None;
        }
        secs = h * 3600 + min * 60 + s;
    }
    Some(days_from_civil(y, m, d) * 86_400 + secs)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn parses_numbers_and_utc_dates() {
        assert_eq!(parse("1700000000"), Some(1_700_000_000));
        assert_eq!(parse("1700000000123"), Some(1_700_000_000));
        assert_eq!(parse("1970-01-01"), Some(0));
        assert_eq!(parse("2024-02-29 12:00:00"), Some(1_709_208_000));
        assert_eq!(parse("2024-02-29T12:00:00.5Z"), Some(1_709_208_000));
        assert_eq!(parse("2024-02-29T12:00"), Some(1_709_208_000));
        assert_eq!(parse("2024-13-01"), None);
        assert_eq!(parse("2024-01-01T10:00:00+02:00"), None);
        assert_eq!(parse("yesterday"), None);
        assert_eq!(parse("-5"), None);
    }
}
