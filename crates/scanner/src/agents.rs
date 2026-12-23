//! Where each agent keeps its worktrees.

use std::path::{Path, PathBuf};

use crate::{
    model::Agent,
    paths::{contains, home, normalize},
};

/// Which agent made a worktree, judged by the folder it is in.
pub fn from_path(path: &Path) -> Agent {
    let parts: Vec<_> = path.components().map(|part| part.as_os_str()).collect();
    for pair in parts.windows(2) {
        if pair[1] == "worktrees" {
            match pair[0].to_str() {
                Some(".claude") => return Agent::ClaudeCode,
                Some(".codex") => return Agent::Codex,
                Some(".cursor") => return Agent::Cursor,
                _ => {}
            }
        }
    }
    match codex_worktrees() {
        Some(codex) if contains(&codex, path) => Agent::Codex,
        _ => Agent::Unknown,
    }
}

/// Folders outside any repository where agents put worktrees.
pub fn worktree_folders() -> Vec<PathBuf> {
    let cursor = home().map(|home| home.join(".cursor").join("worktrees"));
    codex_worktrees().into_iter().chain(cursor).collect()
}

fn codex_worktrees() -> Option<PathBuf> {
    let root = std::env::var_os("CODEX_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home().map(|home| home.join(".codex")))?;
    Some(normalize(&root.join("worktrees")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_each_agents_folder() {
        let agent = |path: &str| from_path(Path::new(path));
        assert_eq!(agent("/code/app/.claude/worktrees/fix-login"), Agent::ClaudeCode);
        assert_eq!(agent("/home/me/.codex/worktrees/a1b2/app"), Agent::Codex);
        assert_eq!(agent("/home/me/.cursor/worktrees/app/x7k"), Agent::Cursor);
        assert_eq!(agent("/code/worktrees/app"), Agent::Unknown);
        assert_eq!(agent("/code/.claude/app"), Agent::Unknown);
    }
}
