//! A believable machine, for `--sample` and for working on the window.
//! Reasons and warnings are worded the way the scanner words them.

use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use gpui::Context;
use leftovers::{
    Options,
    cleanup::{Plan, Step, Target},
    disk::Size,
    model::{
        Agent, Container, Docker, Limits, Member, Port, Process, Project, PullRequest, Report,
        SCHEMA_VERSION, Status, Volume, Worktree,
    },
};

use crate::{
    items::{Group, Kind},
    settings::Settings,
    store::{Machine, Sizes, Store, Update},
};

/// What `--sample=` takes.
#[cfg(test)]
pub const STATES: [&str; 13] = [
    "default",
    "first-run",
    "clean",
    "empty",
    "huge",
    "error",
    "loading",
    "cleanup",
    "cleanup-running",
    "cleanup-done",
    "github-off",
    "update",
    "update-failed",
];

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const MB: u64 = 1 << 20;

const CODE: &str = "/Users/sam/code";
const WORK: &str = "/Users/sam/work";

/// A store that only pretends: it never scans, saves or runs anything real.
pub fn store(state: &str, _cx: &mut Context<Store>) -> Store {
    let settings = Settings {
        roots: if state == "first-run" { Vec::new() } else { vec![CODE.into(), WORK.into()] },
        github: !matches!(state, "first-run" | "github-off"),
        ..Settings::default()
    };
    let machine = SampleMachine {
        state: state.to_owned(),
        settings: Mutex::new(settings),
        gone: Mutex::default(),
    };
    let report = (!matches!(state, "error" | "loading")).then(|| report(state));
    let mut store = Store::with_report(Arc::new(machine), report);
    if let Some(groups) = &store.groups {
        store.sizes = sizes(groups);
    }
    match state {
        // Never finishes, so every other scan waits for it.
        "loading" => store.scanning = true,
        "error" => store.scan_error = Some(NO_GIT.into()),
        "update" | "update-failed" => {
            store.update = Some(Update {
                version: "9.9.9".into(),
                command: Some("curl -fsSL https://example.com/install.sh | sh".into()),
                running: false,
                error: (state == "update-failed").then(|| "The download did not finish.".into()),
            });
        }
        "cleanup" | "cleanup-running" | "cleanup-done" => {
            let mut targets = store.all_done_targets();
            // One that is refused.
            targets.push(Target::Worktree("/Users/sam/.codex/worktrees/91c4/storefront".into()));
            store.cleanup = store.prepare(&targets);
        }
        _ => {}
    }
    if let Some(cleanup) = &mut store.cleanup {
        let finished = match state {
            "cleanup-running" => 3,
            "cleanup-done" => cleanup.plans.len(),
            _ => 0,
        };
        cleanup.running = state == "cleanup-running";
        if cleanup.running {
            cleanup.current.insert(finished);
        }
        for run in &mut cleanup.plans[..finished] {
            run.done = run.plan.steps.len();
            run.result = Some(Ok(()));
        }
        if state == "cleanup-done" {
            cleanup.plans[1].done = 0;
            cleanup.plans[1].result =
                Some(Err("Something connected to it since the last scan.".into()));
        }
    }
    store
}

/// The same every time, and different for each.
fn sizes(groups: &[Group]) -> Sizes {
    let items = groups.iter().flat_map(|group| &group.items);
    let worktrees = [1430, 612, 2180, 96, 875].into_iter().cycle();
    items
        .filter(|item| matches!(item.kind, Kind::Worktree(_) | Kind::Volume(_)))
        .zip(worktrees)
        .map(|(item, mb)| (item.target.clone(), Size { bytes: mb * MB, at_least: false }))
        .collect()
}

const NO_GIT: &str = "The scan stopped before it finished: git was not found on this computer.";

struct SampleMachine {
    state: String,
    settings: Mutex<Settings>,
    /// What was "cleaned up" so far.
    gone: Mutex<HashSet<Target>>,
}

impl Machine for SampleMachine {
    fn scan(&self, _options: &Options) -> Result<Report, String> {
        pause(500);
        if self.state == "error" {
            return Err(NO_GIT.into());
        }
        let mut report = report(&self.state);
        let gone = self.gone.lock().unwrap();
        for project in &mut report.projects {
            project.worktrees.retain(|w| !gone.contains(&Target::Worktree(w.path.clone())));
            // Pretended start times move along, so go by the id alone.
            project.processes.retain(|process| {
                !gone
                    .iter()
                    .any(|t| matches!(t, Target::Process { pid, .. } if *pid == process.pid))
            });
        }
        let dockers = report.projects.iter_mut().map(|project| &mut project.docker);
        for docker in dockers.chain([&mut report.other]) {
            docker.containers.retain(|c| !gone.contains(&Target::Container(c.id.clone())));
            docker.volumes.retain(|v| !gone.contains(&Target::Volume(v.name.clone())));
        }
        Ok(report)
    }

    fn plan(&self, report: &Report, target: &Target) -> Result<Plan, String> {
        plan(report, target)
    }

    fn run(&self, plan: &Plan, done: &mut dyn FnMut(usize)) -> Result<(), String> {
        for finished in 1..=plan.steps.len() {
            pause(700);
            done(finished);
        }
        let mut gone = self.gone.lock().unwrap();
        gone.insert(plan.target.clone());
        if let Target::Worktree(path) = &plan.target {
            gone.extend(inside(&report(&self.state), path).into_iter().map(|(target, _)| target));
        }
        Ok(())
    }

    fn update(&self, _command: &str) -> String {
        pause(3000);
        "This window only shows made-up data.".into()
    }

    fn load_settings(&self) -> Result<Settings, String> {
        Ok(self.settings.lock().unwrap().clone())
    }

    fn save_settings(&self, settings: Settings) -> Result<Settings, String> {
        *self.settings.lock().unwrap() = settings.clone();
        Ok(settings)
    }
}

fn pause(ms: u64) {
    if !cfg!(test) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// Stands in for `leftovers::cleanup::plan`, with the same words whatever
/// system this runs on.
fn plan(report: &Report, target: &Target) -> Result<Plan, String> {
    let gone = "It is no longer there.";
    let projects = || report.projects.iter();
    let dockers = || projects().map(|project| &project.docker).chain([&report.other]);
    let (title, steps, warning) = match target {
        Target::Worktree(path) => {
            let (project, worktree) = projects()
                .flat_map(|project| project.worktrees.iter().map(move |w| (project, w)))
                .find(|(_, worktree)| worktree.path == *path)
                .ok_or(gone)?;
            if worktree.status != Status::ProbablyDone {
                return Err(format!("Not proven to be done: {}.", worktree.reason));
            }
            let mut steps: Vec<Step> =
                inside(report, path).into_iter().flat_map(|(_, steps)| steps).collect();
            let (project, path) = (project.path.to_string_lossy(), path.to_string_lossy());
            steps.push(step("git", &["-C", &project, "worktree", "remove", &path]));
            (format!("Remove worktree {}", worktree.name), steps, None)
        }
        Target::Process { pid, .. } => {
            let process = projects()
                .flat_map(|project| &project.processes)
                .find(|process| process.pid == *pid)
                .ok_or(gone)?;
            if process.status == Status::InUse {
                return Err(format!("It is in use: {}.", process.reason));
            }
            (format!("Stop {}", process.name), stop(process), None)
        }
        Target::Container(id) => {
            let container = dockers()
                .flat_map(|docker| &docker.containers)
                .find(|container| container.id == *id)
                .ok_or(gone)?;
            if container.status == Status::InUse {
                return Err(format!("It is in use: {}.", container.reason));
            }
            let warning = "Anything written inside the container is lost.";
            (format!("Remove container {}", container.name), remove(container), Some(warning))
        }
        Target::Volume(name) => {
            let volume = dockers()
                .flat_map(|docker| &docker.volumes)
                .find(|volume| volume.name == *name)
                .ok_or(gone)?;
            if let Some(user) = volume.used_by.first() {
                return Err(format!("The container {user} uses it."));
            }
            let steps = vec![step("docker", &["volume", "rm", name])];
            (format!("Remove volume {name}"), steps, Some("The data in it is lost."))
        }
    };
    Ok(Plan::example(target.clone(), title, steps, warning.map(String::from)))
}

/// The abandoned processes and containers in a worktree, and how they go.
fn inside(report: &Report, worktree: &Path) -> Vec<(Target, Vec<Step>)> {
    let here = |path: &Option<std::path::PathBuf>, status| {
        path.as_deref() == Some(worktree) && status == Status::ProbablyDone
    };
    let mut found = Vec::new();
    for project in &report.projects {
        for process in project.processes.iter().filter(|p| here(&p.worktree_path, p.status)) {
            let target = Target::Process { pid: process.pid, started_at: process.started_at };
            found.push((target, stop(process)));
        }
        let containers = project.docker.containers.iter();
        for container in containers.filter(|c| here(&c.worktree_path, c.status)) {
            found.push((Target::Container(container.id.clone()), remove(container)));
        }
    }
    found
}

fn stop(process: &Process) -> Vec<Step> {
    let pids: Vec<String> = std::iter::once(process.pid)
        .chain(process.children.iter().map(|child| child.pid))
        .map(|pid| pid.to_string())
        .collect();
    vec![step("kill", &pids.iter().map(String::as_str).collect::<Vec<_>>())]
}

fn remove(container: &Container) -> Vec<Step> {
    let mut steps = Vec::new();
    if container.running {
        steps.push(step("docker", &["stop", &container.name]));
    }
    steps.push(step("docker", &["rm", &container.name]));
    steps
}

fn step(program: &str, args: &[&str]) -> Step {
    Step { program: program.into(), args: args.iter().map(|arg| (*arg).to_owned()).collect() }
}

fn ago(ms: i64) -> Option<i64> {
    Some(now() - ms)
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// The report for one of `STATES`. Anything else gets the default one.
pub fn report(state: &str) -> Report {
    let mut report = Report {
        schema_version: SCHEMA_VERSION,
        scanned_at: now(),
        duration_ms: 640,
        limits: Limits::default(),
        projects: match state {
            "empty" => Vec::new(),
            "huge" => many_projects(),
            _ => projects(),
        },
        other: if state == "empty" { Docker::default() } else { other_docker() },
        warnings: Vec::new(),
    };
    match state {
        "first-run" => {
            // No folders were chosen yet, so only what runs leads anywhere.
            for project in &mut report.projects {
                project.worktrees.clear();
            }
            report
                .projects
                .retain(|project| !project.processes.is_empty() || !project.docker.is_empty());
        }
        "clean" => {
            for project in &mut report.projects {
                project.worktrees.retain(|item| item.status != Status::ProbablyDone);
                project.processes.retain(|item| item.status != Status::ProbablyDone);
                keep_docker_in_use(&mut project.docker);
            }
            keep_docker_in_use(&mut report.other);
        }
        "github-off" => {
            for worktree in report.projects.iter_mut().flat_map(|p| &mut p.worktrees) {
                if worktree.merged_pr.take().is_some() {
                    worktree.reason = match worktree.last_activity_at {
                        Some(at) if now() - at < 3 * DAY => {
                            worktree.status = Status::Unknown;
                            "Clean and pushed, but idle for only 2 days".into()
                        }
                        Some(at) => format!("Clean and pushed, idle {} days", (now() - at) / DAY),
                        None => "Clean and pushed".into(),
                    };
                }
            }
        }
        "empty" | "huge" => {}
        _ => {
            report.warnings = vec![
                "Could not read /Users/sam/code/archive: Permission denied (os error 13)".into(),
                "Could not read the remote branches of /Users/sam/code/atlas: Permission denied (os error 13)"
                    .into(),
            ];
        }
    }
    report
}

fn keep_docker_in_use(docker: &mut Docker) {
    docker.containers.retain(|item| item.status != Status::ProbablyDone);
    docker.volumes.retain(|item| item.status != Status::ProbablyDone);
}

fn worktree(path: String, branch: &str, status: Status, reason: &str) -> Worktree {
    let name = Path::new(&path).file_name().unwrap_or_default().to_string_lossy().into_owned();
    Worktree {
        agent: agent_of(&path),
        path: path.into(),
        name,
        branch: (!branch.is_empty()).then(|| branch.to_owned()),
        head: Some("7c1e09b".into()),
        status,
        reason: reason.into(),
        last_activity_at: None,
        changed_files: Some(0),
        untracked_files: Some(0),
        unpushed_commits: Some(0),
        locked: false,
        lock_reason: None,
        folder_missing: false,
        merged_pr: None,
    }
}

fn process(pid: u32, name: &str, cwd: &str, status: Status, reason: &str) -> Process {
    Process {
        pid,
        name: name.into(),
        command: name.into(),
        cwd: cwd.into(),
        worktree_path: None,
        agent: agent_of(cwd),
        status,
        reason: reason.into(),
        started_at: None,
        started_by: None,
        ports: Vec::new(),
        children: Vec::new(),
        memory_bytes: 90 * MB,
        folder_missing: false,
    }
}

fn agent_of(path: &str) -> Agent {
    [("/.claude/", Agent::ClaudeCode), ("/.codex/", Agent::Codex), ("/.cursor/", Agent::Cursor)]
        .into_iter()
        .find(|(folder, _)| path.contains(folder))
        .map_or(Agent::Unknown, |(_, agent)| agent)
}

fn port(port: u16, pid: u32) -> Port {
    Port { port, pid, exposed: false, connections: 0 }
}

fn children(pids: std::ops::Range<u32>, age: i64) -> Vec<Member> {
    pids.map(|pid| Member { pid, started_at: ago(age) }).collect()
}

fn container(name: &str, image: &str, status: Status, reason: &str) -> Container {
    Container {
        id: made_up_id(name),
        name: name.into(),
        image: image.into(),
        status,
        reason: reason.into(),
        agent: Agent::Unknown,
        running: false,
        removes_itself: false,
        created_at: None,
        changed_at: None,
        folder: None,
        folder_missing: false,
        worktree_path: None,
        compose_project: None,
        ports: Vec::new(),
        volumes: Vec::new(),
    }
}

fn volume(name: &str, status: Status, reason: &str) -> Volume {
    Volume {
        name: name.into(),
        status,
        reason: reason.into(),
        agent: Agent::Unknown,
        created_at: None,
        anonymous: false,
        compose_project: None,
        used_by: Vec::new(),
    }
}

/// 64 hexadecimal characters that are always the same for the same name.
fn made_up_id(name: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    (0..4)
        .map(|_| {
            for byte in name.bytes() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
            format!("{hash:016x}")
        })
        .collect()
}

fn pull_request(repo: &str, number: u64, title: &str, merged: i64) -> Option<PullRequest> {
    Some(PullRequest {
        number,
        title: title.into(),
        url: format!("https://github.com/tidewater/{repo}/pull/{number}"),
        merged_at: now() - merged,
    })
}

fn project(path: &str, worktrees: Vec<Worktree>, processes: Vec<Process>) -> Project {
    Project {
        path: path.into(),
        name: path.rsplit('/').next().unwrap_or(path).into(),
        worktrees,
        processes,
        docker: Docker::default(),
    }
}

fn projects() -> Vec<Project> {
    use Status::{InUse, ProbablyDone, Unknown};

    let shop = &format!("{CODE}/storefront");
    let checkout = &format!("{shop}/.claude/worktrees/checkout-address-form");
    let search = &format!("{shop}/.claude/worktrees/product-search");
    let maps = &format!("{CODE}/tidewater-maps");
    let api = &format!("{CODE}/ledger-api");
    let keys = &"/Users/sam/.codex/worktrees/2fd0/ledger-api".to_owned();
    let infra = &format!("{WORK}/platform-infrastructure");
    let design = &format!("{CODE}/design-tokens");
    let notes = &format!("{CODE}/field-notes");

    vec![
        Project {
            docker: Docker {
                containers: vec![
                    Container {
                        agent: Agent::ClaudeCode,
                        created_at: ago(12 * DAY + 4 * HOUR),
                        changed_at: ago(9 * DAY),
                        folder: Some(checkout.into()),
                        worktree_path: Some(checkout.into()),
                        compose_project: Some("checkout-address-form".into()),
                        volumes: vec!["checkout-address-form_pgdata".into()],
                        ..container(
                            "checkout-address-form-db-1",
                            "postgres:17-alpine",
                            ProbablyDone,
                            "Made by Compose, stopped 9 days ago",
                        )
                    },
                    Container {
                        running: true,
                        created_at: ago(40 * DAY),
                        changed_at: ago(3 * HOUR),
                        folder: Some(shop.into()),
                        compose_project: Some("storefront".into()),
                        ports: vec![5432],
                        volumes: vec!["storefront_pgdata".into()],
                        ..container(
                            "storefront-db-1",
                            "postgres:17-alpine",
                            InUse,
                            "Running for 3 hours",
                        )
                    },
                ],
                volumes: vec![
                    Volume {
                        created_at: ago(12 * DAY + 4 * HOUR),
                        compose_project: Some("checkout-address-form".into()),
                        used_by: vec!["checkout-address-form-db-1".into()],
                        ..volume(
                            "checkout-address-form_pgdata",
                            Unknown,
                            "May hold data, only stopped containers use it",
                        )
                    },
                    Volume {
                        created_at: ago(40 * DAY),
                        compose_project: Some("storefront".into()),
                        used_by: vec!["storefront-db-1".into()],
                        ..volume("storefront_pgdata", InUse, "storefront-db-1 is using it")
                    },
                ],
            },
            ..project(
                shop,
                vec![
                    Worktree {
                        head: Some("e41f7a2".into()),
                        last_activity_at: ago(12 * DAY + 3 * HOUR),
                        merged_pr: pull_request(
                            "storefront",
                            418,
                            "Split the checkout address form into steps",
                            11 * DAY,
                        ),
                        ..worktree(
                            checkout.clone(),
                            "claude/checkout-address-form",
                            ProbablyDone,
                            "Pull request #418 was merged, idle 12 days",
                        )
                    },
                    Worktree {
                        head: Some("0b93d5c".into()),
                        last_activity_at: ago(2 * DAY + 5 * HOUR),
                        merged_pr: pull_request(
                            "storefront",
                            431,
                            "Round cart totals per line, not per item",
                            2 * DAY,
                        ),
                        ..worktree(
                            format!("{shop}/.claude/worktrees/fix-cart-rounding"),
                            "claude/fix-cart-rounding",
                            ProbablyDone,
                            "Pull request #431 was merged, idle 2 days",
                        )
                    },
                    Worktree {
                        head: Some("9ad2c10".into()),
                        last_activity_at: ago(4 * MINUTE),
                        changed_files: Some(7),
                        untracked_files: Some(2),
                        unpushed_commits: Some(3),
                        ..worktree(
                            search.clone(),
                            "claude/product-search-with-typo-tolerance-and-synonyms",
                            InUse,
                            "Claude Code is open in it",
                        )
                    },
                    Worktree {
                        head: Some("44be1f0".into()),
                        last_activity_at: ago(9 * DAY),
                        changed_files: Some(3),
                        untracked_files: Some(1),
                        ..worktree(
                            "/Users/sam/.codex/worktrees/91c4/storefront".into(),
                            "",
                            Unknown,
                            "4 uncommitted files, idle 9 days",
                        )
                    },
                ],
                vec![
                    Process {
                        command: format!(
                            "node {shop}/node_modules/.bin/next dev --turbo --port 3001"
                        ),
                        worktree_path: Some(checkout.into()),
                        started_at: ago(12 * DAY + 4 * HOUR),
                        ports: vec![port(3001, 48230)],
                        children: children(48228..48231, 12 * DAY + 4 * HOUR),
                        memory_bytes: 812 * MB,
                        ..process(
                            48213,
                            "next dev",
                            checkout,
                            ProbablyDone,
                            "Claude Code that started it has closed, running 12 days",
                        )
                    },
                    Process {
                        command: format!("node {shop}/node_modules/.bin/next dev --turbo"),
                        worktree_path: Some(search.into()),
                        started_at: ago(2 * HOUR + 10 * MINUTE),
                        started_by: Some("Claude Code".into()),
                        ports: vec![Port { connections: 1, ..port(3000, 71911) }],
                        children: children(71909..71912, 2 * HOUR),
                        memory_bytes: 655 * MB,
                        ..process(71904, "next dev", search, InUse, "Claude Code is still open")
                    },
                ],
            )
        },
        project(
            maps,
            vec![
                Worktree {
                    head: Some("c02d1ee".into()),
                    last_activity_at: ago(23 * DAY),
                    ..worktree(
                        "/Users/sam/.cursor/worktrees/tidewater-maps/k3x9q".into(),
                        "cursor/tile-cache-eviction",
                        ProbablyDone,
                        "Clean and pushed, idle 23 days",
                    )
                },
                Worktree {
                    head: Some("5f7730d".into()),
                    last_activity_at: ago(16 * DAY),
                    unpushed_commits: Some(2),
                    ..worktree(
                        "/Users/sam/.cursor/worktrees/tidewater-maps/m81ab".into(),
                        "cursor/tide-table-import",
                        Unknown,
                        "2 commits not pushed, idle 16 days",
                    )
                },
                Worktree {
                    head: Some("1187acb".into()),
                    changed_files: None,
                    untracked_files: None,
                    unpushed_commits: None,
                    folder_missing: true,
                    ..worktree(
                        "/Volumes/Scratch/tidewater-offline".into(),
                        "offline-tiles",
                        Unknown,
                        "Folder is gone, but git still lists it",
                    )
                },
            ],
            vec![
                Process {
                    command: "node node_modules/.bin/vite --host 0.0.0.0 --port 5174".into(),
                    started_at: ago(8 * DAY + 7 * HOUR),
                    ports: vec![Port { exposed: true, ..port(5174, 39081) }, port(24678, 39081)],
                    children: children(39081..39082, 8 * DAY),
                    memory_bytes: 236 * MB,
                    folder_missing: true,
                    ..process(
                        39077,
                        "vite",
                        "/Users/sam/.cursor/worktrees/tidewater-maps/p20zz",
                        ProbablyDone,
                        "Its folder was deleted",
                    )
                },
                Process {
                    command: format!(
                        "{maps}/target/release/tileserver --bind 0.0.0.0:8080 --cache-dir /Users/sam/Library/Caches/tidewater/tiles --max-zoom 18 --styles config/styles/nautical.json --styles config/styles/satellite-hybrid.json --log-level info"
                    ),
                    started_at: ago(3 * DAY),
                    started_by: Some("zsh".into()),
                    ports: vec![Port { exposed: true, connections: 1, ..port(8080, 80112) }],
                    memory_bytes: 1331 * MB,
                    ..process(
                        80112,
                        "tileserver",
                        maps,
                        InUse,
                        "Something is connected to port 8080",
                    )
                },
            ],
        ),
        Project {
            docker: Docker {
                containers: vec![Container {
                    agent: Agent::Codex,
                    running: true,
                    created_at: ago(19 * DAY),
                    changed_at: ago(19 * DAY),
                    folder: Some("/Users/sam/.codex/worktrees/77ae/ledger-api".into()),
                    folder_missing: true,
                    ports: vec![6380],
                    ..container(
                        "ledger-queue-test",
                        "redis:8",
                        ProbablyDone,
                        "Its folder was deleted",
                    )
                }],
                volumes: Vec::new(),
            },
            ..project(
                api,
                vec![
                    Worktree {
                        head: Some("ab90f3e".into()),
                        last_activity_at: ago(4 * DAY + 2 * HOUR),
                        ..worktree(
                            keys.clone(),
                            "codex/idempotency-keys",
                            ProbablyDone,
                            "Clean and pushed, idle 4 days",
                        )
                    },
                    Worktree {
                        head: Some("d3308c4".into()),
                        last_activity_at: ago(31 * DAY),
                        locked: true,
                        lock_reason: Some("keep until the December close is signed off".into()),
                        ..worktree(
                            format!("{CODE}/ledger-api-release"),
                            "release/2026.12",
                            Unknown,
                            "Locked: keep until the December close is signed off, idle 31 days",
                        )
                    },
                ],
                vec![
                    Process {
                        command: "python -m uvicorn ledger.main:app --reload --port 8000".into(),
                        worktree_path: Some(keys.into()),
                        started_at: ago(4 * DAY + 3 * HOUR),
                        ports: vec![port(8000, 20660)],
                        children: children(20662..20663, 4 * DAY),
                        memory_bytes: 148 * MB,
                        ..process(
                            20660,
                            "uvicorn",
                            keys,
                            ProbablyDone,
                            "Codex that started it has closed, running 4 days",
                        )
                    },
                    Process {
                        command: "python -m pytest --looponfail tests/reconciliation".into(),
                        started_at: ago(5 * HOUR),
                        memory_bytes: 97 * MB,
                        ..process(
                            20671,
                            "pytest --looponfail",
                            api,
                            Unknown,
                            "What started it has closed, but it has only run for 5 hours",
                        )
                    },
                ],
            )
        },
        project(
            infra,
            vec![
                Worktree {
                    head: Some("6e5b2d7".into()),
                    last_activity_at: ago(41 * DAY),
                    unpushed_commits: None,
                    ..worktree(
                        format!("{infra}/.claude/worktrees/eu-west-failover"),
                        "claude/eu-west-failover",
                        Unknown,
                        "No remote to compare with, idle 41 days",
                    )
                },
                Worktree {
                    head: Some("f0921bb".into()),
                    last_activity_at: ago(430 * DAY),
                    changed_files: None,
                    untracked_files: None,
                    unpushed_commits: None,
                    ..worktree(
                        format!("{infra}/.claude/worktrees/rotate-service-account-credentials"),
                        "claude/rotate-service-account-credentials-for-staging-and-production-clusters",
                        Unknown,
                        "Could not open the folder: Permission denied (os error 13)",
                    )
                },
            ],
            vec![],
        ),
        project(
            design,
            vec![],
            vec![Process {
                command: "node node_modules/.bin/storybook dev -p 6006 --no-open".into(),
                agent: Agent::Cursor,
                started_at: ago(26 * HOUR),
                started_by: Some("Cursor".into()),
                ports: vec![port(6006, 66120)],
                children: children(66124..66126, 26 * HOUR),
                memory_bytes: 418 * MB,
                ..process(66120, "storybook", design, InUse, "Cursor is still open")
            }],
        ),
        project(
            notes,
            vec![Worktree {
                head: Some("28d61c9".into()),
                last_activity_at: ago(40 * MINUTE),
                changed_files: Some(1),
                ..worktree(
                    format!("{notes}/.claude/worktrees/sync-conflicts"),
                    "claude/sync-conflicts",
                    InUse,
                    "Changed 40 minutes ago",
                )
            }],
            vec![],
        ),
    ]
}

fn other_docker() -> Docker {
    Docker {
        containers: vec![
            Container {
                created_at: ago(64 * DAY),
                changed_at: ago(38 * DAY),
                compose_project: Some("kafka-tutorial".into()),
                ..container(
                    "kafka-tutorial-broker-1",
                    "apache/kafka:4.1.0",
                    Status::ProbablyDone,
                    "Made by Compose, stopped 38 days ago",
                )
            },
            Container {
                created_at: ago(6 * DAY),
                changed_at: ago(6 * DAY),
                ..container(
                    "eager_lovelace",
                    "python:3.14-slim",
                    Status::Unknown,
                    "Stopped 6 days ago, not made by Compose",
                )
            },
        ],
        volumes: vec![
            Volume {
                created_at: ago(38 * DAY),
                anonymous: true,
                ..volume(
                    &made_up_id("volume"),
                    Status::ProbablyDone,
                    "Unused and unnamed, made 38 days ago",
                )
            },
            Volume {
                created_at: ago(120 * DAY),
                ..volume("old-blog-mysql", Status::Unknown, "May hold data, no container uses it")
            },
        ],
    }
}

fn many_projects() -> Vec<Project> {
    const NAMES: [&str; 14] = [
        "harbour-cli",
        "atlas",
        "quill",
        "beacon-web",
        "orchard",
        "mint-worker",
        "copperline",
        "relay",
        "sundial",
        "parcel-tracker",
        "northstar",
        "ember",
        "switchboard",
        "inkwell",
    ];
    const TASKS: [&str; 10] = [
        "retry-queue",
        "date-picker",
        "oauth-refresh",
        "csv-export",
        "dark-mode",
        "rate-limits",
        "flaky-tests",
        "image-upload",
        "webhooks",
        "empty-states",
    ];
    const AGENTS: [Agent; 4] = [Agent::ClaudeCode, Agent::Codex, Agent::Cursor, Agent::Unknown];
    const STATUSES: [(Status, &str); 4] = [
        (Status::ProbablyDone, "Clean and pushed, idle"),
        (Status::InUse, "Changed 3 hours ago"),
        (Status::Unknown, "1 uncommitted file, idle"),
        (Status::InUse, "Changed 3 hours ago"),
    ];

    let of = |(p, name): (usize, &str)| {
        let path = format!("{CODE}/{name}");
        let mut worktrees = Vec::new();
        for (t, task) in TASKS.iter().enumerate() {
            for n in 1..=3 {
                let (status, reason) = STATUSES[(p + t * n) % 4];
                let days = 8 + t as i64;
                let (age, reason) = match status {
                    Status::InUse => (3 * HOUR, reason.to_owned()),
                    _ => (days * DAY, format!("{reason} {days} days")),
                };
                worktrees.push(Worktree {
                    agent: AGENTS[(p + t) % 4],
                    last_activity_at: ago(age),
                    changed_files: Some(u32::from(status == Status::Unknown)),
                    ..worktree(
                        format!("{path}/.worktrees/{task}-{n}"),
                        &format!("{task}-{n}"),
                        status,
                        &reason,
                    )
                });
            }
        }
        let processes = (0..2)
            .map(|n| {
                let number = (p * 10 + n) as u16;
                let pid = 30_000 + u32::from(number);
                Process {
                    started_at: ago(5 * HOUR),
                    started_by: Some("zsh".into()),
                    ports: vec![port(5100 + number, pid)],
                    ..process(pid, "vite", &path, Status::InUse, "Started by zsh, still open")
                }
            })
            .collect();
        let containers = ["db", "cache", "mail"]
            .iter()
            .map(|service| Container {
                created_at: ago(20 * DAY),
                changed_at: ago(10 * DAY),
                folder: Some(path.clone().into()),
                compose_project: Some(name.into()),
                ..container(
                    &format!("{name}-{service}-1"),
                    "postgres:17",
                    Status::ProbablyDone,
                    "Made by Compose, stopped 10 days ago",
                )
            })
            .collect();
        Project {
            docker: Docker { containers, volumes: Vec::new() },
            ..project(&path, worktrees, processes)
        }
    };
    NAMES.into_iter().enumerate().map(of).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui::AppContext;

    use super::*;
    use crate::items::{count_by_status, group_report};

    #[test]
    fn every_state_has_a_report_with_unique_ids() {
        for state in STATES {
            let groups = group_report(&report(state));
            let ids: Vec<_> = groups.iter().flat_map(|g| g.items.iter().map(|i| &i.id)).collect();
            assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len(), "{state}");
            assert_eq!(ids.is_empty(), state == "empty", "{state}");
        }
    }

    #[test]
    fn states_differ_where_they_should() {
        let counts = |state| count_by_status(&group_report(&report(state)));
        assert_eq!(counts("clean").probably_done, 0);
        assert!(counts("huge").all >= 480, "{:?}", counts("huge"));
        assert!(counts("github-off").probably_done < counts("default").probably_done);
        let off = report("github-off");
        assert!(off.projects.iter().flat_map(|p| &p.worktrees).all(|w| w.merged_pr.is_none()));
        assert!(report("first-run").projects.iter().all(|p| p.worktrees.is_empty()));
    }

    #[gpui::test]
    fn states_open_as_named(cx: &mut gpui::TestAppContext) {
        for state in STATES {
            let store = cx.new(|cx| store(state, cx));
            store.read_with(cx, |store, _| {
                let settled = !matches!(state, "error" | "loading");
                assert_eq!(store.groups.is_some(), settled, "{state}");
                assert_eq!(store.scanning, state == "loading");
                assert_eq!(store.scan_error.is_some(), state == "error");
                assert_eq!(store.cleanup.is_some(), state.starts_with("cleanup"), "{state}");
                assert_eq!(store.busy_cleaning(), state == "cleanup-running");
                if let Some(cleanup) = &store.cleanup {
                    assert!(cleanup.plans.len() > 4);
                    assert_eq!(cleanup.skipped.len(), 1);
                }
            });
        }
    }

    #[gpui::test]
    fn pretends_to_clean_up(cx: &mut gpui::TestAppContext) {
        let store = cx.new(|cx| store("cleanup", cx));
        store.update(cx, |store, cx| store.run_cleanup(cx));
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            assert!(
                store.cleanup.iter().all(|c| c.plans.iter().all(|run| run.result == Some(Ok(()))))
            );
            store.close_cleanup(cx);
            assert_eq!(store.all_done_targets(), []);
            assert!(store.counts().all > 0);
        });
    }
}
