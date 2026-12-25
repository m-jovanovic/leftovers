//! Who started what, and which processes belong together.

use std::collections::HashMap;

use super::{
    Location, Place, RawProcess, Snapshot, checkouts,
    kind::{Kind, agent_name, classify, detaches_itself, works_for},
    name,
};
use crate::{model::Agent, paths};

/// What is left of whatever started a process.
#[derive(Debug, PartialEq, Eq)]
pub enum Origin {
    /// Somebody still has it open.
    Living(String),
    /// Something keeps it running on purpose.
    Service(Option<String>),
    /// It has exited.
    Closed,
    /// The system would not say, or the answer proves nothing.
    Unclear,
}

enum Parent {
    Alive(usize),
    Exited,
    Unreadable,
}

pub struct Tree<'a> {
    snapshot: &'a Snapshot,
    by_pid: HashMap<u32, usize>,
    kinds: Vec<Kind>,
    locations: Vec<Option<Location>>,
    listed: Vec<bool>,
}

impl<'a> Tree<'a> {
    pub fn new(snapshot: &'a Snapshot, places: &[Place]) -> Self {
        let processes = &snapshot.processes;
        let checkouts = checkouts(places);
        let mut tree = Self {
            snapshot,
            by_pid: processes.iter().enumerate().map(|(i, process)| (process.pid, i)).collect(),
            kinds: processes.iter().map(classify).collect(),
            locations: processes
                .iter()
                .map(|process| checkouts.innermost(process.cwd.as_deref()?).copied())
                .collect(),
            listed: Vec::new(),
        };
        tree.listed = (0..processes.len()).map(|i| tree.is_listed(i)).collect();
        tree
    }

    fn process(&self, index: usize) -> &'a RawProcess {
        &self.snapshot.processes[index]
    }

    pub fn location(&self, index: usize) -> Option<Location> {
        self.locations[index]
    }

    /// Each listed process that is not part of another one, with everything
    /// that is folded into it. The first member is the process itself.
    pub fn groups(&self) -> Vec<(usize, Vec<usize>)> {
        let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
        for index in 0..self.listed.len() {
            let mut root = index;
            // Bounded, so that a loop in the data cannot hang the scan.
            for _ in 0..self.listed.len() {
                match self.owner(root) {
                    Some(owner) => root = owner,
                    None => break,
                }
            }
            if self.listed[root] && self.owner(root).is_none() {
                members.entry(root).or_default().push(index);
            }
        }
        let mut groups: Vec<_> = members.into_iter().collect();
        for (root, members) in &mut groups {
            members.sort_by_key(|&member| (member != *root, self.process(member).pid));
        }
        groups.sort_by_key(|(root, _)| *root);
        groups
    }

    fn is_listed(&self, index: usize) -> bool {
        let process = self.process(index);
        if self.locations[index].is_none() || self.snapshot.scanner_ancestors.contains(&process.pid)
        {
            return false;
        }
        match self.kinds[index] {
            Kind::Agent(_) | Kind::Editor(_) => false,
            _ if !process.ports.is_empty() => true,
            Kind::Runner | Kind::Other => !self.helps_an_editor(index),
            _ => false,
        }
    }

    /// Editors start helpers directly, and anything the user asks for
    /// through a shell in a terminal.
    fn helps_an_editor(&self, index: usize) -> bool {
        self.ancestors(index)
            .find_map(|(_, kind)| match kind {
                Kind::Runner | Kind::Other | Kind::Tool | Kind::Wrapper => None,
                Kind::Editor(_) | Kind::Agent(Agent::Cursor) => Some(true),
                _ => Some(false),
            })
            .unwrap_or(false)
    }

    /// The nearest listed ancestor, if this process is a part of it.
    fn owner(&self, index: usize) -> Option<usize> {
        if self.kinds[index].separates() && !self.listed[index] {
            return None;
        }
        for (ancestor, kind) in self.ancestors(index) {
            if self.listed[ancestor] && !matches!(kind, Kind::Init | Kind::Launcher) {
                let own = self.locations[index];
                let same = own == self.locations[ancestor]
                    // Its folder is in no project, so it cannot be a row.
                    || own.is_none() && !self.listed[index];
                return same.then_some(ancestor);
            }
            if kind.separates() {
                return None;
            }
        }
        None
    }

    fn parent(&self, index: usize) -> Parent {
        let process = self.process(index);
        if let Some(&host) = works_for(process).and_then(|pid| self.by_pid.get(&pid))
            && host != index
            && self.process(host).started_at.is_some_and(|at| Some(at) <= process.started_at)
        {
            return Parent::Alive(host);
        }
        let may_be_stale = self.snapshot.parents_outlive_exit;
        let Some(pid) = process.parent_pid.filter(|pid| *pid != process.pid) else {
            return Parent::Unreadable;
        };
        let Some(&parent) = self.by_pid.get(&pid) else {
            // The first process may be hidden, but it is always there.
            let exited = may_be_stale || pid == 1;
            return if exited { Parent::Exited } else { Parent::Unreadable };
        };
        // Elsewhere the system updates the parent when it exits, and start
        // times can be out of order after the clock was set back.
        if !may_be_stale {
            return Parent::Alive(parent);
        }
        match (self.process(parent).started_at, process.started_at) {
            // The pid was given to a newer process.
            (Some(parent), Some(child)) if parent > child => Parent::Exited,
            (Some(_), Some(_)) => Parent::Alive(parent),
            _ => Parent::Unreadable,
        }
    }

    /// From the parent up, for as long as each parent is alive.
    fn ancestors(&self, index: usize) -> impl Iterator<Item = (usize, Kind)> {
        let mut current = index;
        std::iter::from_fn(move || match self.parent(current) {
            Parent::Alive(parent) => {
                current = parent;
                Some((parent, self.kind_as_parent(parent)))
            }
            _ => None,
        })
        .take(self.kinds.len())
    }

    fn kind_as_parent(&self, index: usize) -> Kind {
        match &self.kinds[index] {
            // Whatever a container or virtual machine starts first also
            // adopts the processes whose parent has exited.
            Kind::Runner | Kind::Other | Kind::Wrapper | Kind::Tool
                if self.process(index).pid == 1 =>
            {
                Kind::Init
            }
            kind => kind.clone(),
        }
    }

    pub fn living_agent(&self, index: usize) -> Option<Agent> {
        self.ancestors(index).find_map(|(_, kind)| match kind {
            Kind::Agent(agent) => Some(agent),
            _ => None,
        })
    }

    /// The nearest agent, else editor, else terminal, else program that still
    /// has this process open.
    pub fn origin(&self, index: usize) -> Origin {
        let mut living: Option<(u8, String)> = None;
        let mut offer = |rank: u8, name: String| {
            if living.as_ref().is_none_or(|(best, _)| rank < *best) {
                living = Some((rank, name));
            }
        };
        // A shell proves nothing until something is found that holds it open.
        let mut shell: Option<String> = None;
        let mut daemon: Option<String> = None;
        let mut last = index;
        let mut end = None;

        for (ancestor, kind) in self.ancestors(index) {
            match kind {
                Kind::Agent(agent) => offer(0, agent_name(agent).to_owned()),
                Kind::Editor(name) => offer(1, name),
                Kind::Terminal(name) => offer(2, name),
                Kind::Shell(name) => {
                    shell.get_or_insert(name);
                }
                Kind::Other | Kind::Tool => {
                    offer(
                        3,
                        shell.take().unwrap_or_else(|| name::display_name(self.process(ancestor))),
                    );
                }
                Kind::Runner if detaches_itself(self.process(ancestor)) => {
                    daemon.get_or_insert(name::display_name(self.process(ancestor)));
                }
                Kind::Runner | Kind::ShellCommand | Kind::Wrapper | Kind::Login => {}
                Kind::Supervisor(name) => end = Some(Origin::Service(Some(name))),
                // Linux keeps `login` between init and a console's shell; on
                // macOS it is what a closed terminal leaves behind.
                Kind::Init if self.kinds[last] == Kind::Login => end = Some(Origin::Unclear),
                Kind::Init => end = Some(Origin::Closed),
                Kind::Launcher => {
                    // Opened from the desktop, in a window of its own.
                    if matches!(self.kinds[last], Kind::Shell(_))
                        && let Some(name) = shell.take()
                    {
                        offer(3, name);
                    }
                    end = Some(Origin::Unclear);
                }
            }
            if end.is_some() {
                break;
            }
            last = ancestor;
        }

        let end = end.unwrap_or_else(|| match self.parent(last) {
            // `login` belongs to root on macOS, which hides what started it,
            // but it exits along with its terminal.
            Parent::Unreadable if self.kinds[last] == Kind::Login => {
                if let Some(name) = shell.take() {
                    offer(3, name);
                }
                Origin::Unclear
            }
            Parent::Unreadable => Origin::Unclear,
            // Windows closes a shell with its window, so this one still has a
            // window, whoever opened it.
            Parent::Exited
                if self.snapshot.parents_outlive_exit
                    && last != index
                    && matches!(self.kinds[last], Kind::Shell(_)) =>
            {
                Origin::Unclear
            }
            Parent::Exited => Origin::Closed,
            Parent::Alive(_) => Origin::Unclear,
        });
        match (living, daemon) {
            (Some((_, name)), _) => Origin::Living(name),
            (None, Some(name)) if end == Origin::Closed => Origin::Service(Some(name)),
            _ => end,
        }
    }

    /// Whether an agent that could have started this process is running. The
    /// link between them is lost once the shell in between has exited.
    pub fn candidate(&self, agent: Agent, index: usize) -> Candidate {
        let process = self.process(index);
        let mut found = Candidate::None;
        for (other, _) in
            self.kinds.iter().enumerate().filter(|(_, kind)| **kind == Kind::Agent(agent))
        {
            let candidate = self.process(other);
            if let (Some(agent), Some(own)) = (candidate.started_at, process.started_at)
                && agent > own
            {
                continue;
            }
            let nearby = match (&candidate.cwd, &process.cwd) {
                (Some(agent), Some(own)) => {
                    let place = |index: usize| self.locations[index].map(|found| found.place);
                    paths::contains(agent, own)
                        || place(other).is_some() && place(other) == place(index)
                }
                _ => true,
            };
            if nearby {
                return Candidate::Nearby;
            }
            found = Candidate::Elsewhere;
        }
        found
    }
}

/// An agent that was already running when a process started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Candidate {
    /// At work in the same project, or in a folder around it.
    Nearby,
    Elsewhere,
    None,
}
