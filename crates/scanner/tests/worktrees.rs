//! Scans real repositories, made for each test in a temporary folder.

mod common;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{self, File, FileTimes},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use common::{Sandbox, commit, git, try_git};
use leftovers::{
    Context,
    git::{Git, common_dir},
    github::{Connection, Merged},
    model::{Limits, Status, Worktree},
    processes::{RawProcess, Snapshot},
    worktrees::{Repo, scan_repo, scan_with},
};

const DAY: u64 = 24 * 60 * 60;

impl Sandbox {
    fn worktree(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        git(&self.app, &["worktree", "add", "-q", "--detach", path.to_str().unwrap()]);
        path
    }

    fn scan(&self) -> Repo {
        scan(&self.app, &Snapshot::default())
    }

    /// Scans the only worktree there is.
    fn only(&self) -> Worktree {
        self.only_with(&[])
    }
}

fn scan(dir: &Path, snapshot: &Snapshot) -> Repo {
    scan_repo(dir, snapshot, &context(), &Connection::default()).unwrap()
}

fn context() -> Context {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    Context { now, limits: Limits::default(), github: false }
}

/// Pretends that HEAD was pushed.
fn push(dir: &Path) {
    git(dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
}

fn git_dir(worktree: &Path) -> PathBuf {
    PathBuf::from(git(worktree, &["rev-parse", "--absolute-git-dir"]))
}

/// Opens a file or folder just far enough to change its times.
fn open(path: &Path) -> File {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        File::options()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .unwrap()
    }
    #[cfg(not(windows))]
    File::open(path).unwrap()
}

fn set_time(path: &Path, time: SystemTime) {
    open(path).set_times(FileTimes::new().set_modified(time)).unwrap();
}

fn days_ago(days: u64) -> SystemTime {
    SystemTime::now() - Duration::from_secs(days * DAY + 60)
}

/// Makes everything about a worktree this many days old.
fn age(worktree: &Path, days: u64) {
    fn all(dir: &Path, time: SystemTime) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                all(&entry.path(), time);
            } else if entry.file_type().unwrap().is_file() {
                set_time(&entry.path(), time);
            }
        }
        set_time(dir, time);
    }
    let git_dir = git_dir(worktree);
    all(worktree, days_ago(days));
    all(&git_dir, days_ago(days));
}

#[track_caller]
fn assert_is(found: &Worktree, status: Status, reason: &str) {
    assert_eq!((found.status, found.reason.as_str()), (status, reason), "{found:#?}");
}

#[test]
fn clean_pushed_and_idle_is_probably_done() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("done");
    age(&path, 9);
    let repo = sandbox.scan();
    assert_eq!(repo.path, sandbox.app);
    assert!(repo.warnings.is_empty());

    let found = sandbox.only();
    assert_is(&found, Status::ProbablyDone, "Clean and pushed, idle 9 days");
    assert_eq!((found.path, found.name.as_str()), (path.clone(), "done"));
    assert_eq!(found.branch, None);
    assert!(git(&path, &["rev-parse", "HEAD"]).starts_with(&found.head.unwrap()));
    assert_eq!((found.changed_files, found.untracked_files), (Some(0), Some(0)));
    assert_eq!(found.unpushed_commits, Some(0));
}

#[test]
fn recent_activity_is_in_use() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("recent");
    let hours_ago = |hours: u64| SystemTime::now() - Duration::from_secs(hours * 3600 + 60);
    let git_dir = git_dir(&path);
    for sign in [path.clone(), git_dir.join("HEAD"), git_dir.join("logs").join("HEAD")] {
        age(&path, 9);
        set_time(&sign, hours_ago(3));
        assert_is(&sandbox.only(), Status::InUse, "Changed 3 hours ago");
    }

    // Where git's "reftable" format records commits and checkouts.
    age(&path, 9);
    let tables = git_dir.join("reftable");
    fs::create_dir(&tables).unwrap();
    fs::write(tables.join("tables.list"), "").unwrap();
    set_time(&tables.join("tables.list"), hours_ago(3));
    assert_is(&sandbox.only(), Status::InUse, "Changed 3 hours ago");
    fs::remove_dir_all(&tables).unwrap();

    // The index changes when anyone merely looks.
    age(&path, 9);
    set_time(&git_dir.join("index"), hours_ago(3));
    assert_eq!(sandbox.only().status, Status::ProbablyDone);

    age(&path, 9);
    fs::write(path.join("a.txt"), "changed\n").unwrap();
    set_time(&path.join("a.txt"), hours_ago(1));
    assert_is(&sandbox.only(), Status::InUse, "Changed 1 hour ago");
}

#[test]
fn a_time_in_the_future_is_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("skewed");
    age(&path, 9);
    set_time(&path, SystemTime::now() + Duration::from_secs(DAY));
    let found = sandbox.only();
    assert_is(&found, Status::Unknown, "Its last change is dated in the future");
    assert_eq!(found.last_activity_at, None);
}

#[test]
fn a_process_belongs_to_the_innermost_worktree() {
    let sandbox = Sandbox::new();
    let outer = sandbox.worktree("outer");
    let nested = sandbox.app.join(".claude").join("worktrees").join("nested");
    git(&sandbox.app, &["worktree", "add", "-q", nested.to_str().unwrap()]);
    let inner = outer.join("inner");
    git(&sandbox.app, &["worktree", "add", "-q", inner.to_str().unwrap()]);
    for path in [&inner, &nested, &outer] {
        age(path, 9);
    }
    let run = |name: &str, cwd: &Path| RawProcess {
        name: name.into(),
        cwd: Some(cwd.to_path_buf()),
        ..RawProcess::default()
    };
    let find = |snapshot: &Snapshot, path: &Path| {
        let found = scan(&sandbox.app, snapshot).worktrees;
        found.into_iter().find(|worktree| worktree.path == path).unwrap()
    };

    let processes = vec![run("zsh", &inner), run("vim", &sandbox.app)];
    let snapshot = Snapshot { processes, ..Snapshot::default() };
    assert_is(&find(&snapshot, &inner), Status::InUse, "zsh is open in it");
    assert_eq!(find(&snapshot, &nested).status, Status::ProbablyDone);
    // "inner" is an untracked repository in there.
    assert_is(&find(&snapshot, &outer), Status::Unknown, "1 uncommitted file, idle 9 days");

    let snapshot = Snapshot { processes: vec![run("claude", &nested)], ..Snapshot::default() };
    assert_is(&find(&snapshot, &nested), Status::InUse, "Claude Code is open in it");
    assert_eq!(find(&snapshot, &nested).branch.as_deref(), Some("nested"));
}

#[test]
fn an_ignored_worktree_inside_another_is_noticed() {
    let sandbox = Sandbox::new();
    let outer = sandbox.worktree("outer");
    let inner = outer.join("ignored");
    git(&outer, &["worktree", "add", "-q", inner.to_str().unwrap()]);
    age(&inner, 9);
    age(&outer, 9);
    let found = sandbox.scan().worktrees;
    assert_is(&found[0], Status::Unknown, "Another worktree is inside it");
    assert_is(&found[1], Status::ProbablyDone, "Clean and pushed, idle 9 days");
}

#[test]
fn uncommitted_files_are_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("dirty");
    fs::write(path.join("a.txt"), "changed\n").unwrap();
    git(&path, &["mv", "b.txt", "c.txt"]);
    fs::create_dir(path.join("new")).unwrap();
    fs::write(path.join("new").join("1"), "").unwrap();
    fs::write(path.join("new").join("2"), "").unwrap();
    fs::write(path.join("ignored"), "").unwrap();
    age(&path, 9);
    let expect = |found: Worktree| {
        assert_eq!((found.changed_files, found.untracked_files), (Some(2), Some(2)));
        assert_is(&found, Status::Unknown, "4 uncommitted files, idle 9 days");
    };
    expect(sandbox.only());

    // Settings that hide files from a plain "git status".
    git(&path, &["config", "status.showUntrackedFiles", "no"]);
    git(&path, &["config", "status.renames", "copies"]);
    git(&path, &["config", "status.relativePaths", "false"]);
    git(&path, &["config", "status.branch", "true"]);
    expect(sandbox.only());
}

#[test]
fn a_deleted_file_counts_as_a_change() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("deleted");
    fs::remove_file(path.join("a.txt")).unwrap();
    age(&path, 1);
    assert_is(&sandbox.only(), Status::Unknown, "1 uncommitted file, idle 1 day");
}

#[test]
fn unpushed_commits_are_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("ahead");
    commit(&path, "x\n");
    age(&path, 5);
    assert_is(&sandbox.only(), Status::Unknown, "1 commit not pushed, idle 5 days");
    commit(&path, "y\n");
    age(&path, 5);
    let found = sandbox.only();
    assert_is(&found, Status::Unknown, "2 commits not pushed, idle 5 days");
    assert_eq!(found.unpushed_commits, Some(2));

    // Replacing a commit in this clone does not push it.
    git(&path, &["replace", "HEAD", "origin/main"]);
    assert_eq!(sandbox.only().unpushed_commits, Some(2));
}

#[test]
fn no_remote_is_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("local");
    age(&path, 12);
    // Branches that are left of a remote prove nothing.
    git(&path, &["config", "--unset", "remote.origin.url"]);
    let found = sandbox.only();
    assert_is(&found, Status::Unknown, "No remote to compare with, idle 12 days");
    assert_eq!(found.unpushed_commits, None);

    git(&path, &["config", "remote.origin.url", "https://example.invalid/app.git"]);
    git(&path, &["update-ref", "-d", "refs/remotes/origin/main"]);
    assert_is(&sandbox.only(), Status::Unknown, "No remote to compare with, idle 12 days");
}

#[test]
fn locked_is_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("locked");
    git(&path, &["worktree", "lock", "--reason", "on a stick", path.to_str().unwrap()]);
    age(&path, 9);
    let found = sandbox.only();
    assert_is(&found, Status::Unknown, "Locked: on a stick");
    assert!(found.locked);
    assert_eq!(found.lock_reason.as_deref(), Some("on a stick"));
}

#[test]
fn a_missing_folder_is_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("gone");
    fs::remove_dir_all(&path).unwrap();
    let found = sandbox.only();
    assert_is(&found, Status::Unknown, "Folder is gone, but git still lists it");
    assert!(found.folder_missing);
    assert_eq!((found.changed_files, found.last_activity_at), (None, None));
}

#[test]
fn a_missing_folder_can_leave_commits_behind() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("gone");
    commit(&path, "x\n");
    let left = git(&path, &["rev-parse", "HEAD"]);
    fs::remove_dir_all(&path).unwrap();
    let reason = "Folder is gone, with 1 commit on no branch";
    assert_is(&sandbox.only(), Status::Unknown, reason);
    git(&sandbox.app, &["branch", "kept", &left]);
    assert_is(&sandbox.only(), Status::Unknown, "Folder is gone, but git still lists it");

    // Also when it had moved on from them.
    git(&sandbox.app, &["worktree", "prune"]);
    git(&sandbox.app, &["branch", "-q", "-D", "kept"]);
    let path = sandbox.worktree("gone");
    git(&path, &["checkout", "-q", &left]);
    git(&path, &["checkout", "-q", "origin/main"]);
    fs::remove_dir_all(&path).unwrap();
    assert_is(&sandbox.only(), Status::Unknown, reason);
}

#[test]
fn each_missing_folder_is_judged_by_its_own_record() {
    let sandbox = Sandbox::new();
    let names = ["ahead", "left", "plain", "twice"];
    let paths = names.map(|name| sandbox.worktree(name));
    git(&paths[0], &["checkout", "-q", "--detach"]);
    commit(&paths[0], "x\n");
    // Commits that only its history still knows about.
    git(&paths[1], &["checkout", "-q", "--detach"]);
    commit(&paths[1], "y\n");
    git(&paths[1], &["checkout", "-q", "--detach", "origin/main"]);
    let records = sandbox.app.join(".git").join("worktrees");
    let copy = records.join("copy");
    fs::create_dir(&copy).unwrap();
    for file in ["HEAD", "commondir", "gitdir"] {
        fs::copy(records.join("twice").join(file), copy.join(file)).unwrap();
    }
    for path in &paths {
        fs::remove_dir_all(path).unwrap();
    }
    let reasons = || -> Vec<String> {
        sandbox.scan().worktrees.into_iter().map(|worktree| worktree.reason).collect()
    };
    let unclear = "Could not read what is left of it: the repository has no single record of it";
    let stranded = "Folder is gone, with 1 commit on no branch";
    let listed = "Folder is gone, but git still lists it";
    assert_eq!(reasons(), [stranded, stranded, listed, unclear]);

    // One commit that is lost does not hide what is known about the others.
    let head = fs::read_to_string(records.join("ahead").join("HEAD")).unwrap();
    let object = sandbox.app.join(".git").join("objects").join(&head[..2]);
    fs::remove_file(object.join(head[2..].trim())).unwrap();
    let found = reasons();
    assert!(found[0].starts_with("Could not read which commits it had"), "{}", found[0]);
    assert_eq!(found[1..], [stranded, listed, unclear]);
}

#[test]
fn a_folder_that_lost_its_link_is_not_mistaken_for_the_checkout_around_it() {
    let sandbox = Sandbox::new();
    let path = sandbox.app.join(".claude").join("unlinked");
    git(&sandbox.app, &["worktree", "add", "-q", path.to_str().unwrap()]);
    age(&path, 9);
    fs::remove_file(path.join(".git")).unwrap();
    set_time(&path, days_ago(9));
    let found = sandbox.only();
    assert_eq!(found.status, Status::Unknown);
    assert!(found.reason.contains("no longer linked"), "{}", found.reason);
    assert_eq!(found.changed_files, None);
}

#[test]
fn a_worktree_whose_files_are_said_to_be_elsewhere_is_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("moved");
    let elsewhere = sandbox.app.parent().unwrap().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    git(&sandbox.app, &["config", "extensions.worktreeConfig", "true"]);
    git(&path, &["config", "--worktree", "core.worktree", elsewhere.to_str().unwrap()]);
    age(&path, 9);
    let found = sandbox.only();
    assert_eq!(found.status, Status::Unknown);
    assert!(found.reason.contains("no longer linked"), "{}", found.reason);
}

#[test]
fn unreadable_repositories_are_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("broken");
    let index = git_dir(&path).join("index");
    fs::write(&index, "not an index").unwrap();
    age(&path, 9);
    let found = sandbox.only();
    assert_eq!(found.status, Status::Unknown);
    assert!(found.reason.starts_with("Could not read its changes"), "{}", found.reason);
    assert_eq!((found.changed_files, found.unpushed_commits), (None, Some(0)));
}

#[test]
fn hidden_changes_are_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("hidden");
    for (set, unset) in
        [("--assume-unchanged", "--no-assume-unchanged"), ("--skip-worktree", "--no-skip-worktree")]
    {
        git(&path, &["update-index", set, "a.txt"]);
        fs::write(path.join("a.txt"), "changed\n").unwrap();
        age(&path, 9);
        assert_is(&sandbox.only(), Status::Unknown, "Git is set to ignore changes in 1 file");
        fs::write(path.join("a.txt"), "one\n").unwrap();
        git(&path, &["update-index", unset, "a.txt"]);
    }
    age(&path, 9);
    assert_eq!(sandbox.only().status, Status::ProbablyDone);
}

#[test]
fn a_sparse_checkout_hides_nothing() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("sparse");
    git(&path, &["sparse-checkout", "set", "--no-cone", "/a.txt"]);
    assert!(!path.join("b.txt").exists());
    age(&path, 9);
    assert_eq!(sandbox.only().status, Status::ProbablyDone);
}

#[test]
fn unfinished_operations_are_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("busy");
    let (one, two) = ("refs/remotes/origin/one", "refs/remotes/origin/two");
    commit(&path, "x\n");
    git(&path, &["update-ref", one, "HEAD"]);
    git(&path, &["checkout", "-q", "origin/main"]);
    commit(&path, "y\n");
    git(&path, &["update-ref", two, "HEAD"]);

    // Take the changes away, so that only the operation is left.
    for (start, reason) in [
        (["merge", one], "Unfinished merge, idle 9 days"),
        (["rebase", one], "Unfinished rebase, idle 9 days"),
        (["cherry-pick", one], "Unfinished cherry-pick, idle 9 days"),
        (["bisect", "start"], "Unfinished bisect, idle 9 days"),
    ] {
        try_git(&path, &start);
        git(&path, &["read-tree", "HEAD"]);
        git(&path, &["checkout-index", "-f", "-a"]);
        age(&path, 9);
        assert_is(&sandbox.only(), Status::Unknown, reason);
        match start[0] {
            "bisect" => git(&path, &["bisect", "reset"]),
            name => git(&path, &[name, "--abort"]),
        };
    }
}

#[test]
fn submodules_are_unknown() {
    let sandbox = Sandbox::new();
    let library = sandbox.root.join("library");
    git(&sandbox.root, &["clone", "-q", "my app", "library"]);
    let path = sandbox.worktree("modular");
    git(&path, &["submodule", "add", "-q", library.to_str().unwrap(), "library"]);
    git(&path, &["commit", "-q", "-m", "Add library"]);
    push(&path);
    age(&path, 9);
    assert_is(&sandbox.only(), Status::Unknown, "Has submodules, which are not checked");

    // The submodule itself is a project too, named after its own folder.
    let repo = scan(&path.join("library"), &Snapshot::default());
    assert_eq!(repo.path, path.join("library"));
}

#[test]
fn an_unfinished_patch_is_not_called_a_rebase() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("patched");
    commit(&path, "x\n");
    git(&path, &["format-patch", "-1", "-o", ".."]);
    commit(&path, "y\n");
    push(&path);
    let (worked, _) = try_git(&path, &["am", "../0001-Change.patch"]);
    assert!(!worked);
    age(&path, 9);
    assert_is(&sandbox.only(), Status::Unknown, "Unfinished patch, idle 9 days");
}

#[test]
fn a_submodule_taken_out_of_the_index_is_a_change() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("trimmed");
    let link = format!("160000,{},library", git(&path, &["rev-parse", "HEAD"]));
    git(&path, &["update-index", "--add", "--cacheinfo", &link]);
    git(&path, &["commit", "-q", "-m", "Add library"]);
    push(&path);
    git(&path, &["rm", "-q", "--cached", "library"]);
    age(&path, 9);
    assert_is(&sandbox.only(), Status::Unknown, "1 uncommitted file, idle 9 days");
}

#[test]
fn commits_left_behind_without_a_branch_are_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("switched");
    commit(&path, "x\n");
    commit(&path, "y\n");
    let left = git(&path, &["rev-parse", "HEAD"]);
    git(&path, &["checkout", "-q", "origin/main"]);
    age(&path, 9);
    // Only this worktree's own history still leads to them.
    assert_is(&sandbox.only(), Status::Unknown, "2 commits left on no branch, idle 9 days");

    git(&sandbox.app, &["branch", "kept", &left]);
    assert_is(&sandbox.only(), Status::ProbablyDone, "Clean and pushed, idle 9 days");
}

/// Git is asked about all of them at once, which must not mix them up.
#[test]
fn every_worktree_is_told_only_what_it_left_itself() {
    let sandbox = Sandbox::new();
    let start = git(&sandbox.app, &["rev-parse", "HEAD"]);
    let go = |path: &Path, to: &str| git(path, &["checkout", "-q", "--detach", to]);
    let head = |path: &Path| git(path, &["rev-parse", "HEAD"]);

    let one = sandbox.worktree("one");
    commit(&one, "x\n");
    let shared = head(&one);
    commit(&one, "y\n");
    go(&one, &start);
    // Starts from a commit that another one left.
    let two = sandbox.worktree("two");
    go(&two, &shared);
    commit(&two, "z\n");
    commit(&two, "zz\n");
    go(&two, &start);
    // Was only at commits that a branch or a tag has.
    let kept = sandbox.worktree("kept");
    commit(&kept, "k\n");
    git(&kept, &["tag", "kept"]);
    go(&kept, &start);
    // Reset away: gone without a branch, but a branch has its own history.
    let reset = sandbox.worktree("reset");
    commit(&reset, "r\n");
    git(&reset, &["reset", "-q", "--hard", &start]);
    let branch = sandbox.worktree("branch");
    git(&branch, &["checkout", "-q", "-b", "fix"]);
    commit(&branch, "b\n");
    git(&branch, &["reset", "-q", "--hard", &start]);
    // A commit that is not pushed, on top of one that was left.
    let ahead = sandbox.worktree("ahead");
    go(&ahead, &shared);
    commit(&ahead, "a\n");
    // Its history names a commit that is not here any more.
    let lost = sandbox.worktree("lost");
    let history = git(&lost, &["rev-parse", "--git-path", "logs/HEAD"]);
    let nowhere = "1234567890".repeat(4);
    let line = format!(
        "{nowhere} {start} T <t@x> 1700000000 +0000\tcheckout: moving from {nowhere} to {start}\n"
    );
    fs::write(lost.join(history), line).unwrap();

    let expected = [
        (&one, 2, "2 commits left on no branch, idle 9 days"),
        (&two, 3, "3 commits left on no branch, idle 9 days"),
        (&kept, 0, "Clean and pushed, idle 9 days"),
        (&reset, 1, "1 commit left on no branch, idle 9 days"),
        (&branch, 0, "Clean and pushed, idle 9 days"),
        (&ahead, 0, "2 commits not pushed, idle 9 days"),
        (&lost, 0, "Clean and pushed, idle 9 days"),
    ];
    expected.iter().for_each(|(path, ..)| age(path, 9));
    let found = scan(&sandbox.app, &Snapshot::default()).worktrees;
    assert_eq!(found.len(), expected.len());
    for (path, left, reason) in expected {
        let worktree = found.iter().find(|worktree| worktree.path == *path).unwrap();
        assert_eq!(worktree.reason, reason);
        // The answer for this one alone.
        let git = Git::open(path).unwrap();
        assert_eq!(git.left_commits(worktree.branch.is_none()), Ok(left), "{}", path.display());
    }
}

#[test]
fn commits_that_were_reset_away_without_a_branch_are_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("reset");
    commit(&path, "x\n");
    git(&path, &["reset", "-q", "--hard", "HEAD^"]);
    age(&path, 9);
    assert_is(&sandbox.only(), Status::Unknown, "1 commit left on no branch, idle 9 days");
    // The history of a branch stays when the worktree goes.
    git(&path, &["checkout", "-q", "-b", "fix", "ORIG_HEAD"]);
    git(&path, &["reset", "-q", "--hard", "HEAD^"]);
    age(&path, 9);
    assert_is(&sandbox.only(), Status::ProbablyDone, "Clean and pushed, idle 9 days");
}

#[test]
fn a_grafted_history_does_not_count_as_pushed() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("grafted");
    let pushed = git(&path, &["rev-parse", "HEAD"]);
    commit(&path, "x\n");
    let graft = format!("{pushed} {}\n", git(&path, &["rev-parse", "HEAD"]));
    let info = sandbox.app.join(".git").join("info");
    fs::create_dir_all(&info).unwrap();
    fs::write(info.join("grafts"), graft).unwrap();
    age(&path, 9);
    assert_is(&sandbox.only(), Status::Unknown, "1 commit not pushed, idle 9 days");
}

#[test]
fn a_worktree_around_the_repository_is_noticed() {
    let sandbox = Sandbox::new();
    let around = sandbox.worktree("around");
    let moved = around.join("ignored");
    fs::rename(&sandbox.app, &moved).unwrap();
    git(&moved, &["worktree", "repair", around.to_str().unwrap()]);
    age(&around, 9);
    let found = scan(&moved, &Snapshot::default()).worktrees;
    assert_is(&found[0], Status::Unknown, "The repository itself is inside it");
}

#[test]
fn no_commits_is_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("unborn");
    git(&path, &["checkout", "-q", "--orphan", "fresh"]);
    git(&path, &["rm", "-r", "-q", "-f", "."]);
    if !path.exists() {
        fs::create_dir(&path).unwrap();
    }
    age(&path, 9);
    let found = sandbox.only();
    assert_is(&found, Status::Unknown, "No commits yet, idle 9 days");
    assert_eq!((found.branch.as_deref(), found.head), (Some("fresh"), None));
}

#[test]
fn a_checkout_without_history_is_unknown() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("forgetful");
    fs::remove_file(git_dir(&path).join("logs").join("HEAD")).unwrap();
    age(&path, 9);
    assert_eq!(sandbox.only().status, Status::ProbablyDone);
    git(&path, &["config", "core.logAllRefUpdates", "false"]);
    let found = sandbox.only();
    assert_eq!(found.status, Status::Unknown);
    assert!(found.reason.contains("keeps no history"), "{}", found.reason);
}

#[test]
fn bare_repositories_have_no_main_checkout() {
    let sandbox = Sandbox::new();
    for (folder, project) in [("plain.git", "plain.git"), ("project/.bare", "project")] {
        let bare = sandbox.root.join(folder);
        git(&sandbox.root, &["clone", "-q", "--bare", "my app", bare.to_str().unwrap()]);
        git(&bare, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let project = sandbox.root.join(project);
        let mut starts = vec![bare.clone()];
        if project != bare {
            fs::write(project.join(".git"), "gitdir: ./.bare\n").unwrap();
            starts.push(project.clone());
        }
        let path = sandbox.root.join(format!("{folder}-feature"));
        git(&bare, &["worktree", "add", "-q", "-b", "feature", path.to_str().unwrap()]);
        age(&path, 9);
        starts.push(path.clone());
        for start in starts {
            let repo = scan(&start, &Snapshot::default());
            assert_eq!(repo.path, project);
            assert_eq!(common_dir(&start).unwrap(), bare);
            assert_eq!(repo.worktrees.len(), 1);
            assert_eq!(repo.worktrees[0].path, path);
            assert_eq!(repo.worktrees[0].branch.as_deref(), Some("feature"));
            assert_eq!(repo.worktrees[0].status, Status::ProbablyDone);
        }
    }
}

#[test]
fn starts_from_anywhere_in_the_repository() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("linked");
    let deep = path.join("deep");
    fs::create_dir(&deep).unwrap();
    for start in [&sandbox.app, &path, &deep] {
        assert_eq!(common_dir(start).unwrap(), sandbox.app.join(".git"));
        let repo = scan(start, &Snapshot::default());
        assert_eq!(repo.path, sandbox.app);
        assert_eq!(repo.worktrees.len(), 1);
        assert_eq!(repo.worktrees[0].path, path);
    }
}

/// Two names for one would let two clean-ups run in it at the same time.
#[cfg(unix)]
#[test]
fn a_repository_has_one_name_however_it_is_reached() {
    let sandbox = Sandbox::new();
    let library = sandbox.root.join("library");
    git(&sandbox.root, &["clone", "-q", "my app", "library"]);
    git(&sandbox.app, &["submodule", "add", "-q", library.to_str().unwrap(), "part"]);
    let part = sandbox.app.join("part");
    for (repository, name) in [(&sandbox.app, "one"), (&part, "two")] {
        let path = sandbox.root.join(name);
        git(repository, &["worktree", "add", "-q", "-b", name, path.to_str().unwrap()]);
        // A link to the checkout, one to the worktree, and one around both.
        let links = ["checkout", "worktree", "around"]
            .map(|link| sandbox.root.join(name).with_extension(link));
        for (link, to) in links.iter().zip([repository, &path, &sandbox.root]) {
            std::os::unix::fs::symlink(to, link).unwrap();
        }
        let around = links[2].join(path.file_name().unwrap());
        for start in [&path, &links[0], &links[1], &around] {
            let repo = scan(start, &Snapshot::default());
            assert_eq!((&repo.path, &repo.worktrees[0].path), (repository, &path), "{start:?}");
        }
    }
}

#[test]
fn odd_names_survive() {
    let sandbox = Sandbox::new();
    let mut names = vec!["with space", "žluťoučký 木", "-dash"];
    if cfg!(unix) {
        names.push("new\nline");
        names.push("trailing\n");
    }
    for name in &names {
        let path = sandbox.worktree(name);
        fs::write(path.join(name), "").unwrap();
        age(&path, 9);
    }
    let found = sandbox.scan().worktrees;
    assert_eq!(found.len(), names.len());
    for worktree in found {
        assert!(names.iter().any(|name| worktree.path == sandbox.root.join(name)));
        assert!(names.contains(&worktree.name.as_str()));
        assert_is(&worktree, Status::Unknown, "1 uncommitted file, idle 9 days");
    }
}

#[test]
fn runs_nothing_that_the_repository_provides() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("trap");
    fs::write(path.join(".gitattributes"), "a.txt filter=one\nb.txt filter=two\n").unwrap();
    git(&path, &["add", "."]);
    git(&path, &["commit", "-q", "-m", "Set the trap"]);
    push(&path);

    let marker = |name: &str| sandbox.root.join(format!("ran-{name}"));
    let trap = |name: &str| {
        format!("echo ran > '{}'; exit 1; :", marker(name).to_str().unwrap().replace('\\', "/"))
    };
    git(&path, &["config", "extensions.worktreeConfig", "true"]);
    git(&path, &["config", "filter.one.clean", &trap("clean")]);
    git(&path, &["config", "filter.one.required", "true"]);
    git(&path, &["config", "--worktree", "filter.two.process", &trap("process")]);
    git(&path, &["config", "core.fsmonitor", &trap("fsmonitor")]);
    let hooks = sandbox.app.join(".git").join("hooks");
    fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-index-change");
    fs::write(&hook, format!("#!/bin/sh\n{}\n", trap("hook"))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }

    // Prove that the traps work, by looking the careless way. New times on
    // the files make git read them again. A failing filter may end git, so
    // each trap gets a turn without the ones before it.
    let names = ["clean", "process", "fsmonitor", "hook"];
    age(&path, 8);
    let mut careless = Vec::new();
    for filter in ["one", "two"] {
        let look = [&careless[..], &["update-index".into(), "--refresh".into()]].concat();
        try_git(&path, &look.iter().map(String::as_str).collect::<Vec<_>>());
        for off in ["clean=", "process=", "required=false"] {
            careless.extend(["-c".to_owned(), format!("filter.{filter}.{off}")]);
        }
    }
    careless.extend(["update-index".into(), "--refresh".into()]);
    git(&path, &careless.iter().map(String::as_str).collect::<Vec<_>>());
    for name in names {
        assert!(marker(name).exists(), "the {name} trap does not work");
        fs::remove_file(marker(name)).unwrap();
    }

    age(&path, 9);
    assert_is(&sandbox.only(), Status::ProbablyDone, "Clean and pushed, idle 9 days");
    for name in names {
        assert!(!marker(name).exists(), "the {name} trap was run");
    }
}

/// The settings are read once for all worktrees, which must not let one of them
/// bring a filter that nobody has seen.
#[test]
fn a_worktree_cannot_bring_filters_of_its_own() {
    type Set = fn(&Path, &Path, &str);
    let ways: [(&str, Set); 5] = [
        ("shared", |path, _, trap| {
            git(path, &["config", "filter.one.clean", trap]);
        }),
        ("own", |path, _, trap| {
            git(path, &["config", "extensions.worktreeConfig", "true"]);
            git(path, &["config", "--worktree", "filter.one.clean", trap]);
        }),
        ("branch", |path, _, trap| {
            git(path, &["checkout", "-q", "-b", "evil"]);
            git(path, &["config", "--file", "../extra", "filter.one.clean", trap]);
            git(path, &["config", "includeIf.onbranch:evil.path", "../../extra"]);
        }),
        // Git takes the settings from wherever this file leads.
        ("elsewhere", |path, app, trap| {
            let other = path.parent().unwrap().join("other.git");
            git(app, &["clone", "-q", "--bare", ".", other.to_str().unwrap()]);
            git(&other, &["config", "filter.one.clean", trap]);
            fs::write(git_dir(path).join("commondir"), other.to_str().unwrap()).unwrap();
        }),
        // Without the file, from the worktree's own git directory.
        ("alone", |path, app, trap| {
            let git_dir = git_dir(path);
            let info = git_dir.join("objects").join("info");
            fs::create_dir_all(&info).unwrap();
            fs::create_dir_all(git_dir.join("refs")).unwrap();
            let objects = app.join(".git").join("objects");
            fs::write(info.join("alternates"), objects.to_str().unwrap()).unwrap();
            fs::remove_file(git_dir.join("commondir")).unwrap();
            let config = git_dir.join("config");
            git(app, &["config", "--file", config.to_str().unwrap(), "filter.one.clean", trap]);
        }),
    ];
    for (name, set) in ways {
        let sandbox = Sandbox::new();
        fs::write(sandbox.app.join(".gitattributes"), "a.txt filter=one\n").unwrap();
        git(&sandbox.app, &["add", "."]);
        git(&sandbox.app, &["commit", "-q", "-m", "Set the trap"]);
        push(&sandbox.app);
        sandbox.worktree("other");
        let path = sandbox.worktree("trap");
        let marker = sandbox.root.join("ran");
        let trap = format!("echo ran > '{}'; cat", marker.to_str().unwrap().replace('\\', "/"));
        set(&path, &sandbox.app, &trap);

        // New times on the files make git read them again.
        set_time(&path.join("a.txt"), days_ago(8));
        try_git(&path, &["update-index", "--refresh"]);
        assert!(marker.exists(), "the {name} trap does not work");
        fs::remove_file(&marker).unwrap();
        set_time(&path.join("a.txt"), days_ago(9));
        assert_eq!(sandbox.scan().worktrees.len(), 2);
        assert!(!marker.exists(), "the {name} trap was run");
    }
}

/// One of them can have what only git should read, or a commit that is gone.
#[test]
fn every_worktree_gets_its_own_answers() {
    let sandbox = Sandbox::new();
    let names = ["ahead", "clean", "further", "hidden", "reset", "split"];
    let [ahead, _, further, hidden, reset, split] = names.map(|name| sandbox.worktree(name));
    commit(&ahead, "x\n");
    git(&further, &["checkout", "-q", "-b", "further"]);
    commit(&further, "y\n");
    commit(&further, "z\n");
    commit(&reset, "x\n");
    git(&reset, &["reset", "-q", "--hard", "HEAD^"]);
    git(&hidden, &["update-index", "--assume-unchanged", "a.txt"]);
    git(&split, &["update-index", "--split-index"]);
    for name in names {
        age(&sandbox.root.join(name), 9);
    }
    let reasons = |found: &[Worktree]| -> Vec<String> {
        found.iter().map(|worktree| worktree.reason.clone()).collect()
    };
    let expected = [
        "1 commit not pushed, idle 9 days",
        "Clean and pushed, idle 9 days",
        "2 commits not pushed, idle 9 days",
        "Git is set to ignore changes in 1 file",
        "1 commit left on no branch, idle 9 days",
        "Clean and pushed, idle 9 days",
    ];
    assert_eq!(reasons(&sandbox.scan().worktrees), expected);

    let broken = sandbox.worktree("a broken one");
    age(&broken, 9);
    let head = git_dir(&broken).join("HEAD");
    fs::write(&head, format!("{}\n", "12".repeat(20))).unwrap();
    set_time(&head, days_ago(9));
    let found = sandbox.scan().worktrees;
    assert_eq!(found[0].status, Status::Unknown);
    assert!(found[0].reason.starts_with("Could not read"), "{}", found[0].reason);
    assert_eq!(reasons(&found[1..]), expected);
}

#[test]
fn scanning_changes_nothing() {
    fn state(dir: &Path, found: &mut BTreeMap<PathBuf, (SystemTime, Vec<u8>)>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let is_dir = entry.file_type().unwrap().is_dir();
            let bytes = if is_dir { Vec::new() } else { fs::read(entry.path()).unwrap() };
            // Not the entry's own metadata, which Windows may serve stale.
            let time = fs::metadata(entry.path()).unwrap().modified().unwrap();
            found.insert(entry.path(), (time, bytes));
            if is_dir {
                state(&entry.path(), found);
            }
        }
    }
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("still");
    // The index now holds outdated times, which "git status" likes to correct.
    age(&path, 9);
    let (mut before, mut after) = (BTreeMap::new(), BTreeMap::new());
    state(&sandbox.root, &mut before);
    assert_eq!(sandbox.only().status, Status::ProbablyDone);
    state(&sandbox.root, &mut after);
    assert!(before == after);
    assert!(before.contains_key(&git_dir(&path).join("index")));
}

/// Merged two days ago.
fn pull_request(branch: &str, head: &str, base: &str) -> Merged {
    common::pull_request(branch, head, base, context().now - 2 * DAY as i64 * 1000)
}

impl Sandbox {
    fn only_with(&self, merged: &[Merged]) -> Worktree {
        self.only_among(&Snapshot::default(), merged)
    }

    fn only_among(&self, snapshot: &Snapshot, merged: &[Merged]) -> Worktree {
        let mut found = scan_with(&self.app, snapshot, &context(), merged).unwrap().worktrees;
        assert_eq!(found.len(), 1, "{found:#?}");
        found.remove(0)
    }
}

const MERGED: &str = "Pull request #12 was merged 2 days ago";

#[test]
fn a_merged_pull_request_with_every_commit_is_probably_done() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("merged");
    let base = git(&path, &["rev-parse", "HEAD"]);
    git(&path, &["checkout", "-q", "-b", "fix"]);
    commit(&path, "x\n");
    let first = git(&path, &["rev-parse", "HEAD"]);
    commit(&path, "y\n");
    let last = git(&path, &["rev-parse", "HEAD"]);
    let merged = [pull_request("fix", &last, &base)];

    // It changed just now and its remote branch is gone, as after a squash.
    let found = sandbox.only_with(&merged);
    assert_is(&found, Status::ProbablyDone, MERGED);
    assert_eq!(found.merged_pr.unwrap().number, 12);
    assert_eq!(found.unpushed_commits, Some(2));

    // Found by commit, whatever the branch is called or without one.
    git(&path, &["branch", "-m", "other"]);
    assert_is(&sandbox.only_with(&merged), Status::ProbablyDone, MERGED);
    git(&path, &["checkout", "-q", "--detach"]);
    assert_is(&sandbox.only_with(&merged), Status::ProbablyDone, MERGED);

    // Somebody pushed more to it from elsewhere.
    git(&path, &["checkout", "-q", "-B", "behind", &first]);
    assert_is(&sandbox.only_with(&merged), Status::ProbablyDone, MERGED);

    // One commit that is not in it.
    commit(&path, "z\n");
    let found = sandbox.only_with(&merged);
    assert_is(&found, Status::InUse, "Changed just now");
    assert_eq!(found.merged_pr, None);
    // The name alone says nothing.
    git(&path, &["branch", "-q", "-D", "other"]);
    git(&path, &["branch", "-m", "fix"]);
    assert_eq!(sandbox.only_with(&merged).merged_pr, None);
}

#[test]
fn a_pull_request_that_is_not_here_matches_only_by_its_last_commit() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("merged");
    let start = git(&path, &["rev-parse", "HEAD"]);
    commit(&path, "x\n");
    let head = git(&path, &["rev-parse", "HEAD"]);
    let nowhere = "1234567890".repeat(4);
    assert_eq!(sandbox.only_with(&[pull_request("fix", &nowhere, &start)]).merged_pr, None);
    let merged = [pull_request("fix", &nowhere, &nowhere), pull_request("fix", &head, &nowhere)];
    assert_is(&sandbox.only_with(&merged), Status::ProbablyDone, MERGED);

    // Without the base, an older commit proves nothing.
    commit(&path, "y\n");
    let head = git(&path, &["rev-parse", "HEAD"]);
    git(&path, &["checkout", "-q", "HEAD^"]);
    assert_eq!(sandbox.only_with(&[pull_request("fix", &head, &nowhere)]).merged_pr, None);
    assert!(sandbox.only_with(&[pull_request("fix", &head, &start)]).merged_pr.is_some());
}

#[test]
fn a_fresh_worktree_is_not_merged() {
    let sandbox = Sandbox::new();
    let start = git(&sandbox.app, &["rev-parse", "HEAD"]);
    // The pull request also took in a newer commit of the main branch, which
    // GitHub's idea of the base can lag behind.
    commit(&sandbox.app, "newer\n");
    push(&sandbox.app);
    let newer = git(&sandbox.app, &["rev-parse", "HEAD"]);
    git(&sandbox.app, &["checkout", "-q", "-b", "fix", &start]);
    fs::write(sandbox.app.join("b.txt"), "fix\n").unwrap();
    git(&sandbox.app, &["commit", "-q", "-a", "-m", "Fix"]);
    git(&sandbox.app, &["merge", "-q", "--no-edit", &newer]);
    let head = git(&sandbox.app, &["rev-parse", "HEAD"]);
    let merged = [pull_request("fix", &head, &start)];
    git(&sandbox.app, &["checkout", "-q", "main"]);
    git(&sandbox.app, &["merge", "-q", "--no-ff", "--no-edit", "fix"]);
    push(&sandbox.app);

    let path = sandbox.worktree("fresh");
    for commit in [&start, &newer, &"origin/main".to_owned()] {
        git(&path, &["checkout", "-q", commit]);
        let found = sandbox.only_with(&merged);
        assert_is(&found, Status::InUse, "Changed just now");
        assert_eq!(found.merged_pr, None);
    }
    // Its own commits are also on the main branch now, but on the side.
    git(&path, &["checkout", "-q", &head]);
    assert_is(&sandbox.only_with(&merged), Status::ProbablyDone, MERGED);
    git(&path, &["checkout", "-q", &format!("{head}^")]);
    assert_is(&sandbox.only_with(&merged), Status::ProbablyDone, MERGED);

    // Pushed straight to the main branch, the commit is an ordinary one.
    git(&path, &["update-ref", "refs/remotes/origin/main", &head]);
    git(&path, &["checkout", "-q", &head]);
    assert_eq!(sandbox.only_with(&merged).merged_pr, None);
    git(&path, &["checkout", "-q", "--ignore-other-worktrees", "fix"]);
    assert_is(&sandbox.only_with(&merged), Status::ProbablyDone, MERGED);
}

#[test]
fn every_base_branch_is_looked_at_on_its_own() {
    let sandbox = Sandbox::new();
    let start = git(&sandbox.app, &["rev-parse", "HEAD"]);
    git(&sandbox.app, &["update-ref", "refs/remotes/origin/next", "HEAD"]);
    commit(&sandbox.app, "newer\n");
    push(&sandbox.app);
    let path = sandbox.worktree("fresh");
    commit(&sandbox.app, "fix\n");
    let head = git(&sandbox.app, &["rev-parse", "HEAD"]);

    // It was the newest commit of "main", but never of "next".
    let to = |number: u64, base_branch: &str| {
        let mut merged = pull_request("fix", &head, &start);
        merged.pull_request.number = number;
        Merged { base_branch: base_branch.into(), ..merged }
    };
    let number = |merged: &[Merged]| sandbox.only_with(merged).merged_pr.map(|pr| pr.number);
    assert_eq!(number(&[to(1, "main"), to(2, "main")]), None);
    assert_eq!(number(&[to(1, "main"), to(2, "next"), to(3, "next")]), Some(2));
    // Nothing is known about a branch that is not here.
    assert_eq!(number(&[to(1, "gone"), to(2, "main")]), None);
    assert_eq!(number(&[to(1, "gone"), to(2, "next")]), Some(2));

    // The base already had it.
    let newer = git(&path, &["rev-parse", "HEAD"]);
    let had_it = Merged { base_branch: "next".into(), ..pull_request("fix", &head, &newer) };
    assert_eq!(number(&[had_it]), None);
}

#[test]
fn a_broken_pull_request_does_not_hide_another() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("behind");
    let start = git(&path, &["rev-parse", "HEAD"]);
    commit(&path, "lost\n");
    let lost = git(&path, &["rev-parse", "HEAD"]);
    commit(&path, "broken\n");
    let broken = git(&path, &["rev-parse", "HEAD"]);
    git(&path, &["checkout", "-q", "--detach", &start]);
    commit(&path, "x\n");
    let first = git(&path, &["rev-parse", "HEAD"]);
    commit(&path, "y\n");
    let last = git(&path, &["rev-parse", "HEAD"]);
    git(&path, &["checkout", "-q", "--detach", &first]);

    let app = Git::open(&sandbox.app).unwrap();
    let nowhere = "1234567890".repeat(4);
    let which = |commit: &str, commits: &[&str]| {
        let mut found: Vec<_> = app.which_have(commit, commits)?.into_iter().collect();
        found.sort();
        Ok::<_, String>(found)
    };
    let sorted = |ids: &[&String]| {
        let mut ids: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
        ids.sort();
        Ok(ids)
    };
    assert_eq!(which(&first, &[&start, &first, &last, &broken]), sorted(&[&first, &last]));
    assert_eq!(which(&first, &[&nowhere, &last]), sorted(&[&first, &last]));
    assert_eq!(which(&first, &[&nowhere]), sorted(&[&first]));

    // Moved, because Windows does not like to delete what is read-only.
    let object = sandbox.app.join(".git/objects").join(&lost[..2]).join(&lost[2..]);
    fs::rename(object, sandbox.root.join("lost")).unwrap();
    assert!(app.which_have(&first, &[&broken, &last]).is_err());
    let merged = [pull_request("other", &broken, &start), pull_request("fix", &last, &start)];
    assert!(sandbox.only_with(&merged).merged_pr.is_some());
    assert_eq!(sandbox.only_with(&merged[..1]).merged_pr, None);
}

/// Compares with an answer that is worked out here, from the parents alone.
#[test]
fn merged_pull_requests_are_found_in_any_history() {
    // Always the same numbers, so that a failure can be repeated.
    let mut state = 7_u64;
    let mut random = move |below: usize| {
        state =
            state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    let (mut found, mut not_found) = (0, 0);
    for round in 0..6 {
        let sandbox = Sandbox::new();
        // Two long-lived branches, and pull requests to either of them.
        let mut parents: Vec<Vec<usize>> = vec![vec![]];
        let mut lines = [vec![0], vec![0]];
        let mut pulls = Vec::new();
        for _ in 0..14 {
            let to = random(2);
            let tip = *lines[to].last().unwrap();
            let start = lines[to][random(lines[to].len())];
            let mut head = start;
            for _ in 0..random(4) {
                // Sometimes it takes in what is new on the other branch.
                let other = *lines[1 - to].last().unwrap();
                let merges = random(4) == 0 && other != head;
                parents.push(if merges { vec![head, other] } else { vec![head] });
                head = parents.len() - 1;
            }
            // Merged with a merge commit, or squashed.
            let merges = random(2) == 0 && head != tip;
            parents.push(if merges { vec![tip, head] } else { vec![tip] });
            // GitHub's idea of the base can lag behind.
            pulls.push((head, if random(3) == 0 { start } else { tip }, to));
            lines[to].push(parents.len() - 1);
        }
        let ids = import(&sandbox.app, &parents, round % 2 == 1, &mut random);
        for (name, line) in ["main", "next"].iter().zip(&lines) {
            let tip = &ids[*line.last().unwrap()];
            git(&sandbox.app, &["update-ref", &format!("refs/remotes/origin/{name}"), tip]);
        }
        if round % 3 == 2 {
            // A shallow clone: history ends at some commits.
            let cut: Vec<usize> = (0..3).map(|_| random(ids.len())).collect();
            let text: String = cut.iter().map(|commit| format!("{}\n", ids[*commit])).collect();
            fs::write(sandbox.app.join(".git/shallow"), text).unwrap();
            cut.into_iter().for_each(|commit| parents[commit].clear());
        }
        let history = |of: usize| {
            let (mut seen, mut next) = (BTreeSet::new(), vec![of]);
            while let Some(commit) = next.pop() {
                if seen.insert(commit) {
                    next.extend(&parents[commit]);
                }
            }
            seen
        };
        let histories: Vec<_> = (0..ids.len()).map(history).collect();
        let tips = lines.map(|line| {
            let next = |commit: &usize| parents[*commit].first().copied();
            std::iter::successors(line.last().copied(), next).collect::<BTreeSet<_>>()
        });

        let nowhere = "1234567890".repeat(4);
        let mut merged = Vec::new();
        for (number, (head, base, to)) in pulls.iter().enumerate() {
            // Some are not in this repository.
            let head = if number == 3 { &nowhere } else { &ids[*head] };
            let base = if number == 5 { &nowhere } else { &ids[*base] };
            let mut pr = pull_request(&format!("pr{number}"), head, base);
            pr.pull_request.number = number as u64;
            merged.push(Merged { base_branch: ["main", "next"][*to].into(), ..pr });
        }

        let app = Git::open(&sandbox.app).unwrap();
        let mut wanted: Vec<&str> = ids.iter().map(String::as_str).collect();
        wanted.push(&nowhere);
        for _ in 0..4 {
            let commit = random(ids.len());
            let having = (0..ids.len()).filter(|other| histories[*other].contains(&commit));
            let having: HashSet<String> = having.map(|other| ids[other].clone()).collect();
            assert_eq!(app.which_have(&ids[commit], &wanted), Ok(having), "round {round}");
        }

        let mut expected = BTreeMap::new();
        for number in 0..4 {
            let commit = random(ids.len());
            let path = sandbox.root.join(format!("w{number}"));
            let place = path.to_str().unwrap();
            // Half of them have the branch of a pull request, maybe another one.
            let branch = (number % 2 == 0).then(|| number + random(2));
            let name = branch.map(|branch| format!("pr{branch}"));
            let how = name.as_ref().map_or(vec!["--detach"], |name| vec!["-b", name]);
            let args = [&["worktree", "add", "-q"], &how[..], &[place, &ids[commit]]].concat();
            git(&sandbox.app, &args);

            let same = |pull: &usize| branch == Some(*pull);
            let is_head = |pull: &usize| *pull != 3 && pulls[*pull].0 == commit;
            let ordinary = |pull: &usize| tips[pulls[*pull].2].contains(&commit);
            let holds = |pull: &usize| {
                let (head, base, _) = pulls[*pull];
                let known = ![3, 5].contains(pull);
                known && histories[head].contains(&commit) && !histories[base].contains(&commit)
            };
            let mut all: Vec<usize> = (0..pulls.len()).collect();
            let by_name = all.iter().copied().find(|pull| is_head(pull) && same(pull));
            let by_head = all.iter().copied().find(|pull| is_head(pull) && !ordinary(pull));
            all.sort_by_key(|pull| !same(pull));
            let by_history = all.into_iter().find(|pull| holds(pull) && !ordinary(pull));
            let pull = by_name.or(by_head).or(by_history);
            if pull.is_some() {
                found += 1
            } else {
                not_found += 1
            }
            expected.insert(path, pull.map(|pull| pull as u64));
        }
        let worktrees =
            scan_with(&sandbox.app, &Snapshot::default(), &context(), &merged).unwrap().worktrees;
        for worktree in worktrees {
            let answer = worktree.merged_pr.map(|pr| pr.number);
            // Git itself can overlook a commit when dates are wrong. That may
            // hide a pull request, but never name one that is not proved.
            if answer.is_some() || round % 2 == 0 {
                assert_eq!(answer, expected[&worktree.path], "round {round}");
            }
        }
    }
    assert!(found >= 5 && not_found >= 5, "{found} found, {not_found} not");
}

/// Makes empty commits with these parents, all with one git command.
fn import(
    dir: &Path,
    parents: &[Vec<usize>],
    wrong_dates: bool,
    random: &mut impl FnMut(usize) -> usize,
) -> Vec<String> {
    let mut text = String::new();
    for (commit, parents) in parents.iter().enumerate() {
        let late = if wrong_dates && random(4) == 0 { random(9000) } else { 0 };
        let date = 1_700_000_000 + commit * 60 + late;
        let parents = parents.iter().enumerate().map(|(index, parent)| {
            format!("{} :{}\n", if index == 0 { "from" } else { "merge" }, parent + 1)
        });
        // The number goes into the message, so that no two are the same.
        text += &format!(
            "reset refs/made\ncommit refs/made\nmark :{}\ncommitter T <t@example.invalid> {date} +0000\n\
             data {}\n{commit}\n{}\n",
            commit + 1,
            commit.to_string().len(),
            parents.collect::<String>(),
        );
    }
    fs::write(dir.join("import"), text).unwrap();
    let imported = Command::new("git")
        .current_dir(dir)
        .args(["fast-import", "--quiet", "--export-marks=marks"])
        .stdin(File::open(dir.join("import")).unwrap())
        .status()
        .unwrap();
    assert!(imported.success());
    let marks = fs::read_to_string(dir.join("marks")).unwrap();
    let marks = marks.lines().map(|line| line.trim_start_matches(':').split_once(' ').unwrap());
    let marks: BTreeMap<usize, &str> =
        marks.map(|(mark, id)| (mark.parse().unwrap(), id)).collect();
    marks.into_values().map(str::to_owned).collect()
}

#[test]
fn a_merged_pull_request_does_not_cover_other_work() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("merged");
    let base = git(&path, &["rev-parse", "HEAD"]);
    commit(&path, "left\n");
    git(&path, &["checkout", "-q", "-b", "fix", &base]);
    commit(&path, "x\n");
    let merged = [pull_request("fix", &git(&path, &["rev-parse", "HEAD"]), &base)];
    age(&path, 9);
    let left = "1 commit left on no branch, idle 9 days";
    assert_is(&sandbox.only_with(&merged), Status::Unknown, left);

    fs::write(path.join("new"), "").unwrap();
    let both = format!("{MERGED}, but it has 1 uncommitted file");
    assert_is(&sandbox.only_with(&merged), Status::Unknown, &both);
}

#[test]
fn only_what_somebody_has_open_keeps_a_merged_worktree() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("merged");
    let base = git(&path, &["rev-parse", "HEAD"]);
    commit(&path, "x\n");
    let merged = [pull_request("fix", &git(&path, &["rev-parse", "HEAD"]), &base)];
    let run = |pid: u32, parent: u32, name: &str| RawProcess {
        pid,
        parent_pid: Some(parent),
        name: name.into(),
        args: vec![name.into(), "server.js".into()],
        cwd: Some(path.clone()),
        started_at: Some(context().now - 3_600_000),
        ..RawProcess::default()
    };
    let expect = |processes: Vec<RawProcess>, status: Status, reason: &str| {
        let snapshot = Snapshot { processes, ..Snapshot::default() };
        assert_is(&sandbox.only_among(&snapshot, &merged), status, reason);
    };
    // Its parent has exited, so the first process took it in.
    expect(vec![run(70, 1, "node")], Status::ProbablyDone, MERGED);
    let shell = || RawProcess { args: vec!["zsh".into()], ..run(60, 1, "zsh") };
    let terminal = RawProcess { cwd: None, ..run(50, 1, "ghostty") };
    let in_terminal = RawProcess { parent_pid: Some(50), ..shell() };
    let open = vec![terminal, in_terminal, run(70, 60, "node")];
    expect(open, Status::InUse, "node is open in it");
    expect(vec![shell(), run(70, 60, "node")], Status::InUse, "zsh is open in it");
    expect(vec![shell(), run(70, 1, "node")], Status::InUse, "zsh is open in it");
    expect(vec![run(60, 1, "vim"), run(70, 1, "node")], Status::InUse, "vim is open in it");
    // Somebody set these up to keep running.
    let service = RawProcess { service: Some(true), ..run(70, 1, "node") };
    expect(vec![service], Status::InUse, "node is open in it");
    let pm2 = RawProcess {
        args: vec!["PM2 v5: God Daemon (/home/me/.pm2)".into()],
        cwd: None,
        ..run(50, 1, "PM2")
    };
    expect(vec![pm2, run(70, 50, "node")], Status::InUse, "node is open in it");
    let agent = run(80, 70, "claude");
    expect(vec![run(70, 1, "node"), agent], Status::InUse, "Claude Code is open in it");
}

#[test]
fn a_missing_folder_can_leave_an_operation_behind() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("gone");
    let head = git(&path, &["rev-parse", "HEAD"]);
    fs::write(git_dir(&path).join("MERGE_HEAD"), head + "\n").unwrap();
    fs::remove_dir_all(&path).unwrap();
    assert_is(&sandbox.only(), Status::Unknown, "Folder is gone, with an unfinished merge");
}

#[test]
fn a_file_older_than_1970_is_fine() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("old");
    fs::write(path.join("a.txt"), "changed\n").unwrap();
    age(&path, 9);
    set_time(&path.join("a.txt"), UNIX_EPOCH - Duration::from_secs(DAY));
    assert_is(&sandbox.only(), Status::Unknown, "1 uncommitted file, idle 9 days");
}

#[test]
fn too_many_changes_are_not_dated() {
    let sandbox = Sandbox::new();
    let path = sandbox.worktree("many");
    for n in 0..5_001 {
        fs::write(path.join(n.to_string()), "").unwrap();
    }
    age(&path, 9);
    let found = sandbox.only();
    assert_eq!((found.status, found.untracked_files), (Status::Unknown, Some(5_001)));
    assert_eq!(found.last_activity_at, None);
}

#[cfg(unix)]
#[test]
fn a_closed_folder_is_unknown() {
    use std::os::unix::fs::PermissionsExt;

    let sandbox = Sandbox::new();
    let outer = sandbox.root.join("outer");
    fs::create_dir(&outer).unwrap();
    let path = sandbox.worktree("outer/closed");
    age(&path, 9);
    fs::set_permissions(&outer, fs::Permissions::from_mode(0o000)).unwrap();
    // The administrator may read it anyway.
    let readable = fs::metadata(&path).is_ok();
    let found = sandbox.only();
    fs::set_permissions(&outer, fs::Permissions::from_mode(0o700)).unwrap();
    if !readable {
        assert_eq!(found.status, Status::Unknown);
        assert!(found.reason.starts_with("Could not open the folder"), "{}", found.reason);
        assert!(!found.folder_missing);
    }
}

#[test]
fn no_branches_means_no_answer() {
    let sandbox = Sandbox::new();
    let head = git(&sandbox.app, &["rev-parse", "HEAD"]);
    let app = Git::open(&sandbox.app).unwrap();
    assert_eq!(app.was_tip_of(&head, &["refs/heads/none"]), Ok(None));
    assert_eq!(app.was_tip_of(&head, &["refs/heads/main"]), Ok(Some(true)));
}
