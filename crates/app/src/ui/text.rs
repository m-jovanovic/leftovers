//! Names and commands come from other people's repositories and containers.
//! Before one is drawn, anything that could change how it reads is spelled out.

use leftovers::cleanup::is_hidden;

/// Spells out line breaks, control characters, invisible characters, marks
/// that turn the reading direction around, and blanks that are not a space.
pub fn visible(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => shown.push_str("\\n"),
            '\r' => shown.push_str("\\r"),
            '\t' => shown.push_str("\\t"),
            ' ' => shown.push(' '),
            c if c.is_control() || c.is_whitespace() || is_hidden(c) => {
                shown.extend(c.escape_unicode());
            }
            c => shown.push(c),
        }
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_start_a_new_line_or_hide() {
        assert_eq!(visible("a\nrm -rf ~"), "a\\nrm -rf ~");
        assert_eq!(visible("a\r\tb"), "a\\r\\tb");
        assert_eq!(visible("a\u{2028}b\u{85}c"), "a\\u{2028}b\\u{85}c");
        assert_eq!(visible("a\u{202e}b\u{200b}c\u{a0}d"), "a\\u{202e}b\\u{200b}c\\u{a0}d");
        assert_eq!(visible("fix/čćž 🍋"), "fix/čćž 🍋");
    }
}
