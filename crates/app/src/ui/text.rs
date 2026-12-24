//! Names and commands come from other people's repositories and containers.
//! Before one is drawn, anything that could change how it reads is spelled out.

use std::fmt::Write;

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
                // Writing to a string cannot fail.
                let _ = write!(shown, "\\u{{{:x}}}", u32::from(c));
            }
            c => shown.push(c),
        }
    }
    shown
}

fn is_hidden(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}'
        | '\u{2800}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff9}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// Splits after every slash, so a long path breaks between folders.
pub fn path_parts(path: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = Vec::new();
    let mut start = 0;
    let bytes = path.as_bytes();
    let slash = |at: usize| bytes.get(at).is_some_and(|b| matches!(b, b'/' | b'\\'));
    for at in 1..bytes.len() {
        if slash(at - 1) && !slash(at) {
            parts.push(&path[start..at]);
            start = at;
        }
    }
    parts.push(&path[start..]);
    parts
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

    #[test]
    fn paths_split_after_slashes() {
        assert_eq!(path_parts("/a/b c/d"), ["/", "a/", "b c/", "d"]);
        assert_eq!(path_parts(r"\\srv\x"), [r"\\", r"srv\", "x"]);
        assert_eq!(path_parts("ž/ć"), ["ž/", "ć"]);
        assert_eq!(path_parts(""), [""]);
    }
}
