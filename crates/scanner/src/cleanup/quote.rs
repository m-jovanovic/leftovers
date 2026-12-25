//! Writes arguments the way a person would have to type them.

/// Whether text looks on screen like what it is. Control characters can hide
/// or rewrite part of a command, and so can marks that reverse the direction of
/// text or take no space.
pub fn can_show(text: &str) -> bool {
    !text.chars().any(|c| {
        c.is_control()
            || is_hidden(c)
            // Lines end here, and the last one stands for bytes that are not text.
            || matches!(c, '\u{2028}' | '\u{2029}' | '\u{fffd}')
            // PowerShell 5 loses these on the way to a program.
            || cfg!(windows) && c == '"'
    })
}

/// Whether it leaves no trace or turns the reading direction around.
pub fn is_hidden(c: char) -> bool {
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

/// For sh, bash, zsh and fish.
pub fn sh(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:,".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        return text.into();
    }
    // Fish treats a backslash in quotes as an escape, the others do not. Left
    // outside of quotes and doubled, it means the same everywhere.
    let mut quoted = String::from("'");
    for c in text.chars() {
        match c {
            '\'' => quoted.push_str(r"'\''"),
            '\\' => quoted.push_str(r"'\\'"),
            c => quoted.push(c),
        }
    }
    quoted + "'"
}

pub fn powershell(text: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./:\\".contains(c);
    // A word such as "1kb" is a number, and "-a.b" becomes two arguments.
    let number = text.bytes().all(|c| c.is_ascii_digit());
    let option = text.strip_prefix('-').unwrap_or(text);
    let word = option.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
        && (option.len() == text.len() || option.bytes().all(|c| c.is_ascii_alphabetic()));
    if !text.is_empty() && text.chars().all(plain) && (number || word) {
        return text.into();
    }
    let mut quoted = String::from("'");
    for c in text.chars() {
        // PowerShell takes curly quotes for straight ones.
        if matches!(c, '\'' | '\u{2018}'..='\u{201b}') {
            quoted.push(c);
        }
        quoted.push(c);
    }
    quoted + "'"
}

#[cfg(test)]
mod tests {
    use super::*;

    const ODD: [&str; 14] = [
        "a b",
        "it's",
        r"back\slash",
        r"end\",
        "$HOME",
        "`id`",
        "$(id)",
        "a;b&c|d>e",
        "~",
        "*?[a]{b,c}",
        "!!",
        "=ls",
        "\"quoted\"",
        "žluťoučký 木 #1 %PATH%",
    ];

    #[test]
    fn plain_words_stay_as_they_are() {
        for word in ["git", "-C", "/home/me/app", "fix-login", "123", "feature/a_b.c"] {
            assert_eq!(sh(word), word);
            assert_eq!(powershell(word), word);
        }
        assert_eq!(powershell(r"C:\code\app"), r"C:\code\app");
        assert_eq!(powershell("/PID"), "/PID");
    }

    #[test]
    fn everything_else_is_quoted() {
        assert_eq!(sh(""), "''");
        assert_eq!(sh("a b"), "'a b'");
        assert_eq!(sh("it's"), r"'it'\''s'");
        assert_eq!(sh(r"C:\x"), r"'C:'\\'x'");
        assert_eq!(powershell(""), "''");
        assert_eq!(powershell(r"C:\my app"), r"'C:\my app'");
        assert_eq!(powershell("it's ‘x’"), "'it''s ‘‘x’’'");
        for word in ["$x", "a,b", "@x", "1kb", "-a.b", "--%", "a;b", "a`b", "(a)"] {
            assert_eq!(powershell(word), format!("'{word}'"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_reads_back_the_same() {
        for word in ODD {
            let script = format!("printf %s {}", sh(word));
            let output = std::process::Command::new("sh").args(["-c", &script]).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&output.stdout), word);
        }
    }

    #[test]
    fn text_that_hides_something_is_refused() {
        for word in [
            "a\nb",
            "a\u{1b}[2K",
            "a\u{202e}b",
            "a\u{200b}",
            "a\0",
            "\u{fffd}",
            "a\tb",
            "a\u{3164}",
            "a\u{2800}",
            "a\u{e0041}",
        ] {
            assert!(!can_show(word), "{word:?}");
        }
        for word in ODD.iter().filter(|word| !cfg!(windows) || !word.contains('"')) {
            assert!(can_show(word), "{word:?}");
        }
    }
}
