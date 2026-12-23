//! Takes one snapshot of running processes and their ports, then turns the
//! ones that belong to a project into rows.

mod kind;
mod name;
mod snapshot;
mod tree;

#[cfg(test)]
mod tests;

use std::path::PathBuf;

use crate::{
    Context, agents,
    model::{Agent, Member, Port, Process, Status},
    paths,
};
use kind::agent_name;
use tree::{Candidate, Origin, Tree};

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
    /// The system runs it as a service. `None` when it would not say.
    pub service: Option<bool>,
    /// The agent whose mark is in its environment. Outlives the agent.
    pub agent_mark: Option<Agent>,
}

/// A project's checkouts, for deciding which project a process belongs to.
#[derive(Debug, Clone)]
pub struct Place {
    pub project: PathBuf,
    pub worktrees: Vec<PathBuf>,
}

/// Processes with no port are left out until they are this old: most are
/// commands that will be gone before anyone reads about them.
const SETTLED_AFTER_MS: i64 = 2_000;

/// Rows for each place, in the same order as `places`.
pub fn rows(snapshot: &Snapshot, places: &[Place], ctx: &Context) -> Vec<Vec<Process>> {
    let tree = Tree::new(snapshot, places);
    let mut rows: Vec<Vec<Process>> = places.iter().map(|_| Vec::new()).collect();

    for (root, members) in tree.groups() {
        let Some(location) = tree.location(root) else { continue };
        let process = &snapshot.processes[root];
        let ports = merge_ports(members.iter().flat_map(|&i| &snapshot.processes[i].ports));
        let young = process.started_at.is_some_and(|start| ctx.now - start < SETTLED_AFTER_MS);
        if young && ports.is_empty() {
            continue;
        }

        let worktree_path =
            location.worktree.map(|index| places[location.place].worktrees[index].clone());
        let cwd = process.cwd.clone().unwrap_or_default();
        let origin = tree.origin(root);
        let from_folder = || {
            let from_cwd = agents::from_path(&cwd);
            match (&worktree_path, from_cwd) {
                (Some(worktree), Agent::Unknown) => agents::from_path(worktree),
                _ => from_cwd,
            }
        };
        let agent = tree.living_agent(root).or(process.agent_mark).unwrap_or_else(from_folder);
        let group = Group { tree: &tree, snapshot, root, members: &members, ports: &ports };
        let (status, reason) = group.status(&origin, ctx);

        rows[location.place].push(Process {
            pid: process.pid,
            name: name::display_name(process),
            command: name::command(process),
            cwd,
            worktree_path,
            agent,
            status,
            reason,
            started_at: process.started_at,
            started_by: match origin {
                Origin::Living(name) | Origin::Service(Some(name)) => Some(name),
                _ => None,
            },
            children: members
                .iter()
                .filter(|&&member| member != root)
                .map(|&member| &snapshot.processes[member])
                .map(|member| Member { pid: member.pid, started_at: member.started_at })
                .collect(),
            memory_bytes: members.iter().map(|&i| snapshot.processes[i].memory_bytes).sum(),
            folder_missing: process.cwd_missing,
            ports,
        });
    }

    for rows in &mut rows {
        rows.sort_by_key(|row| {
            let rank = match row.status {
                Status::ProbablyDone => 0,
                Status::Unknown => 1,
                Status::InUse => 2,
            };
            (rank, row.started_at.unwrap_or(i64::MAX), row.pid)
        });
    }
    rows
}

/// Whether a person or an agent works through this program: an agent, an
/// editor or a shell to type in. Never something to stop from here.
pub(crate) fn is_worked_in(process: &RawProcess) -> bool {
    use kind::Kind;
    matches!(kind::classify(process), Kind::Agent(_) | Kind::Editor(_) | Kind::Shell(_))
}

/// One row per port, also when several processes in the group share it.
fn merge_ports<'a>(ports: impl Iterator<Item = &'a Port>) -> Vec<Port> {
    let mut merged: Vec<Port> = Vec::new();
    for port in ports {
        match merged.iter_mut().find(|other| other.port == port.port) {
            Some(other) => {
                other.exposed |= port.exposed;
                other.connections = other.connections.max(port.connections);
            }
            None => merged.push(port.clone()),
        }
    }
    merged.sort_by_key(|port| port.port);
    merged
}

struct Group<'a> {
    tree: &'a Tree<'a>,
    snapshot: &'a Snapshot,
    root: usize,
    members: &'a [usize],
    ports: &'a [Port],
}

impl Group<'_> {
    /// First match wins; see "Status rules" in AGENTS.md. Everything that
    /// could not be read or proved ends as `Unknown`.
    fn status(&self, origin: &Origin, ctx: &Context) -> (Status, String) {
        let root = &self.snapshot.processes[self.root];
        let unknown = |reason: String| (Status::Unknown, reason);

        if let Origin::Living(name) = origin {
            let reason = match self.tree.living_agent(self.root) {
                Some(_) => format!("{name} is still open"),
                None => format!("Started by {name}, still open"),
            };
            return (Status::InUse, reason);
        }
        // The busiest port tells the most.
        if let Some(port) = self
            .ports
            .iter()
            .filter(|port| port.connections > 0)
            .max_by_key(|port| port.connections)
        {
            let number = port.port;
            let reason = match (self.snapshot.counts_connections, port.connections) {
                (false, _) => format!("Something is connected to port {number}"),
                (true, 1) => format!("1 connection to port {number}"),
                (true, count) => format!("{count} connections to port {number}"),
            };
            return (Status::InUse, reason);
        }

        match origin {
            Origin::Service(Some(name)) => {
                return unknown(format!("Runs in the background under {name}"));
            }
            _ if root.service == Some(true) => return unknown("Runs as a service".to_owned()),
            Origin::Unclear => return unknown("Could not tell what started it".to_owned()),
            _ if root.service.is_none() => {
                return unknown("Could not tell whether it runs as a service".to_owned());
            }
            _ => {}
        }
        // An agent may outlive the shell it started something with.
        let marked = root.agent_mark.map(|agent| (agent, self.tree.candidate(agent, self.root)));
        let closed = match marked {
            Some((agent, Candidate::Nearby)) => {
                let agent = agent_name(agent);
                return unknown(format!("Started by {agent}, which may still be using it"));
            }
            Some((agent, Candidate::None)) => {
                format!("{} that started it has closed", agent_name(agent))
            }
            // Only the shell is known to have closed.
            Some((_, Candidate::Elsewhere)) | None => "What started it has closed".to_owned(),
        };
        if self.members.iter().any(|&i| !self.snapshot.processes[i].sockets_known) {
            return unknown(format!("{closed}, but its connections could not be read"));
        }
        let Some(started_at) = root.started_at else {
            return unknown("Could not read when it started".to_owned());
        };
        let age = (ctx.now - started_at).max(0);
        if root.cwd_missing {
            return (Status::ProbablyDone, "Its folder was deleted".to_owned());
        }
        if kind::detaches_itself(root) {
            let reason = "Often kept running on purpose, so it may still be needed";
            return unknown(reason.to_owned());
        }
        if age >= i64::from(ctx.limits.process_age_hours) * HOUR {
            return (Status::ProbablyDone, format!("{closed}, running {}", duration(age)));
        }
        unknown(format!("{closed}, but it has only run for {}", duration(age)))
    }
}

const HOUR: i64 = 60 * 60 * 1000;

fn duration(ms: i64) -> String {
    let (count, unit) = match ms / (HOUR / 60) {
        0 => return "less than a minute".to_owned(),
        minutes @ 1..60 => (minutes, "minute"),
        minutes if minutes < 48 * 60 => (minutes / 60, "hour"),
        minutes => (minutes / (24 * 60), "day"),
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// Which checkout a folder is in: the innermost one, since worktrees often
/// sit inside the main checkout.
fn locate(places: &[Place], cwd: &std::path::Path) -> Option<Location> {
    let mut best: Option<(usize, Location)> = None;
    for (place, checkouts) in places.iter().enumerate() {
        let project = std::iter::once((None, &checkouts.project));
        let worktrees = checkouts.worktrees.iter().enumerate().map(|(i, path)| (Some(i), path));
        for (worktree, path) in project.chain(worktrees) {
            let depth = path.components().count();
            if paths::contains(path, cwd) && best.is_none_or(|(deepest, _)| depth > deepest) {
                best = Some((depth, Location { place, worktree }));
            }
        }
    }
    best.map(|(_, location)| location)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Location {
    place: usize,
    /// Index into `Place::worktrees`; `None` for the main checkout.
    worktree: Option<usize>,
}
