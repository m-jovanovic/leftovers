//! The JSON contract between the scanner and anything that reads it.
//! `app/src/lib/types.ts` mirrors this file; change both together.
//! All times are milliseconds since the Unix epoch.

use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub schema_version: u32,
    pub scanned_at: i64,
    pub duration_ms: u64,
    pub limits: Limits,
    pub projects: Vec<Project>,
    /// Things the scan could not read, in plain words.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// A clean, pushed worktree is probably done after this many idle hours.
    pub worktree_idle_hours: u32,
    /// An abandoned process is probably done after running this many hours.
    pub process_age_hours: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self { worktree_idle_hours: 72, process_age_hours: 24 }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// The main checkout's path. Unique within a report.
    #[serde(serialize_with = "lossy")]
    pub path: PathBuf,
    pub name: String,
    /// Linked worktrees only. The main checkout is the project itself.
    pub worktrees: Vec<Worktree>,
    pub processes: Vec<Process>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    InUse,
    ProbablyDone,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    ClaudeCode,
    Codex,
    Cursor,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    /// Unique within a report.
    #[serde(serialize_with = "lossy")]
    pub path: PathBuf,
    pub name: String,
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    /// Abbreviated commit id.
    pub head: Option<String>,
    pub agent: Agent,
    pub status: Status,
    pub reason: String,
    pub last_activity_at: Option<i64>,
    /// Tracked files with changes, staged or not. `None` when unreadable.
    pub changed_files: Option<u32>,
    pub untracked_files: Option<u32>,
    /// Commits on no remote branch. `None` when unreadable or there is no remote.
    pub unpushed_commits: Option<u32>,
    pub locked: bool,
    pub lock_reason: Option<String>,
    /// Git still lists the worktree but its folder is gone.
    pub folder_missing: bool,
}

/// One running program. Child processes are folded into the process that
/// started them, so `npm run dev` and the server under it are one row.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Process {
    pub pid: u32,
    /// Short, recognisable name, such as "vite" or "npm run dev".
    pub name: String,
    pub command: String,
    #[serde(serialize_with = "lossy")]
    pub cwd: PathBuf,
    /// The linked worktree it runs in. `None` for the main checkout.
    #[serde(serialize_with = "lossy_option")]
    pub worktree_path: Option<PathBuf>,
    pub agent: Agent,
    pub status: Status,
    pub reason: String,
    pub started_at: Option<i64>,
    /// The living program that started it, such as "Claude Code" or "zsh".
    pub started_by: Option<String>,
    pub ports: Vec<Port>,
    /// How many processes are folded into this row, besides itself.
    pub child_count: u32,
    /// Including folded children.
    pub memory_bytes: u64,
    pub folder_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Port {
    pub port: u16,
    /// The process that holds the port; may be a folded child.
    pub pid: u32,
    /// Reachable from other machines, not only this one.
    pub exposed: bool,
    /// Open connections to it right now. Only Linux gives a real count; on
    /// macOS and Windows, any number above zero means "at least one".
    pub connections: u32,
}

/// JSON cannot hold a path that is not valid Unicode, and one odd folder must
/// not cost the user the whole report.
fn lossy<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_str(&path.to_string_lossy())
}

fn lossy_option<S: Serializer>(path: &Option<PathBuf>, to: S) -> Result<S::Ok, S::Error> {
    path.as_ref().map(|path| path.to_string_lossy()).serialize(to)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn json_survives_paths_that_are_not_unicode() {
        use std::os::unix::ffi::OsStringExt;

        let odd = PathBuf::from(std::ffi::OsString::from_vec(b"/code/\xff".to_vec()));
        let process = Process {
            pid: 1,
            name: "odd".into(),
            command: "odd".into(),
            cwd: odd.clone(),
            worktree_path: Some(odd),
            agent: Agent::Unknown,
            status: Status::Unknown,
            reason: String::new(),
            started_at: None,
            started_by: None,
            ports: Vec::new(),
            child_count: 0,
            memory_bytes: 0,
            folder_missing: false,
        };
        let json = serde_json::to_value(&process).unwrap();
        assert_eq!(json["cwd"], "/code/\u{fffd}");
        assert_eq!(json["worktreePath"], "/code/\u{fffd}");
        let none = Process { worktree_path: None, ..process };
        assert!(serde_json::to_value(&none).unwrap()["worktreePath"].is_null());
    }
}
