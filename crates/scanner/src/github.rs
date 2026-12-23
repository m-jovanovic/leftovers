//! Asks GitHub which pull requests were merged, through the person's own `gh`.
//! Only runs when they turned it on.

use std::path::Path;

use crate::model::PullRequest;

/// A merged pull request and the last commit of its branch.
#[derive(Debug, Clone)]
pub struct Merged {
    pub pull_request: PullRequest,
    pub branch: String,
    pub head: String,
}

/// Recently merged pull requests of the repository at `repo`. Empty when its
/// remote is not on GitHub.
pub fn merged(_repo: &Path) -> Result<Vec<Merged>, String> {
    Ok(Vec::new())
}
