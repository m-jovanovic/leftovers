//! Takes one snapshot of running processes and their ports, then turns the
//! ones that belong to a project into rows.

use std::path::PathBuf;

use crate::{
    Context,
    model::{Port, Process},
};

/// Every process on the machine that this user can see.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub processes: Vec<RawProcess>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RawProcess {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub exe: Option<PathBuf>,
    pub args: Vec<String>,
    /// Normalized. `None` when the system would not say.
    pub cwd: Option<PathBuf>,
    /// The folder it runs in has been deleted.
    pub cwd_missing: bool,
    pub started_at: Option<i64>,
    pub memory_bytes: u64,
    /// Ports it listens on.
    pub ports: Vec<Port>,
}

/// A project's checkouts, for deciding which project a process belongs to.
#[derive(Debug)]
pub struct Place {
    pub project: PathBuf,
    pub worktrees: Vec<PathBuf>,
}

pub fn snapshot() -> Snapshot {
    Snapshot::default()
}

/// Rows for each place, in the same order as `places`.
pub fn rows(_snapshot: &Snapshot, places: &[Place], _ctx: &Context) -> Vec<Vec<Process>> {
    places.iter().map(|_| Vec::new()).collect()
}
