//! Takes one snapshot of running processes and their ports, then turns the
//! ones that belong to a project into rows.

mod snapshot;

use std::path::PathBuf;

use crate::{
    Context,
    model::{Agent, Port, Process},
};

pub use snapshot::snapshot;

/// Every process on the machine that this user can see, except this one.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub processes: Vec<RawProcess>,
    pub warnings: Vec<String>,
    /// The system keeps a parent's pid after the parent has exited, as
    /// Windows does. A parent that is not listed has then exited; elsewhere
    /// it only means that it could not be read.
    pub parents_outlive_exit: bool,
    /// `Port::connections` is a real count. Otherwise it only says that there
    /// are some, because the system groups them by local address.
    pub counts_connections: bool,
    /// The programs that started this scan, up to the first process.
    pub scanner_ancestors: Vec<u32>,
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
    /// Its ports and their connections could be read. Without this, no ports
    /// does not mean that nothing is connected.
    pub sockets_known: bool,
    /// The system runs it as a service.
    pub service: bool,
    /// The agent whose mark is in its environment. Outlives the agent.
    pub agent_mark: Option<Agent>,
}

/// A project's checkouts, for deciding which project a process belongs to.
#[derive(Debug)]
pub struct Place {
    pub project: PathBuf,
    pub worktrees: Vec<PathBuf>,
}

/// Rows for each place, in the same order as `places`.
pub fn rows(_snapshot: &Snapshot, places: &[Place], _ctx: &Context) -> Vec<Vec<Process>> {
    places.iter().map(|_| Vec::new()).collect()
}
