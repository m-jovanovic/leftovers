//! Counts how often git is started, which takes long on Windows. Alone in its
//! file, because everything that runs in this process counts.

mod stub;

use std::{
    fs,
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use leftovers::{
    Context,
    cleanup::{Target, plan, run},
    command::find_program,
    github::Merged,
    model::{Docker, Limits, Project, PullRequest, Report, SCHEMA_VERSION, Status},
    paths::normalize,
    processes::Snapshot,
    worktrees::scan_with,
};

const WORKTREES: usize = 5;

#[track_caller]
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// Makes a repository with a remote, and `WORKTREES` worktrees beside it that
/// are at its only commit, which it returns.
fn with_worktrees(app: &Path) -> String {
    fs::create_dir(app).unwrap();
    git(app, &["init", "-q", "-b", "main"]);
    fs::write(app.join("a.txt"), "one\n").unwrap();
    git(app, &["add", "."]);
    git(app, &["commit", "-q", "-m", "First"]);
    git(app, &["remote", "add", "origin", "https://example.invalid/app.git"]);
    git(app, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    for index in 0..WORKTREES {
        let path = app.with_file_name(format!("{}-fix{index}", app.file_name().unwrap().display()));
        let branch = format!("fix{index}");
        git(app, &["worktree", "add", "-q", "-b", &branch, path.to_str().unwrap()]);
    }
    git(app, &["rev-parse", "HEAD"])
}

#[test]
fn a_scan_starts_git_rarely_and_a_cleanup_asks_everything() {
    let dir = tempfile::tempdir().unwrap();
    let root = normalize(dir.path());
    let app = root.join("app");
    let bin = stub::programs(&root, &["git"]);
    // SAFETY: this is the only test in this process.
    unsafe {
        std::env::set_var("STUB_GIT", find_program("git").unwrap());
        std::env::set_var("STUB_ANSWERS", &root);
        std::env::set_var("PATH", stub::path_with(&bin));
        std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
        std::env::set_var("DOCKER_HOST", stub::docker_host(&root));
    }
    let started = || -> Vec<String> {
        let asked = fs::read_to_string(root.join("asked")).unwrap();
        fs::remove_file(root.join("asked")).unwrap();
        asked.lines().map(str::to_owned).collect()
    };
    let count = |started: &[String], command: &str| {
        started.iter().filter(|line| line.contains(&format!(" {command} "))).count()
    };

    let head = with_worktrees(&app);
    started();

    let limits = Limits::default();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    let ctx = Context { now, limits, github: false };
    let repo = scan_with(&app, &Snapshot::default(), &ctx, &[]).unwrap();
    assert_eq!(repo.worktrees.len(), WORKTREES);
    let scan = started();
    assert_eq!(count(&scan, "status"), WORKTREES);
    // All of them are too new for their list of files to matter. What is left
    // are the worktrees, the settings, the remote branches and the commits.
    assert_eq!(scan.len(), WORKTREES + 4, "{scan:#?}");

    // All of them were at a commit without a branch before. Each is asked for its
    // history, and git once for what became of those commits.
    let moved = root.join("moved");
    with_worktrees(&moved);
    for index in 0..WORKTREES {
        let path = root.join(format!("moved-fix{index}"));
        git(&path, &["checkout", "-q", "--detach"]);
        git(&path, &["checkout", "-q", &format!("fix{index}")]);
    }
    started();
    scan_with(&moved, &Snapshot::default(), &ctx, &[]).unwrap();
    let scan = started();
    assert_eq!(count(&scan, "log"), WORKTREES);
    assert_eq!(count(&scan, "rev-list"), 2, "{scan:#?}");

    // Merged, so that it may go although it is new.
    let merged = Merged {
        pull_request: PullRequest {
            number: 12,
            title: "Change".into(),
            url: "https://github.com/me/app/pull/12".into(),
            merged_at: 0,
        },
        branch: "fix0".into(),
        head: head.clone(),
        base_branch: "main".into(),
        base: head.clone(),
    };
    // Work that no worktree has: one answer is enough for all of them.
    let next = git(&app, &["commit-tree", "-p", &head, "-m", "Next", "HEAD^{tree}"]);
    let other = Merged { branch: "next".into(), head: next, ..merged.clone() };
    started();
    let repo = scan_with(&app, &Snapshot::default(), &ctx, &[other]).unwrap();
    assert!(repo.worktrees.iter().all(|worktree| worktree.merged_pr.is_none()));
    let scan = started();
    assert_eq!(scan.len(), WORKTREES + 4 + 3, "{scan:#?}");

    let repo = scan_with(&app, &Snapshot::default(), &ctx, &[merged]).unwrap();
    assert_eq!(repo.worktrees[0].status, Status::ProbablyDone);
    // The merged one is described twice, but asked about once.
    let scan = started();
    assert_eq!(count(&scan, "status"), WORKTREES);
    assert_eq!(count(&scan, "ls-files"), 1, "only one could be done");
    let path = repo.worktrees[0].path.clone();
    let mut report = Report {
        schema_version: SCHEMA_VERSION,
        scanned_at: now,
        duration_ms: 0,
        limits,
        projects: vec![Project {
            path: repo.path,
            name: "app".into(),
            worktrees: repo.worktrees,
            processes: Vec::new(),
            docker: Docker::default(),
        }],
        other: Docker::default(),
        warnings: Vec::new(),
    };
    run(&plan(&report, &Target::Worktree(path.clone())).unwrap(), |_| ()).unwrap();
    assert!(!path.exists());
    let cleanup = started();
    for command in ["rev-list", "log", "status", "ls-files"] {
        assert!(count(&cleanup, command) > 0, "{command} was not asked: {cleanup:#?}");
    }

    // However many folders are gone, the worktrees, the settings, the remote
    // branches and the commits are each asked for once.
    for worktree in &report.projects[0].worktrees[1..] {
        fs::remove_dir_all(&worktree.path).unwrap();
    }
    let gone = scan_with(&app, &Snapshot::default(), &ctx, &[]).unwrap().worktrees;
    assert_eq!(gone.len(), WORKTREES - 1);
    for worktree in &gone {
        assert_eq!(worktree.reason, "Folder is gone, but git still lists it");
    }
    let scan = started();
    assert_eq!(scan.len(), 4, "{scan:#?}");
    let target = Target::Worktree(gone[0].path.clone());
    report.projects[0].worktrees = gone;
    run(&plan(&report, &target).unwrap(), |_| ()).unwrap();
    let cleanup = started();
    for command in ["rev-list", "log"] {
        assert!(count(&cleanup, command) > 0, "{command} was not asked: {cleanup:#?}");
    }
}
