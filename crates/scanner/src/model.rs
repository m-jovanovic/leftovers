//! What a scan finds. The app uses these types directly; `--json` prints them.
//! All times are milliseconds since the Unix epoch.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize, Serializer};

pub const SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub schema_version: u32,
    pub scanned_at: i64,
    pub duration_ms: u64,
    pub limits: Limits,
    pub projects: Vec<Project>,
    /// Docker containers and volumes that lead to no known project.
    pub other: Docker,
    /// Things the scan could not read, in plain words.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    /// The main checkout's path. Unique within a report.
    #[serde(serialize_with = "lossy")]
    pub path: PathBuf,
    pub name: String,
    /// Linked worktrees only. The main checkout is the project itself.
    pub worktrees: Vec<Worktree>,
    pub processes: Vec<Process>,
    pub docker: Docker,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Docker {
    pub containers: Vec<Container>,
    pub volumes: Vec<Volume>,
}

impl Docker {
    pub fn is_empty(&self) -> bool {
        self.containers.is_empty() && self.volumes.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    InUse,
    ProbablyDone,
    Unknown,
}

impl Status {
    /// Lists start with what can go.
    pub fn rank(self) -> u8 {
        match self {
            Self::ProbablyDone => 0,
            Self::Unknown => 1,
            Self::InUse => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Agent {
    ClaudeCode,
    Codex,
    Cursor,
    Unknown,
}

impl Agent {
    /// Empty when no agent is known.
    pub fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::Unknown => "",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    /// Only when GitHub was asked and every commit here is in it.
    pub merged_pr: Option<PullRequest>,
}

/// One running program. Child processes are folded into the process that
/// started them, so `npm run dev` and the server under it are one row.
#[derive(Debug, Clone, Serialize, Deserialize)]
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
    /// The processes folded into this row, besides itself.
    pub children: Vec<Member>,
    /// Including folded children.
    pub memory_bytes: u64,
    pub folder_missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// One process, told apart from a later one that gets the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub pid: u32,
    pub started_at: Option<i64>,
}

/// A merged pull request that holds every commit of a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub merged_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    /// Full id. Unique within a report.
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: Status,
    pub reason: String,
    pub agent: Agent,
    pub running: bool,
    /// Docker removes it as soon as it stops, along with its volumes that have
    /// no name, as after `docker run --rm`.
    pub removes_itself: bool,
    pub created_at: Option<i64>,
    /// When it last started, or when it stopped if it is not running.
    pub changed_at: Option<i64>,
    /// The folder it was started for, from its labels or bind mounts.
    #[serde(serialize_with = "lossy_option")]
    pub folder: Option<PathBuf>,
    pub folder_missing: bool,
    /// The linked worktree that folder is in, if any.
    #[serde(serialize_with = "lossy_option")]
    pub worktree_path: Option<PathBuf>,
    pub compose_project: Option<String>,
    /// Ports published on this machine.
    pub ports: Vec<u16>,
    /// Names of the volumes it mounts.
    pub volumes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Volume {
    /// Unique within a report.
    pub name: String,
    pub status: Status,
    pub reason: String,
    pub agent: Agent,
    pub created_at: Option<i64>,
    /// Docker named it, not a person.
    pub anonymous: bool,
    pub compose_project: Option<String>,
    /// Names of the containers that mount it, running or not.
    pub used_by: Vec<String>,
}

/// JSON cannot hold a path that is not valid Unicode, and one odd folder must
/// not cost the user the whole report.
pub(crate) fn lossy<S: Serializer>(path: &Path, to: S) -> Result<S::Ok, S::Error> {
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
            children: Vec::new(),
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
