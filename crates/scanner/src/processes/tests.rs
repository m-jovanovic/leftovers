use std::{
    io::{BufRead, BufReader},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
};

use super::*;
use crate::{model::Limits, paths};

const NOW: i64 = 1_790_000_000_000;
const DAY: i64 = 24 * HOUR;

const APP: &str = "/code/app";
const FIX: &str = "/code/app/.claude/worktrees/fix";

/// A process that has run for 3 days in the main checkout, orphaned unless a
/// test says otherwise.
fn process(pid: u32, parent: u32, args: &[&str]) -> RawProcess {
    RawProcess {
        pid,
        parent_pid: Some(parent),
        name: name::program(args[0]).chars().take(15).collect(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        cwd: Some(APP.into()),
        started_at: Some(NOW - 3 * DAY),
        memory_bytes: 10,
        sockets_known: true,
        service: Some(false),
        ..RawProcess::default()
    }
}

impl RawProcess {
    fn exe(mut self, exe: &str) -> Self {
        self.exe = Some(exe.into());
        self
    }
    fn cwd(mut self, cwd: &str) -> Self {
        self.cwd = Some(cwd.into());
        self
    }
    fn age(mut self, age: i64) -> Self {
        self.started_at = Some(NOW - age);
        self
    }
    fn port(mut self, port: u16, connections: u32) -> Self {
        self.ports.push(Port { port, pid: self.pid, exposed: false, connections });
        self
    }
    fn mark(mut self, agent: Agent) -> Self {
        self.agent_mark = Some(agent);
        self
    }
    fn with(mut self, change: impl FnOnce(&mut Self)) -> Self {
        change(&mut self);
        self
    }
}

fn init() -> RawProcess {
    process(1, 0, &["/sbin/init"]).cwd("/").age(9 * DAY)
}

/// `login` on macOS, which hides everything but its name and parent.
fn mac_login(pid: u32) -> RawProcess {
    RawProcess { pid, name: "login".into(), ..RawProcess::default() }
}

fn snapshot_of(processes: Vec<RawProcess>) -> Snapshot {
    Snapshot { processes, counts_connections: true, ..Snapshot::default() }
}

fn windows(processes: Vec<RawProcess>) -> Snapshot {
    Snapshot { parents_outlive_exit: true, ..snapshot_of(processes) }
}

fn rows_of(snapshot: &Snapshot) -> Vec<Process> {
    let places = [Place { project: APP.into(), worktrees: vec![FIX.into()] }];
    rows(snapshot, &places, &Context { now: NOW, limits: Limits::default(), github: false })
        .remove(0)
}

fn one(processes: Vec<RawProcess>) -> Process {
    only(rows_of(&snapshot_of(processes)))
}

fn only(mut rows: Vec<Process>) -> Process {
    assert_eq!(rows.len(), 1, "{rows:#?}");
    rows.remove(0)
}

#[track_caller]
fn check(row: &Process, status: Status, reason: &str, started_by: Option<&str>) {
    assert_eq!(
        (row.status, row.reason.as_str(), row.started_by.as_deref()),
        (status, reason, started_by)
    );
}

const VITE: &[&str] = &["node", "/code/app/node_modules/.bin/vite", "--port", "5173"];

// Chains

#[test]
fn npm_and_everything_under_it_is_one_row() {
    let row = one(vec![
        init(),
        process(10, 1, &["/usr/bin/tmux", "new"]).cwd("/home/me"),
        process(11, 10, &["-zsh"]),
        process(20, 11, &["npm run dev"]),
        process(21, 20, &["sh", "-c", "vite"]),
        process(22, 21, VITE).port(5173, 0),
        process(
            23,
            22,
            &["/code/app/node_modules/@esbuild/linux-x64/bin/esbuild", "--service=0.25"],
        ),
    ]);
    assert_eq!((row.pid, row.name.as_str(), row.children.len()), (20, "npm run dev", 3));
    assert_eq!(row.memory_bytes, 40);
    assert_eq!(
        row.ports.iter().map(|port| (port.port, port.pid)).collect::<Vec<_>>(),
        [(5173, 22)]
    );
    check(&row, Status::InUse, "Started by tmux, still open", Some("tmux"));
}

#[test]
fn aspire_and_its_services_are_one_row() {
    let dcp = "/Users/me/.nuget/packages/aspire.hosting.orchestration.osx-arm64/9.0.0/tools/dcp";
    let aspire = |parent| {
        vec![
            init(),
            process(4, 1, &["tmux"]).cwd("/"),
            process(5, 4, &["-zsh"]),
            process(20, parent, &["dotnet", "run", "--project", "App.AppHost"]),
            process(21, 20, &["/code/app/App.AppHost/bin/Debug/net9.0/App.AppHost"]),
            // Detached, but it exits after the app host.
            process(22, 1, &[dcp, "start-apiserver", "--monitor", "21"]),
            process(23, 22, &[dcp, "run-controllers", "--monitor", "22"]),
            process(24, 23, &["dotnet", "run", "--project", "Api"]),
            process(25, 24, &["/code/app/Api/bin/Debug/net9.0/Api"]).port(5001, 0),
        ]
    };
    let row = one(aspire(5));
    assert_eq!((row.pid, row.name.as_str(), row.children.len()), (20, "dotnet run", 5));
    assert_eq!(row.ports[0].pid, 25);
    check(&row, Status::InUse, "Started by tmux, still open", Some("tmux"));

    let row = one(aspire(1));
    check(&row, Status::ProbablyDone, "What started it has closed, running 3 days", None);

    // Its app host has gone, and the pid may have been given away.
    for host in [None, Some(process(21, 5, &["node", "x.js"]).age(HOUR).cwd("/"))] {
        let mut left = aspire(1);
        left.retain(|p| !matches!(p.pid, 20 | 21));
        left.extend(host);
        let row = one(left);
        assert_eq!((row.pid, row.status), (22, Status::ProbablyDone));
    }
}

#[test]
fn living_starters() {
    let node = |pid, parent| process(pid, parent, VITE);
    let claude = "/home/me/.local/share/claude/versions/2.1.0";
    let cases: Vec<(&str, Snapshot, &str, &str, Agent)> = vec![
        (
            "Claude Code in a Linux terminal",
            snapshot_of(vec![
                init(),
                process(5, 1, &["/usr/libexec/gnome-terminal-server"]).cwd("/home/me"),
                process(6, 5, &["bash"]),
                process(7, 6, &["claude"]).exe(claude),
                process(8, 7, &["/bin/bash", "-c", "source x && eval 'npx vite'"]),
                node(9, 8),
            ]),
            "Claude Code is still open",
            "Claude Code",
            Agent::ClaudeCode,
        ),
        (
            "Codex hosted by node on macOS",
            snapshot_of(vec![
                process(1, 0, &["/sbin/launchd"]).cwd("/").age(9 * DAY),
                process(4, 1, &["/Applications/iTerm.app/Contents/MacOS/iTerm2"]).cwd("/"),
                mac_login(5),
                process(6, 5, &["-zsh"]),
                process(
                    7,
                    6,
                    &["node", "/opt/homebrew/lib/node_modules/@openai/codex/bin/codex.js"],
                ),
                process(8, 7, &["/bin/zsh", "-lc", "npm start"]),
                node(9, 8),
            ]),
            "Codex is still open",
            "Codex",
            Agent::Codex,
        ),
        (
            "Cursor's terminal on macOS",
            snapshot_of(vec![
                process(1, 0, &["/sbin/launchd"]).cwd("/").age(9 * DAY),
                process(4, 1, &["/Applications/Cursor.app/Contents/MacOS/Cursor"]).cwd("/"),
                process(5, 4, &["Cursor Helper (Plugin)"]).exe(
                    "/Applications/Cursor.app/Contents/Frameworks/Cursor Helper (Plugin).app/x",
                ),
                process(6, 5, &["/bin/zsh", "-i"]),
                node(9, 6),
            ]),
            "Cursor is still open",
            "Cursor",
            Agent::Cursor,
        ),
        (
            "a macOS terminal, where login is not ours to read",
            snapshot_of(vec![mac_login(5), process(6, 5, &["-zsh"]), node(9, 6)]),
            "Started by zsh, still open",
            "zsh",
            Agent::Unknown,
        ),
        (
            "VS Code's terminal on Windows",
            windows(vec![
                process(3, 2, &[r"C:\Windows\explorer.exe"]).cwd(r"C:\Windows"),
                process(4, 3, &[r"C:\Users\me\AppData\Local\Programs\Microsoft VS Code\Code.exe"]),
                process(5, 4, &["powershell.exe", "-noexit", "-command", "try { . 'x.ps1' }"]),
                process(6, 5, &["cmd.exe", "/d", "/s", "/c", "vite"]),
                node(9, 6),
            ]),
            "Started by VS Code, still open",
            "VS Code",
            Agent::Unknown,
        ),
        (
            "a console window opened from the Start menu",
            windows(vec![
                process(3, 2, &[r"C:\Windows\explorer.exe"]).cwd(r"C:\Windows"),
                process(5, 3, &[r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"]),
                node(9, 5),
            ]),
            "Started by PowerShell, still open",
            "PowerShell",
            Agent::Unknown,
        ),
        (
            "a remote login",
            snapshot_of(vec![
                init(),
                process(4, 1, &["sshd: me@pts/0"]).cwd("/"),
                process(5, 4, &["-bash"]),
                node(9, 5),
            ]),
            "Started by SSH, still open",
            "SSH",
            Agent::Unknown,
        ),
        (
            "a clock that was set back between the two",
            snapshot_of(vec![init(), process(4, 1, &["tmux"]).cwd("/").age(DAY), node(9, 4)]),
            "Started by tmux, still open",
            "tmux",
            Agent::Unknown,
        ),
        (
            "a program nobody has heard of",
            snapshot_of(vec![init(), process(4, 1, &["/opt/panes/panes"]).cwd("/"), node(9, 4)]),
            "Started by panes, still open",
            "panes",
            Agent::Unknown,
        ),
    ];
    for (case, snapshot, reason, started_by, agent) in cases {
        let row = only(rows_of(&snapshot));
        assert_eq!(row.name, "vite", "{case}");
        assert_eq!((row.status, row.reason.as_str()), (Status::InUse, reason), "{case}");
        assert_eq!((row.started_by.as_deref(), row.agent), (Some(started_by), agent), "{case}");
    }
}

#[test]
fn abandoned_processes() {
    let vite = |parent| process(9, parent, VITE);
    let cases: Vec<(&str, Snapshot)> = vec![
        ("adopted by init", snapshot_of(vec![init(), vite(1)])),
        ("init is hidden from us", snapshot_of(vec![vite(1)])),
        (
            "adopted by the user's systemd",
            snapshot_of(vec![
                init(),
                process(3, 1, &["/usr/lib/systemd/systemd", "--user"]).cwd("/"),
                vite(3),
            ]),
        ),
        (
            "adopted by launchd",
            snapshot_of(vec![process(1, 0, &["/sbin/launchd"]).cwd("/").age(9 * DAY), vite(1)]),
        ),
        (
            "adopted by a container's first process",
            snapshot_of(vec![process(1, 0, &["/process_api"]).cwd("/").age(9 * DAY), vite(1)]),
        ),
        (
            "the agent's shell stayed behind",
            snapshot_of(vec![init(), process(5, 1, &["sh", "-c", "vite"]), vite(5)]),
        ),
        (
            "the agent's shell, started as a login shell",
            snapshot_of(vec![init(), process(5, 1, &["/bin/zsh", "-lc", "vite"]), vite(5)]),
        ),
        (
            "a shell whose terminal is gone",
            snapshot_of(vec![init(), process(5, 1, &["-zsh"]), vite(5)]),
        ),
        (
            "npm runs in a folder outside any project",
            snapshot_of(vec![
                init(),
                process(5, 1, &["npm --prefix app run dev"]).cwd("/home/me"),
                process(6, 5, &["sh", "-c", "vite"]),
                vite(6),
            ]),
        ),
        ("Windows keeps the pid of the parent", windows(vec![vite(4000)])),
        (
            "the parent's pid belongs to a newer program",
            windows(vec![process(5, 3, &["claude.exe"]).age(DAY), vite(5)]),
        ),
        (
            "cmd stayed behind on Windows",
            windows(vec![process(5, 4000, &["cmd.exe", "/d", "/s", "/c", "vite"]), vite(5)]),
        ),
    ];
    for (case, snapshot) in cases {
        let row = only(rows_of(&snapshot));
        assert_eq!(row.pid, 9, "{case}");
        assert_eq!(
            (row.status, row.reason.as_str(), row.started_by),
            (Status::ProbablyDone, "What started it has closed, running 3 days", None),
            "{case}"
        );
    }
}

#[test]
fn doubt_is_never_probably_done() {
    let vite = |parent| process(9, parent, VITE);
    let unsure = "Could not tell what started it";
    let cases: Vec<(&str, Snapshot, &str)> = vec![
        ("no parent given", snapshot_of(vec![vite(1).with(|p| p.parent_pid = None)]), unsure),
        ("its own parent", snapshot_of(vec![vite(9)]), unsure),
        ("a parent we cannot see", snapshot_of(vec![init(), vite(77)]), unsure),
        (
            "a loop",
            snapshot_of(vec![
                process(5, 6, &["sh", "-c", "x"]),
                process(6, 5, &["sh", "x"]),
                vite(5),
            ]),
            unsure,
        ),
        (
            "Windows would not say when the parent started",
            windows(vec![process(5, 3, &["claude.exe"]).with(|p| p.started_at = None), vite(5)]),
            unsure,
        ),
        (
            "a script opened from Windows Explorer",
            windows(vec![
                process(3, 2, &[r"C:\Windows\explorer.exe"]).cwd(r"C:\"),
                process(5, 3, &["cmd.exe", "/c", r"C:\code\app\dev.bat"]),
                vite(5),
            ]),
            unsure,
        ),
        (
            "a Windows console whose opener has exited",
            windows(vec![process(5, 4000, &["pwsh.exe"]), vite(5)]),
            unsure,
        ),
        (
            "a login on the Linux console",
            snapshot_of(vec![
                init(),
                process(4, 1, &["login", "--", "me"]).cwd("/"),
                process(5, 4, &["-bash"]),
                vite(5),
            ]),
            unsure,
        ),
        (
            "a container started with a shell",
            snapshot_of(vec![process(1, 0, &["bash"]).cwd("/").age(9 * DAY), vite(1)]),
            unsure,
        ),
        (
            "its start time is unreadable",
            snapshot_of(vec![init(), vite(1).with(|p| p.started_at = None)]),
            "Could not read when it started",
        ),
        (
            "its sockets are unreadable",
            snapshot_of(vec![init(), vite(1).with(|p| p.sockets_known = false)]),
            "What started it has closed, but its connections could not be read",
        ),
        (
            "a child's sockets are unreadable",
            snapshot_of(vec![
                init(),
                vite(1),
                process(10, 9, &["esbuild"]).with(|p| p.sockets_known = false),
            ]),
            "What started it has closed, but its connections could not be read",
        ),
        (
            "its folder is gone but its sockets are unreadable",
            snapshot_of(vec![
                init(),
                vite(1).with(|p| (p.cwd_missing, p.sockets_known) = (true, false)),
            ]),
            "What started it has closed, but its connections could not be read",
        ),
        (
            "started a moment ago",
            snapshot_of(vec![init(), vite(1).age(2 * HOUR)]),
            "What started it has closed, but it has only run for 2 hours",
        ),
        (
            "a systemd service",
            snapshot_of(vec![init(), vite(1).with(|p| p.service = Some(true))]),
            "Runs as a service",
        ),
        (
            "its environment is hidden, as Apple's own programs do",
            snapshot_of(vec![init(), vite(1).with(|p| p.service = None)]),
            "Could not tell whether it runs as a service",
        ),
    ];
    for (case, snapshot, reason) in cases {
        let row = only(rows_of(&snapshot));
        assert_eq!((row.status, row.reason.as_str()), (Status::Unknown, reason), "{case}");
        assert_eq!(row.started_by, None, "{case}");
    }
}

#[test]
fn supervised_processes_are_not_leftovers() {
    let row = one(vec![
        init(),
        process(5, 1, &["PM2 v5.3.0: God Daemon (/home/me/.pm2)"]).cwd("/home/me"),
        process(9, 5, &["node", "/code/app/server.js"]).port(3000, 0),
    ]);
    check(&row, Status::Unknown, "Runs in the background under pm2", Some("pm2"));

    let row = one(vec![
        init(),
        process(5, 1, &["/usr/bin/containerd-shim-runc-v2", "-id", "x"]).cwd("/run"),
        process(9, 5, &["node", "server.js"]),
    ]);
    check(&row, Status::Unknown, "Runs in the background under a container", Some("a container"));
}

#[test]
fn programs_that_detach_themselves_may_still_be_needed() {
    let gradle = "org.gradle.launcher.daemon.bootstrap.GradleDaemon";
    for args in [
        &["/opt/homebrew/opt/postgresql@17/bin/postgres", "-D", "data"][..],
        &["redis-server *:6379"],
        &["limactl", "hostagent", "--pidfile", "x", "colima"],
        &["com.docker.backend", "services"],
        &["ssh", "-fNL", "5432:db:5432", "me@host"],
        &["node", "/code/app/node_modules/nx/src/daemon/server/start.js"],
        &["dotnet", "/usr/local/share/dotnet/sdk/9.0.1/MSBuild.dll", "/nologo", "/nodemode:1"],
        &["java", "-cp", "x", gradle, "8"],
    ] {
        let row = one(vec![init(), process(9, 1, args).port(5432, 0)]);
        let reason = "Often kept running on purpose, so it may still be needed";
        check(&row, Status::Unknown, reason, None);
    }

    // The Gradle daemon runs the app for a client that may still be there.
    let row = one(vec![
        init(),
        process(5, 1, &["java", "-cp", "x", gradle, "8"]).cwd("/home/me/.gradle/daemon/8"),
        process(9, 5, &["java", "-jar", "app.jar"]).port(8080, 0),
    ]);
    let reason = "Runs in the background under gradle daemon";
    check(&row, Status::Unknown, reason, Some("gradle daemon"));

    // One that npm started is part of npm.
    let row = one(vec![
        init(),
        process(8, 1, &["npm run dev"]),
        process(9, 8, &["postgres", "-D", "data"]).port(5432, 0),
    ]);
    check(&row, Status::ProbablyDone, "What started it has closed, running 3 days", None);
}

#[test]
fn a_connection_means_in_use() {
    let row = |ports: &[(u16, u32)], counts| {
        let vite = ports.iter().fold(process(9, 1, VITE), |vite, (port, n)| vite.port(*port, *n));
        only(rows_of(&Snapshot { counts_connections: counts, ..snapshot_of(vec![init(), vite]) }))
    };
    check(&row(&[(5173, 2)], true), Status::InUse, "2 connections to port 5173", None);
    check(&row(&[(80, 0), (81, 1)], true), Status::InUse, "1 connection to port 81", None);
    check(&row(&[(5173, 1)], false), Status::InUse, "Something is connected to port 5173", None);

    // Also through a child, and on an old process in a deleted folder.
    let row = one(vec![
        init(),
        process(8, 1, &["npm run dev"]).with(|p| p.cwd_missing = true),
        process(9, 8, VITE).port(5173, 1),
    ]);
    check(&row, Status::InUse, "1 connection to port 5173", None);
}

#[test]
fn a_deleted_folder_needs_no_age() {
    let gone = |parent| process(9, parent, VITE).age(HOUR).with(|p| p.cwd_missing = true);
    let row = one(vec![init(), gone(1)]);
    assert!(row.folder_missing);
    check(&row, Status::ProbablyDone, "Its folder was deleted", None);

    let row = one(vec![init(), process(5, 1, &["claude"]), gone(5)]);
    check(&row, Status::InUse, "Claude Code is still open", Some("Claude Code"));
}

#[test]
fn an_agents_mark_outlives_it() {
    let vite = || process(9, 1, VITE).mark(Agent::ClaudeCode);
    let row = one(vec![init(), vite()]);
    assert_eq!(row.agent, Agent::ClaudeCode);
    let closed = "Claude Code that started it has closed, running 3 days";
    check(&row, Status::ProbablyDone, closed, None);

    // The agent runs on, only its shell has exited.
    let agent = || process(5, 1, &["claude"]).age(4 * DAY);
    let maybe = "Started by Claude Code, which may still be using it";
    check(&one(vec![init(), agent(), vite()]), Status::Unknown, maybe, None);
    let nested = agent().cwd(FIX);
    check(&one(vec![init(), nested, vite()]), Status::Unknown, maybe, None);
    let hidden = agent().with(|p| p.cwd = None);
    check(&one(vec![init(), hidden, vite()]), Status::Unknown, maybe, None);

    // A later one cannot have started it.
    let row = one(vec![init(), agent().age(DAY), vite()]);
    check(&row, Status::ProbablyDone, closed, None);

    // One at work elsewhere might have, so nothing is claimed about it.
    let row = one(vec![init(), agent().cwd("/code/other"), vite()]);
    let neutral = "What started it has closed, running 3 days";
    check(&row, Status::ProbablyDone, neutral, None);
}

#[test]
fn the_folder_tells_the_agent_but_not_who_started_it() {
    let row = one(vec![init(), process(9, 1, VITE).cwd("/code/app/.claude/worktrees/fix/web")]);
    assert_eq!(row.agent, Agent::ClaudeCode);
    assert_eq!(row.worktree_path.as_deref(), Some(Path::new(FIX)));
    check(&row, Status::ProbablyDone, "What started it has closed, running 3 days", None);
}

// What is listed

#[test]
fn leaves_out_what_is_not_work() {
    let rows = rows_of(&snapshot_of(vec![
        init(),
        process(2, 1, &["/usr/bin/tmux"]),
        process(3, 2, &["-zsh"]),
        process(4, 3, &["claude"]).port(4000, 0),
        process(5, 3, &["node", "/x/node_modules/@anthropic-ai/claude-code/cli.js"]),
        process(6, 3, &["/usr/share/code/code", "."]).port(4001, 0),
        process(7, 6, &["cargo", "check"]),
        process(8, 6, &["node", "/home/me/.vscode/extensions/x/server.js", "--stdio"]),
        process(9, 3, &["git", "log"]),
        process(10, 3, &["nvim", "src/main.rs"]),
        process(11, 10, &["rust-analyzer"]),
        process(12, 3, &["node", "/x/node_modules/typescript-language-server/lib/cli.mjs"]),
        process(15, 1, &["/opt/google/chrome/chrome", "http://localhost:3000"]),
        process(16, 1, &["/opt/google/chrome/chrome_crashpad_handler", "--monitor-self"]),
        process(13, 1, &["node", "server.js"]).cwd("/elsewhere"),
        process(14, 1, &["node", "server.js"]).with(|p| p.cwd = None),
    ]));
    assert!(rows.is_empty(), "{rows:#?}");
}

#[test]
fn a_controlled_browser_is_one_row() {
    let chromium = "/x/chrome-mac/Chromium.app/Contents/MacOS/Chromium";
    let row = one(vec![
        init(),
        process(5, 1, &[chromium, "--headless", "--remote-debugging-port=0"]),
        process(6, 5, &[chromium, "--type=renderer"]).cwd("/"),
        process(7, 1, &["/x/chrome_crashpad_handler"]),
    ]);
    assert_eq!((row.pid, row.name.as_str(), row.children.len()), (5, "Chromium", 1));
    assert_eq!(row.status, Status::ProbablyDone);
}

#[test]
fn a_port_makes_almost_anything_worth_listing() {
    let rows = rows_of(&snapshot_of(vec![
        init(),
        process(3, 1, &["bash", "serve.sh"]).port(8000, 0),
        process(6, 1, &["/usr/share/code/code", "."]),
        process(7, 6, &["node", "server.js"]).port(3000, 0),
    ]));
    let found: Vec<_> = rows.iter().map(|row| (row.pid, row.name.as_str())).collect();
    assert_eq!(found, [(3, "bash"), (7, "node server.js")]);
}

#[test]
fn leaves_out_the_scanner_and_passing_commands() {
    let mut snapshot = snapshot_of(vec![
        init(),
        process(5, 1, &["npm run tauri dev"]),
        process(6, 5, VITE),
        process(7, 1, &["cargo", "build"]).age(500),
        process(8, 1, &["python3", "-m", "http.server"]).age(500).port(8000, 0),
    ]);
    snapshot.scanner_ancestors = vec![5, 1];
    let pids: Vec<u32> = rows_of(&snapshot).iter().map(|row| row.pid).collect();
    assert_eq!(pids, [6, 8]);
}

#[test]
fn agents_editors_and_folders_end_a_row() {
    // npm starts Claude Code, which starts a server of its own.
    let rows = rows_of(&snapshot_of(vec![
        init(),
        process(5, 1, &["npm run agent"]),
        process(6, 5, &["claude"]),
        process(7, 6, &["zsh", "-c", "vite"]),
        process(8, 7, VITE),
        // Same parent, but in the worktree.
        process(9, 5, &["node", "server.js"]).cwd(FIX),
        // In no project at all, so it stays with its parent.
        process(10, 9, &["postgres"]).cwd("/var/lib").port(5432, 0),
    ]));
    let mut found: Vec<_> = rows.iter().map(|row| (row.pid, row.children.len())).collect();
    found.sort();
    assert_eq!(found, [(5, 0), (8, 0), (9, 1)]);
}

#[test]
fn one_row_per_port_in_a_group() {
    let row = one(vec![
        init(),
        process(5, 1, &["next-server (v15.1.0)"]).port(3000, 1),
        process(6, 5, &["node", "worker.js"])
            .port(3000, 2)
            .with(|p| p.ports[0].exposed = true)
            .port(80, 0),
    ]);
    assert_eq!(row.ports.len(), 2);
    assert_eq!(row.ports[1], Port { port: 3000, pid: 5, exposed: true, connections: 2 });
}

#[test]
fn the_innermost_checkout_wins() {
    let places = [
        Place {
            project: "/code/app/vendor/lib".into(),
            worktrees: vec!["/trees/app-1/lib".into()],
        },
        Place {
            project: APP.into(),
            worktrees: vec![
                FIX.into(),
                "/trees/app-1".into(),
                "/code/app/.claude/worktrees".into(),
            ],
        },
    ];
    let at = |cwd: &str| {
        checkouts(&places).innermost(Path::new(cwd)).map(|found| (found.place, found.worktree))
    };
    assert_eq!(at("/code/app/web"), Some((1, None)));
    assert_eq!(at("/code/app/.claude/worktrees/fix/web"), Some((1, Some(0))));
    assert_eq!(at("/code/app/vendor/lib"), Some((0, None)));
    assert_eq!(at("/trees/app-1/lib/src"), Some((0, Some(0))));
    assert_eq!(at("/trees/app-1/web"), Some((1, Some(1))));
    assert_eq!(at("/code/apple"), None);

    // Of two that are the same folder, the first counts.
    let places = [&places[..], &places[..]].concat();
    let found = checkouts(&places).innermost(Path::new("/code/app/web")).copied().unwrap();
    assert_eq!((found.place, found.worktree, found.depth), (1, None, 3));
}

#[test]
fn leftovers_come_first_then_the_oldest() {
    let rows = rows_of(&snapshot_of(vec![
        init(),
        process(2, 1, &["/usr/bin/tmux"]).age(8 * DAY),
        process(3, 2, &["node", "a.js"]).age(7 * DAY),
        process(4, 1, &["node", "b.js"]).age(2 * DAY),
        process(5, 1, &["node", "c.js"]).age(5 * DAY),
        process(6, 1, &["node", "d.js"]).age(HOUR),
    ]));
    assert_eq!(rows.iter().map(|row| row.pid).collect::<Vec<_>>(), [5, 4, 6, 3]);
}

// Words

#[test]
fn durations_read_well() {
    const MINUTE: i64 = HOUR / 60;
    for (ms, text) in [
        (MINUTE - 1, "less than a minute"),
        (MINUTE, "1 minute"),
        (59 * MINUTE, "59 minutes"),
        (HOUR, "1 hour"),
        (47 * HOUR, "47 hours"),
        (2 * DAY, "2 days"),
    ] {
        assert_eq!(duration(ms), text);
    }
}

#[test]
fn names() {
    for (args, expected) in [
        (&["node", "/a/node_modules/.bin/vite"][..], "vite"),
        (&["node", "/a/node_modules/vite/bin/vite.js", "dev"], "vite"),
        (&["node", "/a/node_modules/vite/bin/vite.js", "preview"], "vite preview"),
        (&["node", "/a/node_modules/next/dist/bin/next", "dev", "-p", "3001"], "next dev"),
        (
            &[r"C:\Program Files\nodejs\node.exe", r"C:\a\node_modules\next\dist\bin\next", "dev"],
            "next dev",
        ),
        (&["next-server (v15.1.0)"], "next-server"),
        (&["npm run dev"], "npm run dev"),
        (&["npx", "vite", "--port", "80"], "npx vite"),
        (&["next", "--turbo", "dev"], "next"),
        (
            &["node", "/usr/lib/node_modules/npm/bin/npm-cli.js", "run", "dev", "--", "--host"],
            "npm run dev",
        ),
        (&["node", "/usr/lib/node_modules/npm/bin/npx-cli.js", "-y", "serve"], "npx serve"),
        (&["node", "/usr/local/bin/pnpm", "--filter", "web", "dev"], "pnpm dev"),
        (&["node", "/a/node_modules/@playwright/mcp/cli.js"], "@playwright/mcp"),
        (&["node", "/a/node_modules/@angular/cli/bin/ng.js", "serve"], "ng serve"),
        (&["node", "--inspect", "-r", "dotenv/config", "src/server.js"], "node server.js"),
        (&["node", "-e", "setInterval(() => {}, 1000)"], "node"),
        (&["bun", "run", "dev"], "bun run dev"),
        (&["bun", "--hot", "src/index.ts"], "bun index.ts"),
        (&["deno", "task", "dev"], "deno task dev"),
        (
            &["/a/.venv/bin/python3.12", "manage.py", "runserver", "8001"],
            "python manage.py runserver",
        ),
        (&["python3", "/a/.venv/bin/uvicorn", "app:app", "--reload"], "uvicorn"),
        (&["python3", "/a/.venv/bin/flask", "run"], "flask run"),
        (&["python", "-m", "http.server", "8000"], "python -m http.server"),
        (&["python", "-c", "from multiprocessing import x"], "python"),
        (&["ruby", "bin/rails", "server"], "rails server"),
        (&["php", "artisan", "serve"], "php artisan serve"),
        (&["dotnet", "watch", "run"], "dotnet watch"),
        (&["dotnet", "run", "--project", "Api"], "dotnet run"),
        (&["dotnet", "/usr/share/dotnet/sdk/9.0/DotnetTools/dotnet-watch.dll"], "dotnet watch"),
        (&["dotnet", "exec", "bin/Debug/net9.0/Api.dll"], "dotnet Api.dll"),
        (&["cargo", "run", "--bin", "api"], "cargo run"),
        (&["go", "run", "./cmd/api"], "go run ./cmd/api"),
        (&["docker", "compose", "up"], "docker compose up"),
        (&["/code/app/target/debug/api", "--port", "80"], "api"),
        (&["java", "-Xmx2g", "-jar", "build/libs/app.jar"], "java app.jar"),
        (&["java", "-Xmx2g", "com.example.Main"], "java Main"),
        (&["java", "-version"], "java"),
        (&["php", "-S", "localhost:8000"], "php -S"),
        (&["python", r"C:\venv\Scripts\uvicorn.exe", "app:app"], "uvicorn"),
        (&["python", "worker.py"], "python worker.py"),
        (
            &["java", "-cp", "x", "org.gradle.launcher.daemon.bootstrap.GradleDaemon", "8"],
            "gradle daemon",
        ),
    ] {
        assert_eq!(name::display_name(&process(2, 1, args)), expected, "{args:?}");
    }
    let nameless = RawProcess { name: "kworker".into(), ..RawProcess::default() };
    assert_eq!(name::display_name(&nameless), "kworker");
    assert_eq!(name::command(&nameless), "kworker");
    assert_eq!(name::command(&nameless.exe("/usr/bin/kworker")), "/usr/bin/kworker");
}

#[test]
fn commands_hide_secrets() {
    for (args, expected) in [
        (&["vite", "--port", "5173"][..], "vite --port 5173"),
        (&["sh", "-c", "vite --host"], r#"sh -c "vite --host""#),
        (&["sh", "-c", r#"echo "a b""#], r#"sh -c 'echo "a b"'"#),
        (&["x", "--api-key", "abc", "--port", "1"], "x --api-key *** --port 1"),
        (&["x", "--token=abc", "y"], "x --token=*** y"),
        (&["x", "--token", "--port", "1"], "x --token --port 1"),
        (&["env", "DB_PASSWORD=a b; c", "x"], "env DB_PASSWORD=*** x"),
        (
            &["sh", "-c", "STRIPE_SECRET='a b' PORT=1 vite"],
            r#"sh -c "STRIPE_SECRET='***' PORT=1 vite""#,
        ),
        (&["sh", "-c", "x --password hunter2 && y"], r#"sh -c "x --password *** && y""#),
        (&["psql", "postgres://me:pw@db:5432/app"], "psql postgres://***@db:5432/app"),
        (
            &["x", "http://localhost:3000/?token=abc&page=2"],
            "x http://localhost:3000/?token=***&page=2",
        ),
        (&["curl", "-H", "Authorization: Bearer abc"], r#"curl -H "Authorization: Bearer ***""#),
        (&["x", r#"{"apiKey":"abc","port":1}"#], r#"x {"apiKey":"***","port":1}"#),
        (&["x", "ghp_0123456789abcdefghij"], "x ***"),
        (
            &["api", "Server=h;User=sa;Password=a b;Encrypt=true"],
            "api Server=h;User=sa;Password=***;Encrypt=true",
        ),
        (&["api", "Server=h;Pwd=abc;"], "api Server=h;Pwd=***;"),
        (&["env", "PWD=/code/app", r"PWD=C:\code"], r"env PWD=/code/app PWD=C:\code"),
        (&["curl", "-H", "Authorization: ApiKey a b"], r#"curl -H "Authorization: ***""#),
        (&["curl", "-H", "X-Api-Key:abc"], "curl -H X-Api-Key:***"),
        (&["curl", "-H", "Cookie: a=b; c=d"], r#"curl -H "Cookie: ***""#),
        (
            &["sh", "-c", "curl -H 'Authorization: Digest a b' localhost"],
            r#"sh -c "curl -H 'Authorization: ***' localhost""#,
        ),
        (&["curl", "https://x.net/a?sv=1&sig=abc"], "curl https://x.net/a?sv=1&sig=***"),
        // Short options that only some programs use for a password.
        (&["mysql", "-uroot", "-pabc", "app"], "mysql -uroot -p*** app"),
        (&["mysql", "-p", "app"], "mysql -p app"),
        (&["mongosh", "-u", "me", "-p", "abc"], "mongosh -u me -p ***"),
        (&["redis-cli", "-a", "abc", "ping"], "redis-cli -a *** ping"),
        (&["/opt/bin/sqlcmd", "-S", "h", "-P", "abc"], "/opt/bin/sqlcmd -S h -P ***"),
        (&["sshpass", "-pabc", "ssh", "h"], "sshpass -p*** ssh h"),
        (&["curl", "-u", "me:abc", "localhost"], "curl -u *** localhost"),
        (&["docker", "login", "-u", "me", "-p", "abc"], "docker login -u me -p ***"),
        (
            &["sh", "-c", "sleep 5 && mysql -p'a b' app; psql -p 5432"],
            r#"sh -c "sleep 5 && mysql -p'***' app; psql -p 5432""#,
        ),
        (&["psql", "-p", "5432"], "psql -p 5432"),
        (&["docker", "run", "-p", "80:80", "mysql"], "docker run -p 80:80 mysql"),
        (&["next", "dev", "-p", "3001"], "next dev -p 3001"),
        // Nothing secret about these.
        (&["x", "--no-auth", "server.js"], "x --no-auth server.js"),
        (&["x", "--max-tokens", "4096", "--tokenizer", "a"], "x --max-tokens 4096 --tokenizer a"),
        (&["uvicorn", "--ssl-keyfile", "k.pem"], "uvicorn --ssl-keyfile k.pem"),
        (&["npm run token:refresh"], "npm run token:refresh"),
        (&["node", "/código/ñ.js", "NODE_ENV=dev"], "node /código/ñ.js NODE_ENV=dev"),
    ] {
        assert_eq!(name::command(&process(2, 1, args)), expected, "{args:?}");
    }
}

#[test]
fn recognises_programs() {
    use kind::{Kind, classify};
    let kind = |exe: &str, args: &[&str]| {
        let process = process(2, 1, args);
        classify(&if exe.is_empty() { process } else { process.exe(exe) })
    };
    let claude = Kind::Agent(Agent::ClaudeCode);
    let codex = Kind::Agent(Agent::Codex);
    let cursor = Kind::Agent(Agent::Cursor);
    for (exe, args, expected) in [
        ("/home/me/.local/share/claude/versions/2.1.0", &["claude", "--continue"][..], &claude),
        (r"C:\Users\me\.local\bin\claude.exe", &["claude"], &claude),
        ("/usr/bin/node", &["claude"], &claude),
        ("", &["npm exec @anthropic-ai/claude-code"], &claude),
        ("", &["npm", "install", "@anthropic-ai/claude-code"], &Kind::Runner),
        (
            "/home/me/.vscode/extensions/anthropic.claude-code-2.1.0/resources/native-binary/claude",
            &["claude"],
            &claude,
        ),
        (
            "/Applications/Claude.app/Contents/MacOS/Claude",
            &["Claude"],
            &Kind::Editor("Claude".into()),
        ),
        ("/x/vendor/x86_64-unknown-linux-musl/codex/codex", &["codex"], &codex),
        ("/usr/bin/node", &["node", "/home/me/.local/bin/codex"], &codex),
        ("/Applications/Cursor.app/Contents/MacOS/Cursor", &["Cursor"], &cursor),
        (
            "/home/me/.vscode-server/cli/servers/x/server/node",
            &["node", "server-main.js"],
            &Kind::Editor("VS Code".into()),
        ),
        (r"C:\Users\me\AppData\Local\Programs\cursor\Cursor.exe", &["Cursor.exe"], &cursor),
        ("/home/me/.local/share/cursor-agent/versions/1/node", &["node", "index.js"], &cursor),
        ("/home/me/.cursor/extensions/x/server", &["server"], &Kind::Tool),
        ("/code/app/target/debug/zed", &["target/debug/zed"], &Kind::Other),
        ("/code/cursor/bin/api", &["api"], &Kind::Other),
        ("/Users/me/Programs/cursor/api", &["api"], &Kind::Other),
        ("/code/codex/target/debug/codex", &["target/debug/codex"], &Kind::Other),
        ("/code/cursor/bin/Debug/net9.0/cursor", &["cursor"], &Kind::Other),
        ("target/debug/code", &["target/debug/code"], &Kind::Other),
        ("/usr/bin/tail", &["tail", "-f", "/code/claude/codex.log"], &Kind::Other),
        ("/usr/bin/python3", &["python3", "claude.py"], &Kind::Runner),
        ("/opt/homebrew/bin/node", &["node", "/code/cursor/server.js", "codex"], &Kind::Runner),
        ("", &["npm", "run", "claude"], &Kind::Runner),
        (
            "/Applications/Warp.app/Contents/MacOS/stable",
            &["stable"],
            &Kind::Terminal("Warp".into()),
        ),
        (
            "/usr/bin/bash",
            &["bash", "--init-file", "/x/shellIntegration-bash.sh"],
            &Kind::Shell("bash".into()),
        ),
        ("/usr/bin/bash", &["bash", "dev.sh"], &Kind::ShellCommand),
        ("/bin/busybox", &["sh", "-c", "vite"], &Kind::ShellCommand),
        ("", &["cmd.exe", "/k", "dev.bat"], &Kind::Shell("Command Prompt".into())),
        ("", &["pwsh", "-NoProfile", "-Command", "npm start"], &Kind::ShellCommand),
        ("", &["powershell", "-NoLogo"], &Kind::Shell("PowerShell".into())),
        ("/usr/bin/tmux", &["tmux: server"], &Kind::Terminal("tmux".into())),
        ("", &["codex-x86_64-unknown-linux-musl"], &codex),
        ("", &["codex-tools"], &Kind::Other),
        (
            "/usr/bin/node",
            &["node", "/usr/lib/node_modules/@google/gemini-cli/dist/index.js"],
            &Kind::Editor("Gemini CLI".into()),
        ),
        ("", &["iTermServer-3.5.0"], &Kind::Terminal("iTerm".into())),
        ("/usr/bin/fish", &["fish", "--command=vite"], &Kind::ShellCommand),
        ("/usr/bin/bash", &["bash", "+x"], &Kind::Shell("bash".into())),
        ("/usr/bin/tini", &["tini", "--", "api"], &Kind::Supervisor("a container".into())),
        ("/usr/sbin/cron", &["cron", "-f"], &Kind::Supervisor("cron".into())),
        ("", &["services.exe"], &Kind::Supervisor("Windows Services".into())),
        ("", &["Relay(12)"], &Kind::Terminal("WSL".into())),
    ] {
        assert_eq!(kind(exe, args), *expected, "{exe} {args:?}");
    }
}

// The real thing

/// Not a test of its own: `starts_and_finds_a_real_server` runs it in a
/// second process, and stops it.
#[test]
fn helper_server() {
    if std::env::var_os("LEFTOVERS_TEST_SERVER").is_none() {
        return;
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    println!("\nport={}", listener.local_addr().unwrap().port());
    std::thread::spawn(move || {
        let _connection = listener.accept();
        println!("\nconnected");
        std::thread::park();
    });
    // Ends when the test does, however that happens.
    let _ = std::io::stdin().read_line(&mut String::new());
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn starts_and_finds_a_real_server() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("app");
    std::fs::create_dir(&folder).unwrap();
    let expected_cwd = paths::normalize(&folder);
    let before = std::time::SystemTime::now();

    let mut server = Server(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "processes::tests::helper_server", "--nocapture"])
            .env("LEFTOVERS_TEST_SERVER", "1")
            .env("CLAUDECODE", "1")
            .env_remove("CODEX_SANDBOX")
            .env_remove("CODEX_SANDBOX_NETWORK_DISABLED")
            .env_remove("CODEX_THREAD_ID")
            .env_remove("CURSOR_AGENT")
            .current_dir(&folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let pid = server.0.id();
    let mut output = BufReader::new(server.0.stdout.take().unwrap()).lines().map_while(Result::ok);
    let port: u16 = output
        .find_map(|line| line.strip_prefix("port=")?.parse().ok())
        .expect("the server prints its port");

    let find = |snapshot: &Snapshot| {
        snapshot
            .processes
            .iter()
            .find(|process| process.pid == pid)
            .cloned()
            .expect("it is running")
    };
    let snapshot_before = snapshot();
    let found = find(&snapshot_before);
    assert_eq!(found.cwd.as_ref(), Some(&expected_cwd));
    assert!(!found.cwd_missing);
    assert!(found.sockets_known);
    assert!(found.service.is_some());
    assert_eq!(found.parent_pid, Some(std::process::id()));
    assert_eq!(found.agent_mark, Some(Agent::ClaudeCode));
    assert!(found.args.iter().any(|arg| arg == "processes::tests::helper_server"));
    assert!(found.memory_bytes > 0);
    assert_eq!(found.ports, [Port { port, pid, exposed: false, connections: 0 }]);
    let before = before.duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let drift = (found.started_at.unwrap() - before).abs();
    assert!(drift < 60_000, "started {drift} ms away from now");
    assert!(snapshot_before.processes.iter().all(|other| other.pid != std::process::id()));

    let _client = TcpStream::connect(("127.0.0.1", port)).unwrap();
    assert!(output.any(|line| line == "connected"));
    let connected = find(&snapshot());
    assert_eq!(connected.ports[0].connections, 1);

    // Windows does not let go of a folder that is in use.
    if cfg!(unix) {
        std::fs::remove_dir(&folder).unwrap();
        let left = find(&snapshot());
        // macOS may refuse to name a deleted folder; then nothing is claimed.
        if !cfg!(target_os = "macos") || left.cwd.is_some() {
            assert!(left.cwd_missing);
            assert_eq!(left.cwd, Some(expected_cwd));
        }
    }
}
