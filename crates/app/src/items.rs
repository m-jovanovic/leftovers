//! From a scan report to the rows on screen: one flat list of items per
//! project, sorted, filtered and searched.

use std::path::PathBuf;

use leftovers::{
    cleanup::Target,
    model::{Agent, Container, Process, Report, Status, Volume, Worktree},
};

#[derive(Debug, Clone)]
pub struct Group {
    pub path: PathBuf,
    pub name: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct Item {
    /// Stable between scans, so a row keeps its place and stays open.
    pub id: String,
    pub name: String,
    pub status: Status,
    pub reason: String,
    pub agent: Agent,
    /// Last change for a worktree, start time for a process.
    pub at: Option<i64>,
    /// `None` for volumes.
    pub path: Option<PathBuf>,
    pub ports: Vec<u16>,
    /// What to hand to `leftovers::cleanup::plan`.
    pub target: Target,
    pub kind: Kind,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Worktree(Worktree),
    Process {
        process: Process,
        /// Name of the linked worktree it runs in, if any.
        inside: Option<String>,
    },
    Container(Container),
    Volume(Volume),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Only(Status),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub all: usize,
    pub probably_done: usize,
    pub unknown: usize,
    pub in_use: usize,
}

pub fn status_label(status: Status) -> &'static str {
    match status {
        Status::ProbablyDone => "Probably done",
        Status::Unknown => "Unknown",
        Status::InUse => "In use",
    }
}

/// Empty when no agent is known.
pub fn agent_label(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Cursor => "Cursor",
        Agent::Unknown => "",
    }
}

pub fn group_report(_report: &Report) -> Vec<Group> {
    Vec::new()
}

/// Lays fresh results over the ones on screen: what was there keeps its order.
pub fn keep_places(fresh: Vec<Group>, _previous: &[Group]) -> Vec<Group> {
    fresh
}

/// Every word has to appear somewhere in the item.
pub fn search(groups: &[Group], _query: &str) -> Vec<Group> {
    groups.to_vec()
}

pub fn filter_by_status(groups: &[Group], _filter: Filter) -> Vec<Group> {
    groups.to_vec()
}

pub fn count_by_status(_groups: &[Group]) -> Counts {
    Counts::default()
}
