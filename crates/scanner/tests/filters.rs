//! The person's own git filters, such as Git LFS. They come from the global
//! settings, which are shared by a whole process, so this test is alone here.

#[allow(dead_code, reason = "only the calls of git are needed here")]
mod common;

use std::{
    fs::{self, File},
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use leftovers::{
    Context,
    git::Git,
    github::Connection,
    model::{Limits, Status, Worktree},
    paths::normalize,
    processes::Snapshot,
    worktrees::scan_repo,
};

use common::git;

const DAY: u64 = 24 * 60 * 60;

/// What Git LFS keeps for a file with the line "hello".
const POINTER: &str = "version https://git-lfs.github.com/spec/v1
oid sha256:5891b5b522d5df086d0ff0b110fbd9d21bb4fc7163af34d08286a2e846f6be03
size 6
";

/// Names and contents.
type Files = &'static [(&'static str, &'static str)];

fn scan(app: &Path) -> Vec<Worktree> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
    // Nothing is too recent for this.
    let now = now + 9 * DAY as i64 * 1000;
    let context = Context { now, limits: Limits::default(), github: false };
    scan_repo(app, &Snapshot::default(), &context, &Connection::default()).unwrap().worktrees
}

#[test]
fn the_persons_filters_do_not_run_and_are_not_needed_for_lfs() {
    let dir = tempfile::tempdir().unwrap();
    let root = normalize(dir.path());
    let global = root.join("global");
    fs::write(&global, "").unwrap();
    // SAFETY: the only test here, and nothing else has started yet.
    unsafe {
        std::env::set_var("GIT_CONFIG_GLOBAL", &global);
        std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
    }
    let app = root.join("app");
    fs::create_dir(&app).unwrap();
    git(&app, &["init", "-q", "-b", "main"]);
    git(&app, &["config", "core.autocrlf", "false"]);
    fs::write(app.join(".gitattributes"), "*.bin filter=lfs -text\n*.nb filter=strip\n").unwrap();
    fs::write(app.join("big.bin"), POINTER).unwrap();
    fs::write(app.join("a.nb"), "stripped\n").unwrap();
    fs::write(app.join("a.txt"), "one\n").unwrap();
    git(&app, &["add", "."]);
    git(&app, &["commit", "-q", "-m", "First"]);
    git(&app, &["remote", "add", "origin", "https://example.invalid/app.git"]);
    git(&app, &["update-ref", "refs/remotes/origin/main", "HEAD"]);

    let add = |name: &str| {
        let path = root.join(name);
        git(&app, &["worktree", "add", "-q", "--detach", path.to_str().unwrap()]);
    };
    // As it is without Git LFS, or when it was told to leave out the files.
    add("bare");

    let marker = root.join("ran");
    let ran =
        format!("echo x >> '{}'; cat > /dev/null", marker.to_str().unwrap().replace('\\', "/"));
    let set = |key: &str, value: &str| {
        git(&root, &["config", "--file", global.to_str().unwrap(), key, value]);
    };
    let pointer = POINTER.replace('\n', "\\n");
    set("filter.lfs.clean", &format!("{ran}; printf '{pointer}'"));
    set("filter.lfs.smudge", &format!("{ran}; echo hello"));
    set("filter.lfs.required", "true");
    set("filter.strip.clean", &format!("{ran}; echo stripped"));

    let worktrees: [(&str, Files, &str); 5] = [
        ("bare", &[("big.bin", POINTER)], "Clean and pushed, idle 9 days"),
        ("done", &[("big.bin", "hello\n")], "Clean and pushed, idle 9 days"),
        ("edited", &[("big.bin", "hellO\n")], "1 uncommitted file, idle 9 days"),
        ("mixed", &[("a.nb", "x\n"), ("a.txt", "x\n")], "1 uncommitted file, idle 9 days"),
        ("unclear", &[("a.nb", "x\n")], "Could not compare 1 file without a git filter"),
    ];
    for (name, files, _) in worktrees {
        if name != "bare" {
            add(name);
        }
        for (name, contents) in
            files.iter().map(|(file, contents)| (root.join(name).join(file), contents))
        {
            fs::write(&name, contents).unwrap();
            // A new time makes git read it again.
            let time = SystemTime::now() - Duration::from_secs(1000);
            File::options().write(true).open(&name).unwrap().set_modified(time).unwrap();
        }
    }
    assert!(marker.exists(), "the filters do not work");
    fs::remove_file(&marker).unwrap();

    let found = scan(&app);
    let reasons: Vec<(&str, &str)> =
        found.iter().map(|found| (found.name.as_str(), found.reason.as_str())).collect();
    assert_eq!(reasons, worktrees.map(|(name, _, reason)| (name, reason)));
    assert_eq!(found[1].status, Status::ProbablyDone);
    // None, because nobody knows. Zero would allow a cleanup.
    assert_eq!((found[4].status, found[4].changed_files), (Status::Unknown, None));
    assert!(!marker.exists(), "a filter was run");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = root.join("done").join("big.bin");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(scan(&app)[1].reason, "1 uncommitted file, idle 9 days");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
    }

    let remove = |name: &str| {
        let path = root.join(name);
        let at = [app.to_str().unwrap(), path.to_str().unwrap()];
        let args = ["-C", at[0], "worktree", "remove", at[1]].map(str::to_owned);
        Git::open(&path).unwrap().change(&args)
    };
    // git-lfs would run a program that the repository names, so git has to do
    // without it, and then refuses.
    git(&app, &["config", "lfs.extension.evil.clean", "evil"]);
    let refused = remove("done").unwrap_err();
    assert!(refused.contains("modified"), "{refused}");
    assert!(!marker.exists(), "a filter was run");
    git(&app, &["config", "--unset", "lfs.extension.evil.clean"]);
    // Git asks the filter whether the file changed, and so removes it.
    remove("done").unwrap();
    assert!(marker.exists());
    assert!(!root.join("done").exists());
}
