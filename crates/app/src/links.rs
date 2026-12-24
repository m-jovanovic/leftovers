//! Whether something on this computer opens links of a kind, such as
//! `codex://`. Only asks the system what it has on record: nothing is opened
//! and nothing leaves the computer.

/// `None` if the system does not say.
#[cfg(windows)]
pub fn has_app_for(scheme: &str) -> Option<bool> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, AssocQueryStringW};

    let scheme: Vec<u16> = scheme.encode_utf16().chain([0]).collect();
    let mut length = 0;
    // Also knows the apps from the Microsoft Store, which the registry keeps
    // elsewhere.
    // SAFETY: `scheme` ends in a zero, and without room for an answer only its
    // length is written.
    let answer = unsafe {
        AssocQueryStringW(
            ASSOCF_IS_PROTOCOL,
            ASSOCSTR_PROGID,
            scheme.as_ptr(),
            null(),
            null_mut(),
            &mut length,
        )
    };
    Some(answer >= 0 && length > 1)
}

/// `None` if the system does not say.
#[cfg(target_os = "macos")]
pub fn has_app_for(scheme: &str) -> Option<bool> {
    use objc2_app_kit::NSWorkspace;
    use objc2_foundation::{NSString, NSURL};

    let url = NSURL::URLWithString(&NSString::from_str(&format!("{scheme}://")))?;
    Some(NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&url).is_some())
}

/// `None` if the system does not say.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn has_app_for(scheme: &str) -> Option<bool> {
    use std::process::{Command, Stdio};

    let answer = Command::new(leftovers::command::find_program("xdg-mime")?)
        .args(["query", "default", &format!("x-scheme-handler/{scheme}")])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some(!answer.stdout.trim_ascii().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_opens_made_up_links() {
        assert_ne!(has_app_for("leftovers-no-such-app"), Some(true));
    }

    /// Both come with a browser. On Linux there may be none.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn something_opens_web_pages() {
        assert_eq!(has_app_for("https"), Some(true));
    }
}
