//! Counts the commands that change something, so that the app can end between
//! two of them.

use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Default)]
struct Changes {
    running: usize,
    /// The app is ending, so there will be no more.
    over: bool,
}

const CLOSED: &str = "Leftovers was closed";

static CHANGES: Mutex<Changes> = Mutex::new(Changes { running: 0, over: false });

fn changes() -> MutexGuard<'static, Changes> {
    CHANGES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// From here on no command starts that changes something. Those that run go on
/// to their end.
pub fn start_no_more() {
    changes().over = true;
}

/// Whether a command runs that changes something.
pub fn is_changing() -> bool {
    changes().running > 0
}

/// One command that changes something. Ends when this is dropped.
#[derive(Debug)]
pub(super) struct Change(());

impl Drop for Change {
    fn drop(&mut self) {
        changes().running -= 1;
    }
}

pub(super) fn may_start() -> Result<(), String> {
    if changes().over { Err(CLOSED.into()) } else { Ok(()) }
}

/// Asks and counts in one go: none can slip in after `start_no_more`.
pub(super) fn start() -> Result<Change, String> {
    let mut changes = changes();
    if changes.over {
        return Err(CLOSED.into());
    }
    changes.running += 1;
    Ok(Change(()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_counts_until_it_ends() {
        // Other tests change things too, so the count says nothing after it.
        let change = start().unwrap();
        assert!(is_changing() && may_start().is_ok());
        drop(change);
    }
}
