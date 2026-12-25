//! Reads times and says how long something took.

pub const HOUR: i64 = 60 * 60 * 1000;

/// "59 minutes", "47 hours" and "2 days".
pub fn duration(ms: i64) -> String {
    let (count, unit) = match ms / (HOUR / 60) {
        0 => return "less than a minute".to_owned(),
        minutes @ 1..60 => (minutes, "minute"),
        minutes if minutes < 48 * 60 => (minutes / 60, "hour"),
        minutes => (minutes / (24 * 60), "day"),
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// RFC 3339 with up to nine decimals and a zone, as Docker and GitHub write it,
/// in milliseconds since the Unix epoch. `None` for Docker's zero time, which
/// means "never", and for anything that is not a time.
pub fn parse(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (13, b':'), (16, b':')];
    if bytes.len() < 20
        || !matches!(bytes[10], b'T' | b't' | b' ')
        || separators.iter().any(|&(at, separator)| bytes[at] != separator)
    {
        return None;
    }
    let number = |from: usize, to: usize| digits(&bytes[from..to]);
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    // 60 is a leap second.
    if !(1..=12).contains(&month)
        || !(1..=days_in(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let mut rest = &bytes[19..];
    let mut millis = 0;
    if let Some(decimals) = rest.strip_prefix(b".") {
        let length = decimals.iter().take_while(|byte| byte.is_ascii_digit()).count();
        if length == 0 {
            return None;
        }
        for place in 0..3 {
            millis = millis * 10 + decimals[..length].get(place).map_or(0, |c| i64::from(c - b'0'));
        }
        rest = &decimals[length..];
    }
    let offset_minutes = match rest {
        b"Z" | b"z" => 0,
        [sign @ (b'+' | b'-'), h1, h2, b':', m1, m2] => {
            let (hours, minutes) = (digits(&[*h1, *h2])?, digits(&[*m1, *m2])?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            (hours * 60 + minutes) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => return None,
    };

    let minutes = (days_since_epoch(year, month, day) * 24 + hour) * 60 + minute - offset_minutes;
    Some((minutes * 60 + second) * 1000 + millis).filter(|&time| time > 0)
}

fn digits(bytes: &[u8]) -> Option<i64> {
    bytes
        .iter()
        .try_fold(0, |sum, byte| byte.is_ascii_digit().then(|| sum * 10 + i64::from(byte - b'0')))
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn days_since_epoch(year: i64, month: i64, day: i64) -> i64 {
    // Leap days before the first of January of a year, from year 0.
    let leap_days = |year: i64| (year + 3) / 4 - (year + 99) / 100 + (year + 399) / 400;
    let before_year = (year - 1970) * 365 + leap_days(year) - leap_days(1970);
    before_year + (1..month).map(|month| days_in(year, month)).sum::<i64>() + day - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_well() {
        const MINUTE: i64 = HOUR / 60;
        for (ms, text) in [
            (MINUTE - 1, "less than a minute"),
            (MINUTE, "1 minute"),
            (59 * MINUTE, "59 minutes"),
            (HOUR, "1 hour"),
            (47 * HOUR, "47 hours"),
            (48 * HOUR, "2 days"),
        ] {
            assert_eq!(duration(ms), text);
        }
    }

    #[test]
    fn reads_nanoseconds_and_zones() {
        // Checked with `date -d <time> +%s`.
        assert_eq!(parse("2020-01-06T09:06:59.461876391Z"), Some(1_578_301_619_461));
        assert_eq!(parse("2020-01-06T09:06:59Z"), Some(1_578_301_619_000));
        assert_eq!(parse("2020-01-06T09:06:59.5Z"), Some(1_578_301_619_500));
        assert_eq!(parse("2020-01-06T11:06:59+02:00"), Some(1_578_301_619_000));
        assert_eq!(parse("2020-01-06T03:36:59.000000001-05:30"), Some(1_578_301_619_000));
        assert_eq!(parse("1970-01-01T00:00:01Z"), Some(1_000));
    }

    #[test]
    fn knows_leap_years() {
        assert_eq!(parse("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        assert_eq!(parse("2024-03-01T00:00:00Z"), Some(1_709_251_200_000));
        assert_eq!(parse("2000-03-01T00:00:00Z"), Some(951_868_800_000));
        assert_eq!(parse("2100-03-01T00:00:00Z"), Some(4_107_542_400_000));
        assert_eq!(parse("2023-12-31T23:59:59Z"), Some(1_704_067_199_000));
        assert_eq!(parse("2023-02-29T00:00:00Z"), None);
        assert_eq!(parse("2100-02-29T00:00:00Z"), None);
    }

    #[test]
    fn the_zero_time_means_never() {
        assert_eq!(parse("0001-01-01T00:00:00Z"), None);
        assert_eq!(parse("0001-01-01T00:00:00+01:00"), None);
    }

    #[test]
    fn refuses_anything_else() {
        for text in [
            "",
            "yesterday",
            "2020-01-06",
            "2020-01-06T09:06:59",
            "2020-01-06T09:06:59.Z",
            "2020-01-06T09:06:59+0200",
            "2020-01-06T09:06:59 +0200 CEST",
            "2020-13-06T09:06:59Z",
            "2020-00-06T09:06:59Z",
            "2020-01-32T09:06:59Z",
            "2020-01-06T24:06:59Z",
            "2020-01-06T09:06:59Zz",
            "2020-01-06T09:06:59+24:00",
            "2020-01-06T09:06:59+01:60",
            "+020-01-06T09:06:59Z",
            "2020-01-06T09:06:5\u{e9}Z",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
