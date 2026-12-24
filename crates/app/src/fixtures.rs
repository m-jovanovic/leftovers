//! Short builders for test data.

use std::path::PathBuf;

use jiff::{civil, tz::TimeZone};
use leftovers::model::*;

pub const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 24 * HOUR;

/// Milliseconds since the epoch for a local date and time.
pub fn at(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> i64 {
    let local = civil::date(year, month, day).at(hour, minute, 0, 0);
    local.to_zoned(TimeZone::system()).unwrap().timestamp().as_millisecond()
}

pub fn now() -> i64 {
    at(2026, 12, 23, 14, 30)
}

pub fn worktree(name: &str, status: Status) -> Worktree {
    Worktree {
        path: format!("/home/sam/code/app/.claude/worktrees/{name}").into(),
        name: name.into(),
        branch: Some(name.into()),
        head: Some("a1b2c3d".into()),
        agent: Agent::ClaudeCode,
        status,
        reason: "2 uncommitted files, idle 4 days".into(),
        last_activity_at: Some(now() - 4 * DAY),
        changed_files: Some(0),
        untracked_files: Some(0),
        unpushed_commits: Some(0),
        locked: false,
        lock_reason: None,
        folder_missing: false,
        merged_pr: None,
    }
}

pub fn process(pid: u32, status: Status) -> Process {
    Process {
        pid,
        name: "vite".into(),
        command: "node node_modules/.bin/vite --port 5173".into(),
        cwd: "/home/sam/code/app".into(),
        worktree_path: None,
        agent: Agent::Unknown,
        status,
        reason: "Running for 5 hours, nothing connected".into(),
        started_at: Some(now() - 5 * HOUR),
        started_by: None,
        ports: Vec::new(),
        children: Vec::new(),
        memory_bytes: 200 << 20,
        folder_missing: false,
    }
}

pub fn port(port: u16) -> Port {
    Port { port, pid: 1, exposed: false, connections: 0 }
}

pub fn container(name: &str, status: Status) -> Container {
    Container {
        id: format!("{name}-full-id"),
        name: name.into(),
        image: "postgres:17".into(),
        status,
        reason: "Stopped 5 days ago".into(),
        agent: Agent::Unknown,
        running: false,
        removes_itself: false,
        created_at: Some(now() - 6 * DAY),
        changed_at: Some(now() - 5 * DAY),
        folder: None,
        folder_missing: false,
        worktree_path: None,
        compose_project: Some("shop-stack".into()),
        ports: Vec::new(),
        volumes: Vec::new(),
    }
}

pub fn volume(name: &str, status: Status) -> Volume {
    Volume {
        name: name.into(),
        status,
        reason: "No container uses it".into(),
        agent: Agent::Unknown,
        created_at: Some(now() - 6 * DAY),
        anonymous: false,
        compose_project: None,
        used_by: Vec::new(),
    }
}

pub fn pull_request(number: u64) -> PullRequest {
    PullRequest {
        number,
        title: "Round cart totals".into(),
        url: format!("https://github.com/sam/app/pull/{number}"),
        merged_at: now() - 2 * DAY,
    }
}

pub fn project(name: &str, worktrees: Vec<Worktree>, processes: Vec<Process>) -> Project {
    Project {
        path: PathBuf::from(format!("/home/sam/code/{name}")),
        name: name.into(),
        worktrees,
        processes,
        docker: Docker::default(),
    }
}

pub fn report(projects: Vec<Project>) -> Report {
    Report {
        schema_version: SCHEMA_VERSION,
        scanned_at: now(),
        duration_ms: 400,
        limits: Limits::default(),
        projects,
        other: Docker::default(),
        warnings: Vec::new(),
    }
}
