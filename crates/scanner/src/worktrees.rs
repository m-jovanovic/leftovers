//! Reads a repository's linked worktrees and decides their status.

use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use crate::{
    Context, agents,
    git::{self, Entry, Git},
    in_parallel,
    model::{Status, Worktree},
    paths::{contains, normalize},
    processes::{RawProcess, Snapshot},
};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Something that changed this recently is in use, whatever the limits say.
const RECENT: i64 = DAY;

/// How far ahead of our clock a file time may be and still mean "just now".
const CLOCK_SLACK: i64 = 5 * MINUTE;

/// How many changed files to read the time of.
const MAX_TIMES: usize = 5_000;

#[derive(Debug)]
pub struct Repo {
    /// Normalized; identifies the repository.
    pub common_dir: PathBuf,
    /// Normalized path of the main checkout, or of the repository if bare.
    pub path: PathBuf,
    pub worktrees: Vec<Worktree>,
    pub warnings: Vec<String>,
}

/// Finds which repository `dir` belongs to, cheaply: its normalized common
/// git directory. Used to drop duplicates before the real scan.
pub fn common_dir(dir: &Path) -> Result<PathBuf, String> {
    git::common_dir(dir)
}

pub fn scan_repo(dir: &Path, snapshot: &Snapshot, ctx: &Context) -> Result<Repo, String> {
    let common_dir = git::common_dir(dir)?;
    let mut entries = git::worktree_list(dir)?;
    for entry in &mut entries {
        entry.path = normalize(&entry.path);
    }
    let main = entries.remove(0);
    let path = project_path(dir, &main, &common_dir);

    let mut seen = HashSet::from([path.clone()]);
    entries.retain(|entry| seen.insert(entry.path.clone()));
    entries.sort_by(|a, b| a.path.cmp(&b.path));

    let mut warnings = Vec::new();
    let has_remote_branches = !entries.is_empty()
        && Git::open(dir).and_then(|git| git.has_remote_branches()).unwrap_or_else(|error| {
            warnings
                .push(format!("Could not read the remote branches of {}: {error}", path.display()));
            false
        });

    let paths: Vec<&Path> = entries.iter().map(|entry| entry.path.as_path()).collect();
    let mut inside: Vec<Vec<&RawProcess>> = vec![Vec::new(); entries.len()];
    for process in &snapshot.processes {
        if process.pid != std::process::id()
            && let Some(cwd) = &process.cwd
            && let Some(index) = innermost(&paths, cwd)
        {
            inside[index].push(process);
        }
    }

    let work: Vec<_> = entries.iter().zip(&inside).collect();
    let worktrees = in_parallel(&work, |(entry, processes)| {
        let mut facts = look_at(entry, &common_dir, has_remote_branches);
        facts.open_in = most_telling(processes);
        facts.holds_worktree = paths
            .iter()
            .any(|other| *other != entry.path && contains(&entry.path, other) && other.exists());
        facts.holds_repository = contains(&entry.path, &common_dir);
        describe(entry, &path, facts, ctx)
    });
    Ok(Repo { common_dir, path, worktrees, warnings })
}

/// Git names the main checkout after the repository's folder, which is not
/// what people call the project when that folder is tucked away.
fn project_path(dir: &Path, main: &Entry, common_dir: &Path) -> PathBuf {
    if main.bare {
        // A bare repository in "app/.bare", with the worktrees next to it.
        let hidden = main.path.file_name().is_some_and(|name| name == ".bare" || name == ".git");
        return match main.path.parent() {
            Some(parent) if hidden => parent.to_path_buf(),
            _ => main.path.clone(),
        };
    }
    if main.path != common_dir {
        return main.path.clone();
    }
    // A submodule, or a checkout made with --separate-git-dir.
    [dir, common_dir]
        .into_iter()
        .filter(|dir| git::git_dir(dir).is_ok_and(|found| found == common_dir))
        .find_map(|dir| git::top_level(dir).ok())
        .unwrap_or_else(|| main.path.clone())
}

/// The deepest of `paths` that holds `cwd`.
fn innermost(paths: &[&Path], cwd: &Path) -> Option<usize> {
    (0..paths.len())
        .filter(|index| contains(paths[*index], cwd))
        .max_by_key(|index| paths[*index].components().count())
}

/// Everything the status rules look at.
#[derive(Debug, Clone, Default)]
struct Facts {
    /// The program that is running inside.
    open_in: Option<String>,
    /// Newest sign of activity. `None` when that cannot be told.
    last_activity: Option<i64>,
    folder_missing: bool,
    changed: Option<u32>,
    untracked: Option<u32>,
    unpushed: Option<u32>,
    /// Commits that only the history of this worktree still leads to.
    left: Option<u32>,
    no_commits: bool,
    no_remote: bool,
    locked: bool,
    lock_reason: Option<String>,
    /// An unfinished operation, such as "rebase".
    unfinished: Option<&'static str>,
    /// Files that git was told not to report changes in.
    unwatched: u32,
    submodules: bool,
    holds_worktree: bool,
    holds_repository: bool,
    /// The first thing that could not be read.
    problem: Option<String>,
}

impl Facts {
    fn note<T>(&mut self, what: &str, result: Result<T, String>) -> Option<T> {
        result
            .map_err(|error| {
                self.problem.get_or_insert(format!("Could not read {what}: {error}"));
            })
            .ok()
    }
}

fn look_at(entry: &Entry, common_dir: &Path, has_remote_branches: bool) -> Facts {
    let mut facts = Facts {
        locked: entry.locked,
        lock_reason: entry.lock_reason.clone(),
        no_commits: entry.head.is_none(),
        no_remote: !has_remote_branches,
        ..Facts::default()
    };
    let folder = match fs::metadata(&entry.path) {
        Ok(folder) if folder.is_dir() => folder,
        Err(error) if !is_gone(&error) => {
            facts.problem = Some(format!("Could not open the folder: {error}"));
            return facts;
        }
        _ => {
            facts.folder_missing = true;
            return facts;
        }
    };
    let Some(git_dir) = facts.note("it", own_git_dir(&entry.path, common_dir)) else {
        return facts;
    };
    let Some(git) = facts.note("its git settings", Git::open(&entry.path)) else { return facts };

    // Git before 2.31 does not list locks.
    facts.locked |= git_dir.join("locked").exists();
    facts.unfinished = unfinished(&git_dir);
    facts.no_remote |= !git.has_remote();
    if !facts.no_remote && !facts.no_commits {
        facts.unpushed = facts.note("which commits are pushed", git.unpushed_commits());
        if facts.unpushed == Some(0) {
            facts.left = facts.note("which commits it had before", git.left_commits());
        }
    }

    let changes = facts.note("its changes", git.changes());
    facts.changed = changes.as_ref().map(|found| found.changed.len() as u32);
    facts.untracked = changes.as_ref().map(|found| found.untracked.len() as u32);
    let changes = changes.unwrap_or_default();

    if let Some(blind) = facts.note("its list of files", git.blind_spots()) {
        // A skipped file that is not there has nothing to lose.
        let on_disk = |path: &&PathBuf| {
            !fs::symlink_metadata(entry.path.join(path)).is_err_and(|error| is_gone(&error))
        };
        facts.unwatched =
            (blind.assumed.len() + blind.skipped.iter().filter(on_disk).count()) as u32;
        // Submodules of another branch leave their repositories here.
        facts.submodules = blind.submodules || git_dir.join("modules").exists();
    }

    let files: Vec<&PathBuf> = changes.changed.iter().chain(&changes.untracked).collect();
    let activity = last_activity(&folder, &entry.path, &git_dir, &git, &files);
    facts.last_activity = facts.note("when it last changed", activity);
    facts
}

/// The git directory of the worktree at `path`, after making sure that it is
/// this repository's. When its `.git` file is lost, git would look further up
/// and answer for whatever checkout is around it.
fn own_git_dir(path: &Path, common_dir: &Path) -> Result<PathBuf, String> {
    let git_dir = git::git_dir(path)?;
    let ours = git_dir.parent() == Some(&normalize(&common_dir.join("worktrees")));
    if ours && git::top_level(path)? == path {
        Ok(git_dir)
    } else {
        Err("the folder is no longer linked to this repository".into())
    }
}

fn unfinished(git_dir: &Path) -> Option<&'static str> {
    [
        ("rebase-merge", "rebase"),
        // From "git am".
        ("rebase-apply/applying", "patch"),
        ("rebase-apply", "rebase"),
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("sequencer", "cherry-pick or revert"),
        ("BISECT_LOG", "bisect"),
    ]
    .into_iter()
    .find(|(file, _)| git_dir.join(file).exists())
    .map(|(_, name)| name)
}

/// The newest time that tells of work in the worktree. An error means that
/// something newer may have been missed.
fn last_activity(
    folder: &fs::Metadata,
    path: &Path,
    git_dir: &Path,
    git: &Git,
    files: &[&PathBuf],
) -> Result<i64, String> {
    let time = |found: io::Result<fs::Metadata>| found.and_then(|file| modified(&file));
    let explain = |error: io::Error| error.to_string();

    let mut newest = modified(folder).map_err(explain)?;
    newest = newest.max(time(fs::metadata(git_dir.join("HEAD"))).map_err(explain)?);
    // Rewritten by every commit and checkout; which one depends on how the
    // repository stores its branches.
    let history = [git_dir.join("logs").join("HEAD"), git_dir.join("reftable").join("tables.list")];
    let mut has_history = false;
    for file in history {
        match time(fs::metadata(file)) {
            Ok(moved) => {
                newest = newest.max(moved);
                has_history = true;
            }
            Err(error) if is_gone(&error) => {}
            Err(error) => return Err(explain(error)),
        }
    }
    // With reflogs on, none means that nothing was committed or checked out
    // here yet.
    if !has_history && !git.keeps_reflogs() {
        return Err("git keeps no history of it".into());
    }
    for file in files.iter().take(MAX_TIMES) {
        let file = path.join(file);
        let mut found = time(fs::symlink_metadata(&file));
        if let (Err(error), Some(parent)) = (&found, file.parent())
            && is_gone(error)
        {
            // Deleted, which changes the folder it was in.
            found = time(fs::metadata(parent));
        }
        match found {
            Ok(changed) => newest = newest.max(changed),
            // The folder is deleted too.
            Err(error) if is_gone(&error) => {}
            Err(error) => return Err(explain(error)),
        }
    }
    if files.len() > MAX_TIMES {
        return Err("too many changed files".into());
    }
    Ok(newest)
}

fn modified(file: &fs::Metadata) -> io::Result<i64> {
    Ok(match file.modified()?.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_millis() as i64,
        Err(before) => -(before.duration().as_millis() as i64),
    })
}

fn is_gone(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

fn describe(entry: &Entry, project: &Path, facts: Facts, ctx: &Context) -> Worktree {
    let (status, reason) = decide(&facts, ctx);
    Worktree {
        name: name(&entry.path, project),
        path: entry.path.clone(),
        branch: entry.branch.clone(),
        head: entry.head.as_ref().map(|id| id.chars().take(7).collect()),
        agent: agents::from_path(&entry.path),
        status,
        reason,
        // A time in the future says nothing about when it was.
        last_activity_at: facts
            .last_activity
            .filter(|at| *at <= ctx.now + CLOCK_SLACK)
            .map(|at| at.min(ctx.now)),
        changed_files: facts.changed,
        untracked_files: facts.untracked,
        unpushed_commits: facts.unpushed,
        locked: facts.locked,
        lock_reason: facts.lock_reason,
        folder_missing: facts.folder_missing,
        merged_pr: None,
    }
}

/// The folder's name. Codex names that folder after the project every time,
/// and the one around it is what differs: "a1b2/app".
fn name(path: &Path, project: &Path) -> String {
    let part = |path: &Path| path.file_name().map(|name| name.to_string_lossy().into_owned());
    match (part(path), path.parent().and_then(part)) {
        (Some(name), Some(parent)) if Some(&name) == part(project).as_ref() => {
            format!("{parent}/{name}")
        }
        (Some(name), _) => name,
        (None, _) => path.display().to_string(),
    }
}

/// The status rules. The first match wins, and any doubt is `Unknown`.
fn decide(facts: &Facts, ctx: &Context) -> (Status, String) {
    if let Some(program) = &facts.open_in {
        return (Status::InUse, format!("{program} is open in it"));
    }
    let idle = facts.last_activity.map(|at| ctx.now - at);
    if let Some(idle) = idle
        && (-CLOCK_SLACK..RECENT).contains(&idle)
    {
        return (Status::InUse, format!("Changed {}", ago(idle)));
    }

    let idle = idle.filter(|idle| *idle >= 0);
    let with_idle = |fact: String| match idle {
        Some(idle) => format!("{fact}, idle {}", count(idle / DAY, "day")),
        None => fact,
    };
    let unknown = |reason: String| (Status::Unknown, reason);

    if facts.folder_missing {
        return unknown("Folder is gone, but git still lists it".into());
    }
    let uncommitted = facts.changed.unwrap_or(0) + facts.untracked.unwrap_or(0);
    if uncommitted > 0 {
        return unknown(with_idle(count(uncommitted.into(), "uncommitted file")));
    }
    if let Some(operation) = facts.unfinished {
        return unknown(with_idle(format!("Unfinished {operation}")));
    }
    if let Some(commits @ 1..) = facts.unpushed {
        return unknown(with_idle(format!("{} not pushed", count(commits.into(), "commit"))));
    }
    if let Some(commits @ 1..) = facts.left {
        return unknown(with_idle(format!(
            "{} left on no branch",
            count(commits.into(), "commit")
        )));
    }
    if facts.locked {
        return unknown(match &facts.lock_reason {
            Some(why) => {
                format!("Locked: {}", why.split_whitespace().collect::<Vec<_>>().join(" "))
            }
            None => "Locked".into(),
        });
    }
    if let Some(problem) = &facts.problem {
        return unknown(problem.clone());
    }
    if facts.no_commits {
        return unknown(with_idle("No commits yet".into()));
    }
    if facts.no_remote {
        return unknown(with_idle("No remote to compare with".into()));
    }
    if facts.unwatched > 0 {
        let files = count(facts.unwatched.into(), "file");
        return unknown(format!("Git is set to ignore changes in {files}"));
    }
    if facts.submodules {
        return unknown("Has submodules, which are not checked".into());
    }
    if facts.holds_repository {
        return unknown("The repository itself is inside it".into());
    }
    if facts.holds_worktree {
        return unknown("Another worktree is inside it".into());
    }
    let Some(idle) = idle else {
        return unknown(match facts.last_activity {
            Some(_) => "Its last change is dated in the future".into(),
            None => "Could not be checked completely".into(),
        });
    };
    let days = count(idle / DAY, "day");
    if idle < i64::from(ctx.limits.worktree_idle_hours) * HOUR {
        return unknown(format!("Clean and pushed, but idle only {days}"));
    }
    // Proof, not absence of bad news.
    if [facts.changed, facts.untracked, facts.unpushed, facts.left] != [Some(0); 4] {
        return unknown("Could not be checked completely".into());
    }
    (Status::ProbablyDone, format!("Clean and pushed, idle {days}"))
}

fn count(number: i64, thing: &str) -> String {
    format!("{number} {thing}{}", if number == 1 { "" } else { "s" })
}

fn ago(idle: i64) -> String {
    match idle {
        ..MINUTE => "just now".into(),
        MINUTE..HOUR => format!("{} ago", count(idle / MINUTE, "minute")),
        _ => format!("{} ago", count(idle / HOUR, "hour")),
    }
}

/// Names the process that says most about who is working there: an agent,
/// then something that serves a port, then any program, then a shell.
fn most_telling(processes: &[&RawProcess]) -> Option<String> {
    const SHELLS: [&str; 11] =
        ["sh", "bash", "zsh", "fish", "dash", "ksh", "nu", "cmd", "powershell", "pwsh", "conhost"];
    processes
        .iter()
        .map(|process| {
            let name = program(&process.name);
            let (rank, name) = match agent_name(process) {
                Some(agent) => (0, agent.to_owned()),
                None if !process.ports.is_empty() => (1, name),
                None if SHELLS.contains(&name.to_ascii_lowercase().as_str()) => (3, name),
                None => (2, name),
            };
            let name = if name.is_empty() { format!("Process {}", process.pid) } else { name };
            (rank, process.pid, name)
        })
        .min()
        .map(|(_, _, name)| name)
}

/// "node" for "C:\\bin\\node.exe", "zsh" for the login shell "-zsh".
fn program(command: &str) -> String {
    let name = command.rsplit(['/', '\\']).next().unwrap_or(command);
    let name = name.strip_prefix('-').unwrap_or(name);
    match name.len().checked_sub(4).and_then(|end| name.split_at_checked(end)) {
        Some((stem, end)) if end.eq_ignore_ascii_case(".exe") => stem.into(),
        _ => name.into(),
    }
}

fn agent_name(process: &RawProcess) -> Option<&'static str> {
    let known = |command: &str| match program(command).to_ascii_lowercase().as_str() {
        "claude" => Some("Claude Code"),
        "codex" => Some("Codex"),
        "cursor" | "cursor-agent" => Some("Cursor"),
        _ => None,
    };
    let command = process.args.first().map(String::as_str).unwrap_or_default();
    known(&process.name).or_else(|| known(command)).or_else(|| {
        // Installed with npm, they run as a script.
        let runtime = ["node", "bun", "deno"].contains(&program(command).as_str());
        let script = process.args.get(1).filter(|_| runtime)?;
        known(script).or_else(|| {
            let parts: Vec<&str> = script.split(['/', '\\']).collect();
            parts.windows(2).find_map(|pair| match pair {
                ["@anthropic-ai", "claude-code"] => Some("Claude Code"),
                ["@openai", "codex"] => Some("Codex"),
                _ => None,
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Limits, Port};

    const NOW: i64 = 1_800_000_000_000;

    fn clean(idle: i64) -> Facts {
        Facts {
            last_activity: Some(NOW - idle),
            changed: Some(0),
            untracked: Some(0),
            unpushed: Some(0),
            left: Some(0),
            ..Facts::default()
        }
    }

    fn judge(facts: Facts) -> (Status, String) {
        decide(&facts, &Context { now: NOW, limits: Limits::default(), github: false })
    }

    #[track_caller]
    fn is_unknown(facts: Facts, reason: &str) {
        assert_eq!(judge(facts), (Status::Unknown, reason.into()));
    }

    #[test]
    fn a_clean_pushed_idle_worktree_is_probably_done() {
        assert_eq!(
            judge(clean(9 * DAY)),
            (Status::ProbablyDone, "Clean and pushed, idle 9 days".into())
        );
        assert_eq!(judge(clean(3 * DAY)).0, Status::ProbablyDone);
        is_unknown(clean(3 * DAY - 1), "Clean and pushed, but idle only 2 days");
        is_unknown(clean(DAY), "Clean and pushed, but idle only 1 day");
    }

    #[test]
    fn a_recent_change_means_in_use() {
        let reason = |idle| {
            let (status, reason) = judge(clean(idle));
            assert_eq!(status, Status::InUse);
            reason
        };
        assert_eq!(reason(0), "Changed just now");
        assert_eq!(reason(-1), "Changed just now");
        assert_eq!(reason(MINUTE), "Changed 1 minute ago");
        assert_eq!(reason(3 * HOUR), "Changed 3 hours ago");
        assert_eq!(reason(DAY - 1), "Changed 23 hours ago");

        // The 24 hours stay when the limit is lower.
        let limits = Limits { worktree_idle_hours: 1, ..Limits::default() };
        let ctx = Context { now: NOW, limits, github: false };
        assert_eq!(decide(&clean(DAY - 1), &ctx).0, Status::InUse);
        assert_eq!(decide(&clean(DAY), &ctx).0, Status::ProbablyDone);
    }

    #[test]
    fn everything_in_doubt_is_unknown() {
        let old = || clean(5 * DAY);
        is_unknown(Facts { changed: Some(1), ..old() }, "1 uncommitted file, idle 5 days");
        is_unknown(
            Facts { changed: Some(1), untracked: Some(3), last_activity: None, ..old() },
            "4 uncommitted files",
        );
        is_unknown(Facts { unpushed: Some(2), ..old() }, "2 commits not pushed, idle 5 days");
        is_unknown(
            Facts { unpushed: None, no_remote: true, ..old() },
            "No remote to compare with, idle 5 days",
        );
        is_unknown(Facts { unpushed: None, ..old() }, "Could not be checked completely");
        is_unknown(Facts { left: Some(1), ..old() }, "1 commit left on no branch, idle 5 days");
        is_unknown(Facts { left: None, ..old() }, "Could not be checked completely");
        is_unknown(Facts { problem: Some("Could not x".into()), ..old() }, "Could not x");
        is_unknown(Facts { locked: true, ..old() }, "Locked");
        is_unknown(
            Facts { locked: true, lock_reason: Some("on a\nstick".into()), ..old() },
            "Locked: on a stick",
        );
        is_unknown(Facts { submodules: true, ..old() }, "Has submodules, which are not checked");
        is_unknown(Facts { holds_worktree: true, ..old() }, "Another worktree is inside it");
        is_unknown(Facts { unwatched: 1, ..old() }, "Git is set to ignore changes in 1 file");
        is_unknown(clean(-HOUR), "Its last change is dated in the future");
        is_unknown(Facts { last_activity: None, ..old() }, "Could not be checked completely");
    }

    fn process(name: &str, args: &[&str]) -> RawProcess {
        RawProcess {
            pid: 7,
            name: name.into(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
            ..RawProcess::default()
        }
    }

    #[test]
    fn names_the_most_telling_process() {
        let shell = process("-zsh", &["-zsh"]);
        let editor = process("vim", &["vim", "/home/me/claude"]);
        let mut server = process("node.exe", &["node.exe", "server.js"]);
        server.ports.push(Port { port: 3000, pid: 7, exposed: false, connections: 0 });
        let agent = process(
            "node",
            &["/usr/bin/node", "/lib/node_modules/@anthropic-ai/claude-code/cli.js"],
        );
        let named = |list: &[&RawProcess]| most_telling(list).unwrap();
        assert_eq!(named(&[&shell]), "zsh");
        assert_eq!(named(&[&shell, &editor]), "vim");
        assert_eq!(named(&[&shell, &editor, &server]), "node");
        assert_eq!(named(&[&shell, &editor, &server, &agent]), "Claude Code");
        assert_eq!(named(&[&process("2.1.3", &["claude", "--resume"])]), "Claude Code");
        assert_eq!(named(&[&process("codex.exe", &[])]), "Codex");
        assert_eq!(named(&[&process("", &[])]), "Process 7");
        assert_eq!(most_telling(&[]), None);
    }

    #[test]
    fn tells_worktrees_with_the_projects_name_apart() {
        let name = |path: &str| name(Path::new(path), Path::new("/code/app"));
        assert_eq!(name("/home/me/.codex/worktrees/a1b2/app"), "a1b2/app");
        assert_eq!(name("/code/app/.claude/worktrees/fix login"), "fix login");
    }
}
