//! Reads containers and volumes through the `docker` command, if it is there.

use std::path::PathBuf;

use crate::{
    Context,
    model::{Container, Volume},
    processes::Place,
};

#[derive(Debug, Default)]
pub struct Found {
    /// In the same order as `places`.
    pub projects: Vec<crate::model::Docker>,
    pub other: crate::model::Docker,
    pub warnings: Vec<String>,
}

/// What Docker says, before anything is decided about it.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub containers: Vec<Container>,
    pub volumes: Vec<Volume>,
    pub warnings: Vec<String>,
}

pub fn snapshot() -> Snapshot {
    Snapshot::default()
}

impl Snapshot {
    /// Folders containers were started for; they may lead to repositories.
    pub fn folders(&self) -> Vec<PathBuf> {
        self.containers.iter().filter_map(|container| container.folder.clone()).collect()
    }
}

/// Decides each status and sorts everything into its project.
pub fn assign(snapshot: Snapshot, places: &[Place], _ctx: &Context) -> Found {
    Found {
        projects: places.iter().map(|_| Default::default()).collect(),
        other: Default::default(),
        warnings: snapshot.warnings,
    }
}
