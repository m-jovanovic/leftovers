//! Turning numbers into words. English only, with fixed month names, so a
//! label always has the same shape whatever the system locale is.

use std::path::Path;

use jiff::{Timestamp, Zoned, tz::TimeZone};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const YEAR: i64 = 365 * DAY;

const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// With a capital first letter.
pub fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

pub fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The written half of a status label: "now", "12 min", "3 h", "9 d", "2 y".
pub fn short_age(at: i64, now: i64) -> String {
    match now.saturating_sub(at) {
        ms if ms < MINUTE => "now".into(),
        ms if ms < HOUR => format!("{} min", ms / MINUTE),
        ms if ms < DAY => format!("{} h", ms / HOUR),
        ms if ms < YEAR => format!("{} d", ms / DAY),
        ms => format!("{} y", ms / YEAR),
    }
}

/// "less than a minute", "12 days", "2 years".
pub fn long_age(at: i64, now: i64) -> String {
    let count = |ms: i64, unit: i64, one, many| plural((ms / unit) as usize, one, many);
    match now.saturating_sub(at) {
        ms if ms < MINUTE => "less than a minute".into(),
        ms if ms < HOUR => count(ms, MINUTE, "minute", "minutes"),
        ms if ms < DAY => count(ms, HOUR, "hour", "hours"),
        ms if ms < YEAR => count(ms, DAY, "day", "days"),
        ms => count(ms, YEAR, "year", "years"),
    }
}

/// "12 days ago", "just now".
pub fn time_ago(at: i64, now: i64) -> String {
    if now.saturating_sub(at) < MINUTE {
        "just now".into()
    } else {
        format!("{} ago", long_age(at, now))
    }
}

/// "Today", "14 Dec", or "Mar 2024" once a day no longer helps. Local time.
pub fn short_date(at: i64, now: i64) -> String {
    let date = local(at);
    if date.date() == local(now).date() {
        "Today".into()
    } else if now.saturating_sub(at) < YEAR {
        format!("{} {}", date.day(), month(&date))
    } else {
        format!("{} {}", month(&date), date.year())
    }
}

/// "14 Dec 2026, 09:05". Local time.
pub fn full_date(at: i64) -> String {
    let date = local(at);
    let (day, month, year) = (date.day(), month(&date), date.year());
    format!("{day} {month} {year}, {:02}:{:02}", date.hour(), date.minute())
}

fn local(at: i64) -> Zoned {
    Timestamp::from_millisecond(at).unwrap_or_default().to_zoned(TimeZone::system())
}

fn month(date: &Zoned) -> &'static str {
    MONTHS[date.month() as usize - 1]
}

pub fn bytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1024f64.powi(2);
    let gb = mb / 1024.;
    if mb < 1. {
        "under 1 MB".into()
    } else if mb < 1000. {
        format!("{} MB", mb.round())
    } else if gb < 10. {
        format!("{gb:.1} GB")
    } else {
        format!("{} GB", gb.round())
    }
}

/// "3 days", "1 week", "6 hours".
pub fn hours(hours: u32) -> String {
    let (count, one, many) = match hours {
        168.. if hours.is_multiple_of(168) => (hours / 168, "week", "weeks"),
        24.. if hours.is_multiple_of(24) => (hours / 24, "day", "days"),
        _ => (hours, "hour", "hours"),
    };
    plural(count as usize, one, many)
}

/// "/Users/sam/code" to "~/code". For display only; copying always uses the
/// full path.
pub fn short_path(path: &Path) -> String {
    let full = path.display().to_string();
    match home_length(&full) {
        Some(length) => format!("~{}", &full[length..]),
        None => full,
    }
}

/// Goes by the shape of the path, not by who runs the app.
fn home_length(path: &str) -> Option<usize> {
    let (parent, separator) = if path.starts_with("/home/") {
        ("/home/".len(), '/')
    } else if path.starts_with("/Users/") {
        ("/Users/".len(), '/')
    } else if path.starts_with(|c: char| c.is_ascii_alphabetic())
        && path[1..].starts_with(r":\Users\")
    {
        (r"C:\Users\".len(), '\\')
    } else {
        return None;
    };
    let name = path[parent..].find(separator).unwrap_or(path.len() - parent);
    (name > 0).then_some(parent + name)
}

/// "a, b and c".
pub fn join_words(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [only] => only.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{DAY, HOUR, at, now};

    #[test]
    fn ages() {
        for (ms, short, long) in [
            (0, "now", "less than a minute"),
            (60_000, "1 min", "1 minute"),
            (59 * 60_000, "59 min", "59 minutes"),
            (HOUR, "1 h", "1 hour"),
            (24 * HOUR - 1, "23 h", "23 hours"),
            (DAY, "1 d", "1 day"),
            (132 * DAY, "132 d", "132 days"),
            (800 * DAY, "2 y", "2 years"),
        ] {
            assert_eq!(short_age(now() - ms, now()), short);
            assert_eq!(long_age(now() - ms, now()), long);
        }
        assert_eq!(time_ago(now() - 12 * DAY, now()), "12 days ago");
    }

    #[test]
    fn a_clock_that_ran_ahead_is_now() {
        assert_eq!(short_age(now() + HOUR, now()), "now");
        assert_eq!(time_ago(now() + HOUR, now()), "just now");
    }

    #[test]
    fn dates_fit_a_label() {
        assert_eq!(short_date(now() - HOUR, now()), "Today");
        assert_eq!(short_date(now() - 9 * DAY, now()), "14 Dec");
        assert_eq!(short_date(at(2024, 3, 5, 0, 0), now()), "Mar 2024");
        assert_eq!(full_date(at(2026, 1, 2, 9, 5)), "2 Jan 2026, 09:05");
        // Out of range must not panic.
        full_date(i64::MAX);
        short_date(i64::MIN, i64::MAX);
    }

    #[test]
    fn memory() {
        assert_eq!(bytes(1000), "under 1 MB");
        assert_eq!(bytes(312 << 20), "312 MB");
        assert_eq!(bytes((1.44 * 1024f64.powi(3)) as u64), "1.4 GB");
        assert_eq!(bytes((12.6 * 1024f64.powi(3)) as u64), "13 GB");
    }

    #[test]
    fn limits_the_way_people_say_them() {
        assert_eq!(
            [1, 6, 24, 36, 72, 168, 336].map(hours),
            ["1 hour", "6 hours", "1 day", "36 hours", "3 days", "1 week", "2 weeks"]
        );
    }

    #[test]
    fn shortens_the_home_folder_on_every_system() {
        for (full, short) in [
            ("/Users/sam/code/app", "~/code/app"),
            ("/home/sam", "~"),
            (r"C:\Users\Sam\code", r"~\code"),
            ("/opt/home/sam/x", "/opt/home/sam/x"),
            ("/home/", "/home/"),
            ("", ""),
            ("é:/x", "é:/x"),
        ] {
            assert_eq!(short_path(Path::new(full)), short);
        }
    }

    #[test]
    fn joins_words() {
        let words = ["a", "b", "c"].map(String::from);
        assert_eq!(join_words(&words), "a, b and c");
        assert_eq!(join_words(&words[..2]), "a and b");
        assert_eq!(join_words(&words[..1]), "a");
        assert_eq!(join_words(&[]), "");
    }
}
