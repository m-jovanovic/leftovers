//! Turns findings into exact commands, and runs them once the person agrees.
//! Nothing here runs by itself.

use std::path::PathBuf;

use crate::model::Report;

/// Something to clean up.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Target {
    /// Also covers the abandoned processes and containers inside it.
    Worktree(PathBuf),
    Process {
        pid: u32,
        started_at: Option<i64>,
    },
    /// Full id.
    Container(String),
    Volume(String),
}

/// What cleaning up one target takes.
#[derive(Debug, Clone)]
pub struct Plan {
    pub target: Target,
    /// Such as "Remove worktree fix-login".
    pub title: String,
    /// In the order they run. If one fails, the rest do not run.
    pub steps: Vec<Step>,
    /// What cannot be undone, in plain words.
    pub warning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub program: String,
    pub args: Vec<String>,
}

impl Step {
    /// Exactly what runs, ready to paste into this system's usual shell.
    pub fn shown(&self) -> String {
        [std::slice::from_ref(&self.program), &self.args].concat().join(" ")
    }
}

/// The commands for one target, or why it cannot be cleaned up from here.
/// Pure: only looks at the report.
pub fn plan(_report: &Report, _target: &Target) -> Result<Plan, String> {
    Err("Not available yet".into())
}

/// Checks that nothing changed since the plan was made, then runs its steps.
/// Blocks. `done` is called with the number of finished steps.
pub fn run(_plan: &Plan, _done: impl FnMut(usize)) -> Result<(), String> {
    Err("Not available yet".into())
}
