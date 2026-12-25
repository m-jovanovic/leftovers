//! Cleans up real worktrees, made for each test in a temporary folder.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Once,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use leftovers::{
    Context,
    cleanup::{Event, Plan, Target, is_changing, plan, run, run_all, start_no_more},
    github::Merged,
    model::{Docker, Limits, Project, PullRequest, Report, SCHEMA_VERSION},
    paths::normalize,
    processes::{self, Place, Snapshot},
    worktrees::scan_with,
};
use tempfile::TempDir;

struct Sandbox {
    _dir: TempDir,
    root: PathBuf,
    app: PathBuf,
}

impl Sandbox {
    /// A repository "app" with one commit, which is on a remote branch.
    fn new() -> Self {
        static ISOLATE: Once = Once::new();
        ISOLATE.call_once(|| {
            // SAFETY: every test comes through here before it does anything
            // else, and the environment is only read through std.
            unsafe {
                std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
                std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
                // On another machine, so nothing here ever asks a real Docker.
                std::env::set_var("DOCKER_HOST", "tcp://docker.invalid:1");
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let root = normalize(dir.path());
        let app = root.join("my app");
        fs::create_dir(&app).unwrap();
        git(&app, &["init", "-q", "-b", "main"]);
        fs::write(app.join("a.txt"), "one\n").unwrap();
        fs::write(app.join(".gitignore"), "ignored\n.env\n").unwrap();
        git(&app, &["add", "."]);
        git(&app, &["commit", "-q", "-m", "First"]);
        git(&app, &["remote", "add", "origin", "https://example.invalid/app.git"]);
        git(&app, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        Self { _dir: dir, root, app }
    }

    /// A worktree with a branch of the same name and one commit of its own.
    fn worktree(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        let branch = name.replace(' ', "-");
        git(&self.app, &["worktree", "add", "-q", "-b", &branch, path.to_str().unwrap()]);
        commit(&path, name);
        path
    }

    /// Scans as if GitHub had said that everything here was merged.
    fn scan(&self, snapshot: &Snapshot) -> Report {
        let base = git(&self.app, &["rev-parse", "refs/remotes/origin/main"]);
        let heads = git(&self.app, &["for-each-ref", "--format=%(objectname)", "refs/heads"]);
        let merged: Vec<Merged> = heads
            .lines()
            .filter(|head| *head != base)
            .map(|head| Merged {
                pull_request: PullRequest {
                    number: 12,
                    title: "Change".into(),
                    url: "https://github.com/me/app/pull/12".into(),
                    merged_at: 0,
                },
                branch: "somewhere".into(),
                head: head.into(),
                base_branch: "main".into(),
                base: base.clone(),
            })
            .collect();
        let limits = Limits::default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        let ctx = Context { now, limits, github: false };
        let repo = scan_with(&self.app, snapshot, &ctx, &merged).unwrap();
        let worktrees = repo.worktrees.iter().map(|tree| tree.path.clone()).collect();
        let place = Place { project: repo.path.clone(), worktrees };
        Report {
            schema_version: SCHEMA_VERSION,
            scanned_at: now,
            duration_ms: 0,
            limits,
            projects: vec![Project {
                path: repo.path,
                name: "app".into(),
                worktrees: repo.worktrees,
                processes: processes::rows(snapshot, &[place], &ctx).remove(0),
                docker: Docker::default(),
            }],
            other: Docker::default(),
            warnings: Vec::new(),
        }
    }

    #[track_caller]
    fn plan(&self, path: &Path) -> Plan {
        let report = self.scan(&Snapshot::default());
        plan(&report, &Target::Worktree(path.to_path_buf())).unwrap()
    }

    fn branches(&self) -> String {
        git(&self.app, &["branch", "--format=%(refname:short)"]).replace('\n', " ")
    }

    fn listed(&self) -> usize {
        git(&self.app, &["worktree", "list", "--porcelain"]).matches("worktree ").count()
    }
}

#[track_caller]
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .args(args)
        .envs([("GIT_AUTHOR_NAME", "Test"), ("GIT_AUTHOR_EMAIL", "test@example.invalid")])
        .envs([("GIT_COMMITTER_NAME", "Test"), ("GIT_COMMITTER_EMAIL", "test@example.invalid")])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).trim().to_owned();
    assert!(output.status.success(), "git {args:?}: {text}");
    text
}

fn commit(dir: &Path, text: &str) {
    fs::write(dir.join("a.txt"), text).unwrap();
    git(dir, &["commit", "-q", "-a", "-m", "Change"]);
}

#[track_caller]
fn refuses(plan: &Plan, why: &str) {
    let mut finished = 0;
    let error = run(plan, |count| finished = count).unwrap_err();
    assert!(error.contains(why), "{error}");
    assert_eq!(finished, 0);
}

#[test]
fn removes_a_merged_worktree_and_its_branch() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("fix $HOME 'x' žluť");
    let other = sandbox.worktree("other");
    fs::write(path.join(".env"), "SECRET=1\n").unwrap();
    // The person's own preference must not hide anything from git.
    git(&path, &["config", "status.showUntrackedFiles", "no"]);

    let plan = sandbox.plan(&path);
    assert_eq!(plan.steps.len(), 2);
    let mut finished = Vec::new();
    run(&plan, |count| finished.push(count)).unwrap();
    assert_eq!(finished, [1, 2]);
    assert!(!path.exists() && other.exists());
    assert_eq!(sandbox.branches(), "main other");
    assert_eq!(sandbox.listed(), 2);

    refuses(&plan, "no longer lists");
}

#[test]
fn runs_nothing_that_the_repository_provides() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("trap");
    let plan = sandbox.plan(&path);
    let marker = sandbox.root.join("ran");
    let trap = format!("echo x >> '{}'; :", marker.to_str().unwrap().replace('\\', "/"));
    let hooks = sandbox.app.join(".git").join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    for name in ["reference-transaction", "post-index-change", "post-checkout"] {
        let hook = hooks.join(name);
        fs::write(&hook, format!("#!/bin/sh\n{trap}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    git(&sandbox.app, &["config", "core.fsmonitor", &trap]);
    run(&plan, |_| ()).unwrap();
    assert!(!marker.exists());
    assert!(!path.exists());
    // Without that protection it does run.
    git(&sandbox.app, &["branch", "proof"]);
    assert!(marker.exists());
}

#[test]
fn anything_that_changed_ends_it() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("fix");
    let plan = sandbox.plan(&path);
    let head = git(&path, &["rev-parse", "HEAD"]);

    fs::write(path.join("new.txt"), "").unwrap();
    refuses(&plan, "1 uncommitted file");
    fs::remove_file(path.join("new.txt")).unwrap();

    fs::write(path.join("a.txt"), "changed").unwrap();
    refuses(&plan, "1 uncommitted file");
    git(&path, &["commit", "-q", "-a", "-m", "More"]);
    refuses(&plan, "Something else is checked out");
    git(&path, &["reset", "-q", "--hard", &head]);

    git(&path, &["checkout", "-q", "-b", "renamed"]);
    refuses(&plan, "Something else is checked out");
    git(&path, &["checkout", "-q", "fix"]);

    git(&path, &["worktree", "lock", path.to_str().unwrap()]);
    refuses(&plan, "It is locked now");
    git(&path, &["worktree", "unlock", path.to_str().unwrap()]);

    let inside = path.join("ignored");
    git(&sandbox.app, &["init", "-q", inside.to_str().unwrap()]);
    refuses(&plan, "Another repository is inside it: ignored");
    fs::remove_dir_all(&inside).unwrap();

    let aside = sandbox.root.join("aside");
    fs::rename(&path, &aside).unwrap();
    refuses(&plan, "Its folder is gone");
    fs::rename(&aside, &path).unwrap();

    // Back to how it was, so it still works.
    run(&plan, |_| ()).unwrap();
    assert!(!path.exists());
}

#[test]
fn a_branch_that_moved_on_is_kept() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("fix");
    let plan = sandbox.plan(&path);
    // Between the two steps, after the last look at the worktree.
    let error = run(&plan, |count| {
        if count == 1 {
            git(&sandbox.app, &["branch", "-q", "-f", "fix", "main"]);
        }
    })
    .unwrap_err();
    assert_eq!(error, "The worktree is removed, but branch fix was kept: it has changed");
    assert_eq!(sandbox.branches(), "fix main");
}

#[test]
fn a_missing_folder_is_forgotten_on_its_own() {
    let sandbox = Sandbox::new();
    let (gone, also_gone) = (sandbox.worktree("gone"), sandbox.worktree("also gone"));
    fs::remove_dir_all(&gone).unwrap();
    fs::remove_dir_all(&also_gone).unwrap();
    let plan = sandbox.plan(&gone);
    assert_eq!(plan.steps.len(), 1);
    run(&plan, |_| ()).unwrap();
    // `git worktree prune` would have dropped both.
    assert_eq!(sandbox.listed(), 2);
    assert_eq!(sandbox.branches(), "also-gone gone main");
}

#[test]
fn two_at_once_do_not_get_in_each_others_way() {
    let sandbox = Sandbox::new();
    let (one, two) = (sandbox.worktree("one"), sandbox.worktree("two"));
    let plans = [sandbox.plan(&one), sandbox.plan(&two), sandbox.plan(&one)];
    let results: Vec<_> = std::thread::scope(|scope| {
        let running: Vec<_> = plans.iter().map(|plan| scope.spawn(|| run(plan, |_| ()))).collect();
        running.into_iter().map(|run| run.join().unwrap()).collect()
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 2, "{results:?}");
    assert!(results[1].is_ok());
    assert!(!one.exists() && !two.exists());
    assert_eq!(sandbox.branches(), "main");
}

/// Several repositories at once, each with a worktree that has to stay.
#[test]
fn many_at_once_end_like_one_by_one() {
    let sandboxes = [(); 3].map(|()| Sandbox::new());
    let names = ["one", "two", "three"];
    let mut plans = Vec::new();
    for sandbox in &sandboxes {
        let paths = names.map(|name| sandbox.worktree(name));
        plans.extend(paths.iter().map(|path| sandbox.plan(path)));
        fs::write(paths[1].join("new.txt"), "").unwrap();
    }
    let mut results = vec![None; plans.len()];
    let tell = |index: usize, event| {
        if let Event::Ended(result) = event {
            results[index] = Some(result);
        }
    };
    run_all(&plans, |index, done| run(&plans[index], done), tell);
    for (index, result) in results.into_iter().enumerate() {
        match (index % 3, result.unwrap()) {
            (1, result) => assert!(result.unwrap_err().contains("1 uncommitted file")),
            (_, result) => assert_eq!(result, Ok(())),
        }
    }
    for sandbox in &sandboxes {
        assert_eq!((sandbox.branches().as_str(), sandbox.listed()), ("main two", 2));
    }
}

#[test]
fn nothing_starts_once_the_app_is_closing() {
    // In a process of its own, because it is for good.
    let status = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "helper_closes_in_between"])
        .env("LEFTOVERS_TEST_CLOSES", "1")
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
#[ignore = "a helper for the test above, in a process of its own"]
fn helper_closes_in_between() {
    if std::env::var_os("LEFTOVERS_TEST_CLOSES").is_none() {
        return;
    }
    let sandbox = Sandbox::new();
    let (one, two) = (sandbox.worktree("one"), sandbox.worktree("two"));
    let plans = [sandbox.plan(&one), sandbox.plan(&two)];
    let error = run(&plans[0], |_| start_no_more()).unwrap_err();
    assert_eq!(error, "The worktree is removed, but branch one was kept: Leftovers was closed");
    refuses(&plans[1], "Leftovers was closed");
    assert!(!is_changing() && !one.exists() && two.exists());
    assert_eq!(sandbox.branches(), "main one two");
}

/// Not a test of its own: others run it in a second process, and stop it. It
/// ends by itself if they do not.
#[test]
fn helper_sleeper() {
    if std::env::var_os("LEFTOVERS_TEST_SLEEPER").is_some() {
        std::thread::sleep(Duration::from_secs(60));
    }
}

const SLEEPER: [&str; 2] = ["--exact", "helper_sleeper"];

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_program_that_was_started_inside_ends_it() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("fix");
    let plan = sandbox.plan(&path);
    let program = Command::new(std::env::current_exe().unwrap())
        .args(SLEEPER)
        .env("LEFTOVERS_TEST_SLEEPER", "1")
        .current_dir(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
    let program = Running(program.unwrap());
    refuses(&plan, "is open in it");
    drop(program);
    run(&plan, |_| ()).unwrap();
    assert!(!path.exists());
}

#[test]
fn a_program_that_uses_a_file_inside_ends_it() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("fix");
    let plan = sandbox.plan(&path);
    // Such as "node /code/fix/server.js", started from somewhere else.
    let program = Command::new(std::env::current_exe().unwrap())
        .args(SLEEPER)
        .arg(path.join("a.txt"))
        .env("LEFTOVERS_TEST_SLEEPER", "1")
        .current_dir(&sandbox.root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
    let program = Running(program.unwrap());
    refuses(&plan, "uses a file in it");
    drop(program);
    run(&plan, |_| ()).unwrap();
}

/// Its own file is in the folder, but nothing else says so.
#[cfg(unix)]
#[test]
fn a_program_that_comes_from_inside_ends_it() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("fix");
    let plan = sandbox.plan(&path);
    let copy = path.join("ignored");
    // With `cp`, so that no other test can hold the file open for writing.
    let own = std::env::current_exe().unwrap();
    assert!(Command::new("cp").arg(own).arg(&copy).status().unwrap().success());
    let program = Command::new(&copy)
        .args(SLEEPER)
        .env("LEFTOVERS_TEST_SLEEPER", "1")
        .current_dir(&sandbox.root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn();
    let program = Running(program.unwrap());
    refuses(&plan, "is running from it");
    drop(program);
}

/// Windows has no shell here that starts something and leaves it behind.
#[cfg(unix)]
#[test]
fn stops_what_was_abandoned_inside() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("fix");
    let output = Command::new("sh")
        .args(["-c", r#""$0" "$@" >/dev/null 2>&1 & echo $!"#])
        .arg(std::env::current_exe().unwrap())
        .args(SLEEPER)
        .env("LEFTOVERS_TEST_SLEEPER", "1")
        .current_dir(&path)
        .output()
        .unwrap();
    let pid: u32 = String::from_utf8_lossy(&output.stdout).trim().parse().unwrap();

    // It is left out of the scan in its first seconds.
    let mut seen = processes::snapshot();
    let mut report = sandbox.scan(&seen);
    for _ in 0..50 {
        if !report.projects[0].processes.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
        seen = processes::snapshot();
        report = sandbox.scan(&seen);
    }
    let found = &report.projects[0].worktrees[0];
    let program = seen.processes.iter().find(|process| process.pid == pid).unwrap();
    if program.service == Some(true) {
        // The tests run in a service, as on GitHub's Linux machines, so all
        // they start counts as part of it and has to stay.
        assert_eq!(found.status, leftovers::model::Status::InUse, "{}", found.reason);
        assert!(plan(&report, &Target::Worktree(path)).is_err());
        assert!(Command::new("kill").arg(pid.to_string()).status().unwrap().success());
        return;
    }
    assert_eq!(found.status, leftovers::model::Status::ProbablyDone, "{}", found.reason);

    let plan = plan(&report, &Target::Worktree(path.clone())).unwrap();
    assert_eq!(plan.steps.len(), 3);
    assert_eq!(plan.steps[0].shown(), format!("kill {pid}"));
    run(&plan, |_| ()).unwrap();
    assert!(!path.exists());
    assert!(processes::snapshot().processes.iter().all(|process| process.pid != pid));
}
