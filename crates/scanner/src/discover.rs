//! Finds repositories without searching the whole disk.

use std::path::PathBuf;

/// Directories that belong to some git repository: main checkouts, or linked
/// worktrees that lead to one. May name the same repository more than once.
#[derive(Debug, Default)]
pub struct Discovery {
    pub repos: Vec<PathBuf>,
    pub warnings: Vec<String>,
}

/// Looks in the folders the user chose, in the agents' own worktree folders,
/// and upwards from the folders of running processes.
pub fn find_repos(_roots: &[PathBuf], _process_dirs: &[PathBuf]) -> Discovery {
    Discovery::default()
}
