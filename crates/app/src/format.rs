//! Turning numbers into words. English only, with fixed month names, so a
//! label always has the same shape whatever the system locale is.

use std::path::Path;

pub fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

/// The written half of a status label: "now", "12 min", "3 h", "9 d", "2 y".
pub fn short_age(_at: i64, _now: i64) -> String {
    String::new()
}

/// "12 days ago", "just now".
pub fn time_ago(_at: i64, _now: i64) -> String {
    String::new()
}

/// "Today", "14 Dec", or "Mar 2024". Local time.
pub fn short_date(_at: i64, _now: i64) -> String {
    String::new()
}

/// "14 Dec 2026, 09:05". Local time.
pub fn full_date(_at: i64) -> String {
    String::new()
}

pub fn bytes(_bytes: u64) -> String {
    String::new()
}

/// "3 days", "1 week", "6 hours".
pub fn hours(_hours: u32) -> String {
    String::new()
}

/// "/Users/sam/code" to "~/code". For display only; copying always uses the
/// full path.
pub fn short_path(path: &Path) -> String {
    path.display().to_string()
}
