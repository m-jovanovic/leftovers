//! Where everything in a report is, so that making a plan for each of its items
//! does not go through all the others.

use std::{collections::HashMap, path::Path, sync::Arc};

use super::{containers_in, processes_in};
use crate::{
    model::{Container, Process, Project, Report, Worktree},
    processes::Place,
};

pub struct Known<'a> {
    pub report: &'a Report,
    pub places: Arc<[Place]>,
    pub worktrees: HashMap<&'a Path, (&'a Project, &'a Worktree)>,
    /// By the worktree they run in, in the order of the report.
    pub processes: HashMap<&'a Path, Vec<&'a Process>>,
    pub containers: HashMap<&'a Path, Vec<&'a Container>>,
    /// How many checkouts are in each folder or are the folder, by `spellings`.
    checkouts: HashMap<String, u32>,
}

impl<'a> Known<'a> {
    pub fn new(report: &'a Report) -> Self {
        let places = report.projects.iter().map(|project| Place {
            project: project.path.clone(),
            worktrees: project.worktrees.iter().map(|tree| tree.path.clone()).collect(),
        });
        let mut known = Self {
            report,
            places: places.collect(),
            worktrees: HashMap::new(),
            processes: HashMap::new(),
            containers: HashMap::new(),
            checkouts: HashMap::new(),
        };
        for project in &report.projects {
            known.count(&project.path);
            for tree in &project.worktrees {
                known.count(&tree.path);
                // Of two with the same path, the first one counts.
                known.worktrees.entry(&tree.path).or_insert((project, tree));
            }
        }
        for row in processes_in(report) {
            if let Some(path) = &row.worktree_path {
                known.processes.entry(path).or_default().push(row);
            }
        }
        for row in containers_in(report) {
            if let Some(path) = &row.worktree_path {
                known.containers.entry(path).or_default().push(row);
            }
        }
        known
    }

    fn count(&mut self, checkout: &Path) {
        for folder in spellings(checkout) {
            *self.checkouts.entry(folder).or_default() += 1;
        }
    }

    /// Whether this checkout of the report is the only one in its folder. Counts
    /// more than `check_surroundings` minds, such as checkouts that are gone, so
    /// it says yes too rarely, but never when something is inside.
    pub fn is_alone(&self, checkout: &Path) -> bool {
        let own = spellings(checkout).last();
        own.is_some_and(|own| self.checkouts.get(&own) == Some(&1))
    }
}

/// A path and every folder that it is in, the path itself last. All paths that
/// `contains` takes for one folder have one spelling, on every system.
fn spellings(path: &Path) -> impl Iterator<Item = String> {
    path.components().scan(String::new(), |whole, part| {
        *whole += &part.as_os_str().to_string_lossy().to_lowercase();
        // No name has a zero in it.
        whole.push('\0');
        Some(whole.clone())
    })
}
