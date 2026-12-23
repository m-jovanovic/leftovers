//! The app's own settings file, the only thing it ever writes.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub roots: Vec<PathBuf>,
    pub worktree_idle_hours: u32,
    pub process_age_hours: u32,
    /// Ask GitHub about merged pull requests, through `gh`.
    pub github: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { roots: Vec::new(), worktree_idle_hours: 72, process_age_hours: 24, github: false }
    }
}
