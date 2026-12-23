//! Reads a repository's linked worktrees and decides their status.

use std::path::{Path, PathBuf};

use crate::{Context, model::Worktree, processes::Snapshot};

#[derive(Debug)]
pub struct Repo {
    /// Normalized; identifies the repository.
    pub common_dir: PathBuf,
    /// Normalized path of the main checkout, or of the repository if bare.
    pub path: PathBuf,
    pub worktrees: Vec<Worktree>,
    pub warnings: Vec<String>,
}

/// Finds which repository `dir` belongs to, cheaply: its normalized common
/// git directory. Used to drop duplicates before the real scan.
pub fn common_dir(_dir: &Path) -> Result<PathBuf, String> {
    Err("not implemented".into())
}

pub fn scan_repo(_dir: &Path, _snapshot: &Snapshot, _ctx: &Context) -> Result<Repo, String> {
    Err("not implemented".into())
}
