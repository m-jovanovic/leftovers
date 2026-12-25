//! Short builders for test data.

use jiff::{civil, tz::TimeZone};
use leftovers::model::*;

use crate::sample;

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
    let path = format!("/home/sam/code/app/.claude/worktrees/{name}");
    Worktree {
        head: Some("a1b2c3d".into()),
        last_activity_at: Some(now() - 4 * DAY),
        ..sample::worktree(path, name, status, "2 uncommitted files, idle 4 days")
    }
}

pub fn process(pid: u32, status: Status) -> Process {
    let reason = "Running for 5 hours, nothing connected";
    Process {
        command: "node node_modules/.bin/vite --port 5173".into(),
        started_at: Some(now() - 5 * HOUR),
        memory_bytes: 200 << 20,
        ..sample::process(pid, "vite", "/home/sam/code/app", status, reason)
    }
}

pub fn port(port: u16) -> Port {
    Port { port, pid: 1, exposed: false, connections: 0 }
}

pub fn container(name: &str, status: Status) -> Container {
    Container {
        id: format!("{name}-full-id"),
        created_at: Some(now() - 6 * DAY),
        changed_at: Some(now() - 5 * DAY),
        compose_project: Some("shop-stack".into()),
        ..sample::container(name, "postgres:17", status, "Stopped 5 days ago")
    }
}

pub fn volume(name: &str, status: Status) -> Volume {
    Volume {
        created_at: Some(now() - 6 * DAY),
        ..sample::volume(name, status, "No container uses it")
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
    sample::project(&format!("/home/sam/code/{name}"), worktrees, processes)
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
