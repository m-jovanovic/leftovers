//! What the window shows: the last report, the settings, the filter. Lives as
//! long as the app, also while the window is closed.

use std::collections::HashSet;

use gpui::{Context, PathPromptOptions};
use leftovers::{
    cleanup::{Plan, Target},
    model::Report,
};

use crate::{
    items::{Counts, Filter, Group, count_by_status, filter_by_status, search},
    settings::Settings,
};

/// Where rows go after a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Every row stays where it is, new ones slot in.
    Keep,
    /// Probably done first again.
    Sort,
}

/// Commands waiting for the person's yes, running, or finished.
#[derive(Debug, Clone)]
pub struct Cleanup {
    pub plans: Vec<PlannedRun>,
    /// Chosen things that cannot be cleaned up from here: name and why.
    pub skipped: Vec<(String, String)>,
    pub running: bool,
}

#[derive(Debug, Clone)]
pub struct PlannedRun {
    pub plan: Plan,
    /// Steps that have finished.
    pub done: usize,
    /// `None` until this plan has run.
    pub result: Option<Result<(), String>>,
}

/// Observe it with `cx.observe`; every change calls `cx.notify`.
#[derive(Default)]
pub struct Store {
    pub report: Option<Report>,
    /// `None` until the first scan finishes.
    pub groups: Option<Vec<Group>>,
    /// Things the last scan could not read, in plain words.
    pub warnings: Vec<String>,
    pub scanned_at: Option<i64>,
    pub scanning: bool,
    pub scan_error: Option<String>,
    /// `None` only if the settings file could not be read.
    pub settings: Option<Settings>,
    pub settings_error: Option<String>,
    pub filter: Filter,
    pub query: String,
    /// Ids of the expanded rows.
    pub open: HashSet<String>,
    /// Set while the commands are on screen.
    pub cleanup: Option<Cleanup>,
    /// Ticks along, for "scanned 2 minutes ago".
    pub now: i64,
}

impl Store {
    /// Groups that match the search, whatever their status.
    pub fn found(&self) -> Vec<Group> {
        search(self.groups.as_deref().unwrap_or_default(), &self.query)
    }

    /// Counts for the filter tabs, after the search.
    pub fn counts(&self) -> Counts {
        count_by_status(&self.found())
    }

    /// What the list shows.
    pub fn visible(&self) -> Vec<Group> {
        filter_by_status(&self.found(), self.filter)
    }

    /// Ages in the list count to here, so they agree with the reasons.
    pub fn listed_at(&self) -> i64 {
        self.scanned_at.unwrap_or(self.now)
    }

    pub fn scan(&mut self, _order: Order, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// Saves the changed settings, then scans.
    pub fn save(&mut self, settings: Settings, cx: &mut Context<Self>) {
        self.settings = Some(settings);
        cx.notify();
    }

    /// Asks for a folder and adds it.
    pub fn add_folder(&mut self, cx: &mut Context<Self>) {
        drop(cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        }));
    }

    pub fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.to_owned());
        }
        cx.notify();
    }

    pub fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        cx.notify();
    }

    pub fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.query = query;
        cx.notify();
    }

    /// Shows the exact commands for these. Runs nothing.
    pub fn review(&mut self, _targets: &[Target], cx: &mut Context<Self>) {
        cx.notify();
    }

    /// The person read the commands and clicked to run them.
    pub fn run_cleanup(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    /// Closes the commands. Not possible while they run.
    pub fn close_cleanup(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }
}
