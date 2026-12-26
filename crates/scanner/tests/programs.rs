//! Asks stand-ins for Docker and GitHub's `gh`, and gives them commands. The
//! real ones are never reached: the stand-ins come first on the search path.

mod stub;

use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard, PoisonError, atomic::AtomicBool},
    time::Duration,
};

use leftovers::{
    Context, Early, Options, WAITING_FOR_DOCKER, WAITING_FOR_GITHUB,
    cleanup::{Target, plan, run},
    disk, docker,
    github::{self, Connection},
    model::{Limits, Report, SCHEMA_VERSION, Status},
    processes::Snapshot,
    scan_showing,
    worktrees::scan_repo,
};
use serde_json::json;
use tempfile::TempDir;

/// One test at a time, since all of them share the environment.
struct Stubs {
    dir: TempDir,
    _turn: MutexGuard<'static, ()>,
}

impl Stubs {
    fn new() -> Self {
        static TURN: Mutex<()> = Mutex::new(());
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = tempfile::tempdir().unwrap();
        let bin = stub::programs(dir.path(), &["docker", "gh", "systemctl"]);
        let stubs = Self { dir, _turn: turn };
        fs::create_dir(stubs.answers()).unwrap();
        let socket = stubs.dir.path().join("docker.sock");
        fs::write(&socket, "").unwrap();
        set("PATH", Some(stub::path_with(&bin).to_str().unwrap()));
        set("STUB_ANSWERS", stubs.answers().to_str());
        set("DOCKER_HOST", Some(&stub::docker_host(stubs.dir.path())));
        for name in ["DOCKER_CONTEXT", "CONTAINER_HOST", "CONTAINER_CONNECTION"] {
            set(name, None);
        }
        set("GIT_CONFIG_GLOBAL", Some("/dev/null"));
        set("GIT_CONFIG_NOSYSTEM", Some("1"));
        stubs
    }

    fn answers(&self) -> PathBuf {
        self.dir.path().join("answers")
    }

    fn answer(&self, question: &str, answer: &str) {
        fs::write(self.answers().join(question), answer).unwrap();
    }

    fn forget(&self, question: &str) {
        fs::remove_file(self.answers().join(question)).unwrap();
    }

    /// What was asked since the last time.
    fn asked(&self) -> String {
        let file = self.answers().join("asked");
        let asked = fs::read_to_string(&file).unwrap_or_default();
        let _ = fs::remove_file(file);
        asked
    }

    /// Docker with a stopped container and a volume that nothing uses.
    fn with_leftovers() -> Self {
        let stubs = Self::new();
        stubs.answer("ps", &format!("{}\n", id()));
        stubs.answer("volume-ls", "data\n");
        let container = json!([{
            "Id": id(),
            "Name": "/db",
            "Mounts": [],
            "State": { "Status": "exited", "FinishedAt": "2025-02-18T17:43:40Z" },
            "Config": { "Image": "postgres:16" }
        }]);
        stubs.answer("container-inspect", &container.to_string());
        stubs.answer("volume-inspect", r#"[{ "Name": "data" }]"#);
        stubs
    }
}

/// `None` removes it.
fn set(name: &str, value: Option<&str>) {
    // SAFETY: only one test runs at a time, and the environment is only read
    // through std.
    unsafe {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
}

fn id() -> String {
    "ab".repeat(32)
}

fn context(github: bool) -> Context {
    Context { now: 1_790_000_000_000, limits: Limits::default(), github }
}

fn look() -> docker::Found {
    docker::assign(docker::snapshot(), &[], &context(false))
}

/// Nothing is shown, for this reason.
#[track_caller]
fn assert_empty(why: &[&str]) {
    let found = look();
    assert!(found.other.is_empty());
    assert_eq!(found.warnings, why);
}

fn report() -> Report {
    Report {
        schema_version: SCHEMA_VERSION,
        scanned_at: 0,
        duration_ms: 0,
        limits: Limits::default(),
        projects: Vec::new(),
        other: look().other,
        warnings: Vec::new(),
    }
}

#[test]
fn docker_gets_the_commands_that_were_shown() {
    let stubs = Stubs::with_leftovers();
    for (target, command) in [
        (Target::Container(id()), format!("rm {}", id())),
        (Target::Volume("data".into()), "volume rm data".into()),
    ] {
        stubs.asked();
        let plan = plan(&report(), &target).unwrap();
        assert_eq!(plan.steps[0].shown(), format!("docker {command}"));
        assert!(!stubs.asked().contains("rm "), "a plan only looks");

        let answer = command.splitn(3, ' ').take(2).collect::<Vec<_>>().join("-");
        stubs.answer(&answer, "");
        let mut finished = 0;
        run(&plan, |count| finished = count).unwrap();
        assert_eq!(finished, 1);
        let asked = stubs.asked();
        assert_eq!(asked.lines().last(), Some(command.as_str()));

        let failure = format!("{answer}.err");
        stubs.answer(&failure, "\nError: it is needed\n");
        assert_eq!(run(&plan, |_| ()).unwrap_err(), "docker says \"Error: it is needed\"");
        stubs.answer(&failure, "");
        assert_eq!(run(&plan, |_| ()).unwrap_err(), "docker failed without saying why");
    }
}

#[test]
fn nothing_goes_once_docker_stops_answering() {
    let stubs = Stubs::with_leftovers();
    let report = report();
    let container = plan(&report, &Target::Container(id())).unwrap();
    let volume = plan(&report, &Target::Volume("data".into())).unwrap();
    stubs.answer("ps.err", "permission denied");
    let why = "No permission to use Docker, so its containers and volumes are not shown.";
    assert_eq!(run(&container, |_| ()).unwrap_err(), why);
    stubs.forget("ps.err");
    stubs.answer("volume-inspect", "[]");
    stubs.answer("volume-inspect.err", "Error: No such volume: data");
    stubs.asked();
    assert_eq!(run(&volume, |_| ()).unwrap_err(), "Volume data is not there any more");
    let asked = stubs.asked();
    assert!(asked.contains("data") && !asked.contains("volume ls"), "only asks about it: {asked}");
    assert!(!asked.contains("volume rm"), "{asked}");
}

#[test]
fn says_why_docker_shows_nothing() {
    let stubs = Stubs::with_leftovers();
    let found = look();
    assert_eq!((found.other.containers.len(), found.other.volumes.len()), (1, 1));
    assert_eq!((found.warnings.len(), found.host), (0, Some(stub::docker_host(stubs.dir.path()))));

    stubs.answer("volume-inspect", "[]");
    let warnings = look().warnings;
    assert_eq!(warnings, ["Some Docker containers or volumes could not be read."]);

    stubs.answer("ps.err", "strange");
    assert_empty(&["Docker could not be read. It says \"strange\""]);
    stubs.forget("ps.err");

    set("DOCKER_HOST", None);
    stubs.answer("context-inspect", "");
    stubs.answer("context-inspect.err", "context \"x\" does not exist");
    assert_empty(&["Docker could not be read. It says \"context \"x\" does not exist\""]);

    // Something else that is called docker.
    stubs.answer("version.err", "");
    assert_empty(&[]);
}

#[test]
fn podman_can_stand_in_on_linux() {
    let stubs = Stubs::with_leftovers();
    set("DOCKER_HOST", None);
    stubs.answer("version", "podman version 5.4.0\n");
    let elsewhere =
        "Docker is set to use another machine, so its containers and volumes are not shown.";
    if !cfg!(target_os = "linux") {
        return assert_empty(&[elsewhere]);
    }
    stubs.asked();
    let found = look();
    assert_eq!((found.other.containers.len(), found.host), (1, None));
    let asked = stubs.asked();
    assert!(asked.lines().skip(1).all(|line| line.starts_with("--remote=false ")), "{asked}");
    set("CONTAINER_HOST", Some("ssh://me@server"));
    assert_empty(&[elsewhere]);
}

/// Asking would start it.
#[cfg(target_os = "linux")]
#[test]
fn a_docker_that_systemd_keeps_asleep_is_left_alone() {
    let stubs = Stubs::with_leftovers();
    set("DOCKER_HOST", Some("unix:///var/run/docker.sock"));
    stubs.answer("is-active-docker.service", "inactive\nactive\n");
    assert_empty(&[]);
    let asked = stubs.asked();
    assert!(!asked.contains("--host"), "{asked}");
}

#[test]
fn the_rest_is_shown_while_docker_takes_long() {
    let stubs = Stubs::with_leftovers();
    let homes = ["HOME", "USERPROFILE", "CODEX_HOME"].map(|name| (name, std::env::var(name).ok()));
    for (name, _) in &homes {
        set(name, stubs.dir.path().to_str());
    }
    // One is in a chosen folder, and only a container leads to the other.
    let [chosen, other] = ["chosen", "other"].map(|name| {
        let app = stubs.dir.path().join(name).join(format!("{name}-app"));
        fs::create_dir_all(&app).unwrap();
        git(&app, &["init", "-q", "-b", "main"]);
        git(&app, &["commit", "-q", "--allow-empty", "-m", "First"]);
        git(&app, &["worktree", "add", "-q", "--detach", "../tree"]);
        app
    });
    let container = |id: String, folder: &Path| {
        json!({
            "Id": id,
            "Name": "/db",
            "Mounts": [],
            "State": { "Status": "running" },
            "Config": {
                "Image": "postgres:16",
                "Labels": { "com.docker.compose.project.working_dir": folder }
            }
        })
    };
    let ids = ["ab".repeat(32), "cd".repeat(32)];
    stubs.answer("ps", &ids.join("\n"));
    let containers = json!([container(ids[0].clone(), &chosen), container(ids[1].clone(), &other)]);
    stubs.answer("container-inspect", &containers.to_string());
    let options = Options { roots: vec![chosen.parent().unwrap().into()], ..Options::default() };
    // By project: how many worktrees and containers.
    let found = |report: &Report| {
        let rows = |name: &str| {
            let project = report.projects.iter().find(|project| project.name == name)?;
            Some((project.worktrees.len(), project.docker.containers.len()))
        };
        (rows("chosen-app"), rows("other-app"))
    };

    let early = RefCell::new(Vec::new());
    let show = |now: Early| {
        if !now.found_all {
            // Never less than what is true: a container has its project.
            assert!(now.report.other.is_empty());
            return;
        }
        early.borrow_mut().push(now.report);
        let _ = fs::remove_file(stubs.answers().join("ps.wait"));
    };
    stubs.answer("ps.wait", "");
    let report = scan_showing(&options, &show);
    for (name, value) in &homes {
        set(name, value.as_deref());
    }

    let early = early.into_inner();
    assert_eq!(early.len(), 1);
    assert_eq!(found(&early[0]), (Some((1, 0)), None));
    let waiting = "Docker has not answered yet.".to_owned();
    assert!(early[0].warnings.contains(&waiting));
    assert_eq!(found(&report), (Some((1, 1)), Some((1, 1))));
    assert!(!report.warnings.contains(&waiting), "{:?}", report.warnings);
}

/// The only worktree is a merged pull request's, and changed just now.
#[test]
fn the_rest_is_shown_while_github_takes_long() {
    let stubs = Stubs::with_leftovers();
    let homes = ["HOME", "USERPROFILE", "CODEX_HOME"].map(|name| (name, std::env::var(name).ok()));
    for (name, _) in &homes {
        set(name, stubs.dir.path().to_str());
    }
    let app = stubs.dir.path().join("code").join("app");
    fs::create_dir_all(&app).unwrap();
    git(&app, &["init", "-q", "-b", "main"]);
    git(&app, &["commit", "-q", "--allow-empty", "-m", "First"]);
    git(&app, &["remote", "add", "origin", "https://github.com/me/app"]);
    git(&app, &["worktree", "add", "-q", "-b", "fix", "../tree"]);
    git(&app.with_file_name("tree"), &["commit", "-q", "--allow-empty", "-m", "Fix"]);
    let head = fs::read_to_string(app.join(".git/refs/heads/fix")).unwrap();
    stubs.answer("owner=me", &pull_request(12).replace(&"c".repeat(40), head.trim()));

    let options =
        Options { roots: vec![app.parent().unwrap().into()], github: true, ..Options::default() };
    // What each report says, the last one at the end. Every early one lets the
    // next of `waiting` answer.
    let scan = |waiting: &[&str]| {
        let mut said = Vec::new();
        let waits = |name: &str| stubs.answers().join(format!("{name}.wait"));
        for name in waiting {
            fs::write(waits(name), "").unwrap();
        }
        let early = RefCell::new(Vec::new());
        let report = scan_showing(&options, &|now| {
            if !now.found_all {
                return;
            }
            let mut early = early.borrow_mut();
            if let Some(name) = waiting.get(early.len()) {
                fs::remove_file(waits(name)).unwrap();
            }
            early.push(now.report);
        });
        for report in early.into_inner().into_iter().chain([report]) {
            let tree = &report.projects.iter().find(|it| it.name == "app").unwrap().worktrees[0];
            assert_eq!(tree.merged_pr.is_some(), tree.status == Status::ProbablyDone);
            let late = [WAITING_FOR_DOCKER, WAITING_FOR_GITHUB]
                .map(|late| report.warnings.iter().any(|warning| warning == late));
            said.push((tree.status, report.other.containers.len(), late));
        }
        let asked = stubs.asked();
        assert_eq!(asked.matches("owner=me").count(), 1, "{asked}");
        said
    };
    let complete = (Status::ProbablyDone, 1, [false, false]);
    let quick = scan(&[]);
    let github = scan(&["owner=me"]);
    let both = scan(&["ps", "owner=me"]);
    let both_other_way = scan(&["owner=me", "ps"]);
    // What changes while GitHub takes long is seen.
    let tree = app.with_file_name("tree");
    let commit = || git(&tree, &["commit", "-q", "--allow-empty", "-m", "More"]);
    let write = || fs::write(tree.join("new.txt"), "").unwrap();
    let after = |change: &dyn Fn()| {
        let wait = stubs.answers().join("owner=me.wait");
        fs::write(&wait, "").unwrap();
        let report = scan_showing(&options, &|now| {
            if now.found_all && wait.exists() {
                change();
                std::thread::sleep(Duration::from_millis(2100));
                fs::remove_file(&wait).unwrap();
            }
        });
        report.projects.iter().find(|it| it.name == "app").unwrap().worktrees[0].clone()
    };
    let unchanged = after(&|| ());
    let written = after(&write);
    fs::remove_file(tree.join("new.txt")).unwrap();
    let committed = after(&commit);
    git(&tree, &["reset", "-q", "--hard", head.trim()]);
    stubs.forget("asked");
    // Without an answer, it says why and not that anything is done.
    stubs.answer("owner=me.err", "error connecting to api.github.com");
    let lost = scan(&["owner=me"]);
    for (name, value) in &homes {
        set(name, value.as_deref());
    }

    assert_eq!(quick.last(), Some(&complete));
    assert_eq!(unchanged.status, Status::ProbablyDone);
    assert!(written.merged_pr.is_some() && written.status != Status::ProbablyDone, "{written:?}");
    assert!(committed.merged_pr.is_none() && committed.status != Status::ProbablyDone);
    assert_eq!(github.last(), Some(&complete));
    // Docker can be late too, on a slow machine.
    let (_, early) = github.split_last().unwrap();
    assert!(!early.is_empty());
    assert!(early.iter().all(|(status, _, late)| *status == Status::InUse && late[1]));
    let neither = (Status::InUse, 0, [true, true]);
    assert_eq!(both, [neither, (Status::InUse, 1, [false, true]), complete]);
    assert_eq!(both_other_way, [neither, (Status::ProbablyDone, 0, [true, false]), complete]);
    assert_eq!(lost.last(), Some(&(Status::InUse, 1, [false, false])));
}

#[test]
fn docker_says_how_much_room_volumes_take() {
    let stubs = Stubs::new();
    let targets = [Target::Volume("data".into()), Target::Volume("other".into())];
    let measure = || {
        let found = Mutex::new(Vec::new());
        disk::measure(&targets, &AtomicBool::new(false), &|some| {
            found.lock().unwrap().extend(some);
        });
        found.into_inner().unwrap()
    };
    stubs.answer("system-df", r#"[{"Name":"data","Size":"1.5kB"},{"Name":"other","Size":"N/A"}]"#);
    let size = disk::Size { bytes: 1500, at_least: false };
    assert_eq!(measure(), [(targets[0].clone(), size)]);
    stubs.answer("system-df.err", "unknown flag: --format");
    assert_eq!(measure(), []);
}

#[track_caller]
fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

fn pull_request(number: u32) -> String {
    let commit = "c".repeat(40);
    json!({ "data": { "repository": { "pullRequests": { "nodes": [{
        "number": number,
        "title": "Fix login",
        "url": format!("https://github.com/me/app/pull/{number}"),
        "mergedAt": "2026-07-01T09:30:00Z",
        "headRefName": "fix",
        "headRefOid": commit,
        "baseRefName": "main",
        "baseRefOid": commit,
    }] } } } })
    .to_string()
}

#[test]
fn github_is_asked_about_each_remote_that_is_there() {
    let stubs = Stubs::new();
    let app = stubs.dir.path().join("app");
    let cannot = "Could not ask GitHub about merged pull requests:";
    let error = github::merged(&app, &Connection::default()).unwrap_err();
    assert_eq!(error, format!("{cannot} the folder cannot be opened"));

    fs::create_dir(&app).unwrap();
    git(&app, &["init", "-q", "-b", "main"]);
    git(&app, &["commit", "-q", "--allow-empty", "-m", "First"]);
    git(&app, &["remote", "add", "origin", "https://example.invalid/me/app.git"]);
    assert!(github::merged(&app, &Connection::default()).unwrap().is_empty());
    assert_eq!(stubs.asked(), "");

    git(&app, &["remote", "set-url", "origin", "git@github.com:me/app.git"]);
    git(&app, &["remote", "add", "upstream", "https://github.com/team/app"]);
    stubs.answer("owner=me", &pull_request(1));
    stubs.answer("owner=team", &pull_request(2));
    let numbers = || -> Vec<u64> {
        let merged = github::merged(&app, &Connection::default()).unwrap();
        merged.iter().map(|merged| merged.pull_request.number).collect()
    };
    assert_eq!(numbers(), [1, 2]);
    // One of them can be private.
    stubs.answer("owner=me.err", "gh: HTTP 404");
    assert_eq!(numbers(), [2]);
    stubs.answer("owner=team.err", "gh: API rate limit exceeded");
    let error = github::merged(&app, &Connection::default()).unwrap_err();
    assert_eq!(error, format!("{cannot} this account cannot see me/app"));

    // The scan goes on without it.
    let tree = stubs.dir.path().join("tree");
    git(&app, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap()]);
    let scan = |github| {
        scan_repo(&app, &Snapshot::default(), &context(github), &Connection::default()).unwrap()
    };
    let repo = scan(true);
    assert_eq!((repo.worktrees.len(), repo.warnings), (1, vec![error]));
    stubs.forget("owner=me.err");
    assert_eq!(scan(true).warnings, [] as [&str; 0]);
    stubs.asked();
    // Never unless it was turned on.
    scan(false);
    assert_eq!(stubs.asked(), "");
}
