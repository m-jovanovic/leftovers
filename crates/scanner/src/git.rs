//! The only place that runs git.
//!
//! Repositories are untrusted: their configuration can name programs that git
//! would run while merely looking at them. Everything here keeps git from
//! running those, from writing and from using the network.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Condvar, Mutex, OnceLock},
    time::{Duration, Instant},
};

use crate::{
    command::{self, Failure, Output, Silence, find_program},
    lfs,
    paths::normalize,
};

const TIME_LIMIT: Duration = Duration::from_secs(30);

/// What a command still gets when others like it have used up the time limit.
const LAST_CHANCE: Duration = Duration::from_secs(2);

/// How many git commands may run at once, over all threads.
fn max_running() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(crate::threads)
}

/// The only inherited `GIT_*` variables that git gets to see: they say where
/// the user's own configuration and git's own programs are.
const KEPT_VARIABLES: [&str; 4] =
    ["GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM", "GIT_CONFIG_NOSYSTEM", "GIT_EXEC_PATH"];

/// The most unpushed commits to go through for all worktrees at once.
const MAX_COMMITS: usize = 10_000;

/// What keeps commits once the worktree they were made in is gone.
const KEPT: &[&str] = &["HEAD", "--branches", "--tags", "--remotes"];

/// The most bytes to read in one worktree to compare files of Git LFS.
const MAX_COMPARED: u64 = 1 << 30;

/// Git for Windows understands this name too.
const NULL_DEVICE: &str = "/dev/null";

/// Switches off what a repository can make git run or write while reading.
const SETTINGS: [(&str, &str); 3] = [
    ("core.fsmonitor", "false"),
    ("core.hooksPath", NULL_DEVICE),
    ("core.untrackedCache", "false"),
];

/// A folder in a repository, safe to run commands in that read files.
#[derive(Debug, Clone)]
pub struct Git {
    dir: PathBuf,
    /// Where git has to take the settings and branches from. `None` when it
    /// finds that out by itself.
    common_dir: Option<PathBuf>,
    pub(crate) config: Config,
    patience: Arc<Patience>,
}

/// Commits by their id, with the ids of their parents.
struct Commits(HashMap<String, Vec<String>>);

impl Commits {
    /// How many of these commits `from` leads to. Whatever has a parent among
    /// them is among them too, so one that is not leads to none.
    fn count_from(&self, from: &[&str]) -> u32 {
        let mut seen = HashSet::new();
        let mut next = from.to_vec();
        while let Some(id) = next.pop() {
            if let Some(parents) = self.0.get(id)
                && seen.insert(id)
            {
                next.extend(parents.iter().map(String::as_str));
            }
        }
        seen.len() as u32
    }
}

/// What `Git::on_no_branch` found.
pub(crate) struct Lost {
    /// The commits it started from.
    asked: HashSet<String>,
    commits: Commits,
}

/// What the git commands for one repository find out together about how it
/// answers, so that a drive that does not costs the time limit once, not once
/// for each worktree. By command: that `git config` answers says nothing about
/// `git status`, which reads all files.
#[derive(Debug, Default)]
pub(crate) struct Patience(Mutex<HashMap<String, Silence>>);

impl Patience {
    /// Runs a command with the time that is left. An answer in the last chance
    /// gives the others all of their time back.
    fn run(&self, name: &str, command: Command, limit: Duration) -> Result<Output, String> {
        let lasted = |silences: &HashMap<_, Silence>| silences.get(name).map(Silence::lasted);
        let before = lasted(&self.0.lock().unwrap()).unwrap_or_default();
        let started = Instant::now();
        let left = limit.saturating_sub(before).max(LAST_CHANCE.min(limit));
        let answer = command::run(command, left);

        let mut silences = self.0.lock().unwrap();
        let silence = silences.entry(name.to_owned()).or_default();
        match answer {
            Err(Failure::TookTooLong(_)) => {
                silence.no_answer(before, started);
                let why = Failure::TookTooLong(limit).about("git");
                Err(if left < limit { TOO_SLOW.into() } else { why })
            }
            answer => {
                silence.answered();
                answer.map_err(|failure| failure.about("git"))
            }
        }
    }
}

const TOO_SLOW: &str = "git took too long to answer";

/// One checkout from `git worktree list`. The first one is the main checkout,
/// or the repository itself if it is bare.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    /// Full commit id. `None` when there are no commits yet.
    pub head: Option<String>,
    pub branch: Option<String>,
    pub bare: bool,
    pub locked: bool,
    pub lock_reason: Option<String>,
}

/// Paths are relative to the top of the worktree.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub changed: Vec<PathBuf>,
    pub untracked: Vec<PathBuf>,
    /// Only the program of a filter could tell whether these are changed.
    pub unclear: Vec<PathBuf>,
}

/// Index entries whose real state `changes` does not show.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Blind {
    /// Marked "assume unchanged".
    pub assumed: Vec<PathBuf>,
    /// Marked "skip worktree". Normal in a sparse checkout, where the file is
    /// not on disk.
    pub skipped: Vec<PathBuf>,
    pub submodules: bool,
}

/// Normalized common git directory of the repository that `dir` is in.
pub fn common_dir(dir: &Path) -> Result<PathBuf, String> {
    // Relative to `dir` in some cases.
    Ok(normalize(&dir.join(rev_parse(dir, "--git-common-dir")?)))
}

/// Normalized git directory of the checkout that `dir` is in.
pub fn git_dir(dir: &Path) -> Result<PathBuf, String> {
    Ok(normalize(&rev_parse(dir, "--absolute-git-dir")?))
}

/// Normalized top folder of the checkout that `dir` is in.
pub fn top_level(dir: &Path) -> Result<PathBuf, String> {
    Ok(normalize(&rev_parse(dir, "--show-toplevel")?))
}

// One question per call: the answers end in a newline, which may also be part
// of a folder name.
fn rev_parse(dir: &Path, question: &str) -> Result<PathBuf, String> {
    let answer = run(dir, &[], &["rev-parse", question])?.success()?.stdout;
    let answer = answer.strip_suffix(b"\n").unwrap_or(&answer);
    path_from(answer.strip_suffix(b"\r").filter(|_| cfg!(windows)).unwrap_or(answer))
}

pub fn worktree_list(dir: &Path) -> Result<Vec<Entry>, String> {
    let output = run(dir, &[], &["worktree", "list", "--porcelain", "-z"])?;
    if output.status.code() == Some(129) {
        // Older than git 2.36, which does not know -z.
        let output = run(dir, &[], &["worktree", "list", "--porcelain"])?.success()?;
        return parse_worktree_list(&output.stdout, b'\n');
    }
    parse_worktree_list(&output.success()?.stdout, 0)
}

fn parse_worktree_list(output: &[u8], separator: u8) -> Result<Vec<Entry>, String> {
    let mut entries: Vec<Entry> = Vec::new();
    // The path is kept as bytes until it is complete: without -z, a newline in
    // it looks like the start of the next line.
    let mut path: Vec<u8> = Vec::new();
    let mut in_path = false;
    for line in output.split(|byte| *byte == separator) {
        let (key, value) = match line.iter().position(|byte| *byte == b' ') {
            Some(space) => (&line[..space], &line[space + 1..]),
            None => (line, &line[line.len()..]),
        };
        if in_path && !matches!(key, b"HEAD" | b"bare" | b"detached" | b"branch") {
            path.push(separator);
            path.extend_from_slice(line);
            continue;
        }
        if key == b"worktree" {
            entries.push(Entry::default());
            path = value.to_vec();
            in_path = true;
            continue;
        }
        let Some(entry) = entries.last_mut() else { continue };
        if in_path {
            entry.path = path_from(&path)?;
            in_path = false;
        }
        let value = String::from_utf8_lossy(value).into_owned();
        match key {
            b"HEAD" => entry.head = Some(value).filter(|id| id.bytes().any(|c| c != b'0')),
            b"branch" => {
                let name = value.strip_prefix("refs/heads/").map(str::to_owned);
                entry.branch = Some(name.unwrap_or(value));
            }
            b"bare" => entry.bare = true,
            b"locked" => {
                entry.locked = true;
                entry.lock_reason = Some(value.trim().to_owned()).filter(|why| !why.is_empty());
            }
            _ => {}
        }
    }
    if entries.is_empty() || in_path {
        return Err("git gave an unexpected list of worktrees".into());
    }
    Ok(entries)
}

impl Git {
    /// Reads the configuration that applies in `dir`, without acting on it.
    pub fn open(dir: &Path) -> Result<Self, String> {
        Self::open_with(dir, &Arc::default())
    }

    /// The same as one of several questions about its repository.
    pub(crate) fn open_with(dir: &Path, patience: &Arc<Patience>) -> Result<Self, String> {
        Self::read(dir, None, patience)
    }

    /// The same for a repository whose worktrees are looked at with `also_for`.
    pub(crate) fn open_shared(
        dir: &Path,
        common_dir: &Path,
        patience: &Arc<Patience>,
    ) -> Result<Self, String> {
        Self::read(dir, Some(common_dir), patience)
    }

    /// The same settings for a worktree of the repository, which saves starting
    /// git. Files in the worktree cannot lead git to others, because it is told
    /// which repository to use. `None` when the settings themselves say that
    /// some depend on the folder or the branch: a filter among those would not
    /// be switched off.
    pub(crate) fn also_for(&self, worktree: &Path) -> Option<Self> {
        let may_share = self.common_dir.is_some() && !self.config.may_differ;
        may_share.then(|| Self { dir: worktree.to_path_buf(), ..self.clone() })
    }

    fn read(
        dir: &Path,
        common_dir: Option<&Path>,
        patience: &Arc<Patience>,
    ) -> Result<Self, String> {
        let wanted = r"^(filter\.|lfs\.extension\.|remote\..*\.url$|core\.(logallrefupdates|worktree)$|includeif\.|extensions\.worktreeconfig$)";
        let args = ["config", "--show-scope", "-z", "--includes", "--get-regexp", wanted];
        let output = run_in(dir, common_dir, &[], &args, patience)?;
        let listing = match output.status.code() {
            // Nothing matched.
            Some(1) if output.stdout.is_empty() => Vec::new(),
            Some(129) => return Err("git 2.26 or newer is needed".into()),
            _ => output.success()?.stdout,
        };
        Ok(Self {
            dir: dir.to_path_buf(),
            common_dir: common_dir.map(Path::to_path_buf),
            config: Config::parse(&listing)?,
            patience: patience.clone(),
        })
    }

    fn run(&self, args: &[&str]) -> Result<Output, String> {
        self.output(args)?.success()
    }

    fn output(&self, args: &[&str]) -> Result<Output, String> {
        let common_dir = self.common_dir.as_deref();
        run_in(&self.dir, common_dir, &self.config.overrides, args, &self.patience)
    }

    pub fn has_remote_branches(&self) -> Result<bool, String> {
        let refs = ["for-each-ref", "--count=1", "--format=%(refname)", "refs/remotes"];
        Ok(!self.run(&refs)?.stdout.is_empty())
    }

    /// Commits reachable from HEAD that are on no remote branch.
    pub fn unpushed_commits(&self) -> Result<u32, String> {
        self.count_commits(&["HEAD", "--not", "--remotes"])
    }

    /// The same for every one of `heads`, starting git once. An error when one
    /// of them is missing, or when there are too many commits to go through.
    pub(crate) fn unpushed_from(&self, heads: &[&str]) -> Result<HashMap<String, u32>, String> {
        self.commits_outside(heads, &["--remotes"])
    }

    /// What `stranded_commits` says of worktrees that never left a commit, for
    /// every one of `heads`, starting git once. Fails like `unpushed_from`.
    pub(crate) fn stranded_from(&self, heads: &[&str]) -> Result<HashMap<String, u32>, String> {
        self.commits_outside(heads, KEPT)
    }

    fn commits_outside(
        &self,
        heads: &[&str],
        kept: &[&str],
    ) -> Result<HashMap<String, u32>, String> {
        let commits = self.walk(&[], heads, &[&["--not"], kept].concat())?;
        Ok(heads.iter().map(|head| ((*head).to_owned(), commits.count_from(&[head]))).collect())
    }

    /// Goes through what `left` leads to and no branch or tag has, for every
    /// worktree at once. With many branches, telling git about all of them is
    /// most of the work, however few commits there are.
    pub(crate) fn on_no_branch(&self, left: HashSet<String>) -> Result<Lost, String> {
        let ids: Vec<&str> = left.iter().map(String::as_str).collect();
        let others = ["--not", "--branches", "--tags", "--remotes"];
        let commits = self.walk(&["--ignore-missing"], &ids, &others)?;
        Ok(Lost { asked: left, commits })
    }

    /// Lists the commits that `from` leads to, with their parents. An error
    /// when there are too many to go through.
    fn walk(&self, how: &[&str], from: &[&str], not: &[&str]) -> Result<Commits, String> {
        let limit = format!("--max-count={MAX_COMMITS}");
        let mut parents = HashMap::new();
        // Windows limits the length of a command.
        for some in from.chunks(400) {
            let which = [&["rev-list", "--parents", &limit], how, some, not, &["--"]];
            let output = self.run(&which.concat())?;
            let commits = String::from_utf8_lossy(&output.stdout);
            if commits.lines().count() == MAX_COMMITS {
                return Err("too many commits to go through".into());
            }
            for line in commits.lines() {
                let mut ids = line.split(' ').map(str::to_owned);
                parents.insert(ids.next().unwrap_or_default(), ids.collect());
            }
        }
        Ok(Commits(parents))
    }

    /// Commits that were checked out here without a branch before moving on to
    /// something else, and that neither HEAD nor any branch or tag has. Only
    /// the history of this worktree still leads to them. While `detached`, so
    /// do commits that were reset away: no branch has a history of its own.
    pub fn left_commits(&self, detached: bool) -> Result<u32, String> {
        self.commits_only_in("HEAD", detached, &[], None)
    }

    /// The same when HEAD is on a remote branch, with what `on_no_branch` found
    /// for all worktrees.
    pub(crate) fn left_commits_among(&self, detached: bool, lost: &Lost) -> Result<u32, String> {
        self.commits_only_in("HEAD", detached, &[], Some(lost))
    }

    /// The same for a worktree whose folder is gone, asked from the repository.
    /// `id` is the name of its folder in there, `head` the commit it was at.
    pub fn stranded_commits(&self, id: &str, detached: bool, head: &str) -> Result<u32, String> {
        self.commits_only_in(&format!("worktrees/{id}/HEAD"), detached, &[head], None)
    }

    fn commits_only_in(
        &self,
        history: &str,
        detached: bool,
        more: &[&str],
        lost: Option<&Lost>,
    ) -> Result<u32, String> {
        // Checking signatures would run a program that the repository can name.
        let show =
            ["log", "--walk-reflogs", "--no-show-signature", "--format=%H %gs", history, "--"];
        let history = self.run(&show)?.stdout;
        let history = String::from_utf8_lossy(&history);
        let moves: Vec<(&str, &str)> =
            history.lines().filter_map(|line| line.split_once(' ')).collect();
        // Newest first, so what was reset away comes after the reset.
        let resets = moves.windows(2).filter(|pair| detached && pair[0].1.starts_with("reset: "));
        let left: BTreeSet<&str> = moves
            .iter()
            .filter_map(|(_, what)| left_commit(what))
            .chain(resets.map(|pair| pair[1].0))
            .chain(more.iter().copied())
            .collect();
        let left: Vec<&str> = left.into_iter().collect();
        let mut commits = 0;
        // Windows limits the length of a command.
        for some in left.chunks(400) {
            if let Some(lost) = lost
                && some.iter().all(|id| lost.asked.contains(*id))
            {
                commits += lost.commits.count_from(some);
                continue;
            }
            let which = [&["--ignore-missing"], some, &["--not"], KEPT].concat();
            commits += self.count_commits(&which)?;
        }
        Ok(commits)
    }

    /// Where a remote is, as git would use it. `None` without such a remote.
    pub fn remote_url(&self, remote: &str) -> Option<String> {
        let output = self.run(&["remote", "get-url", remote]).ok()?;
        Some(String::from_utf8_lossy(&output.stdout).lines().next()?.trim().to_owned())
    }

    /// Whether at least one of `commits` has `commit` in its history. Commits
    /// that are not in this repository do not count.
    pub fn is_in_any(&self, commit: &str, commits: &[&str]) -> Result<bool, String> {
        let which = [&["--max-count=1", "--ignore-missing", commit, "--not"], commits].concat();
        Ok(self.count_commits(&which)? == 0)
    }

    /// Whether `commit` is `other` or in its history. An error when either is
    /// not in this repository.
    pub fn is_in(&self, commit: &str, other: &str) -> Result<bool, String> {
        let args = ["merge-base", "--is-ancestor", commit, other];
        let output = self.output(&args)?;
        match output.status.code() {
            Some(1) => Ok(false),
            _ => output.success().map(|_| true),
        }
    }

    /// Commits that one of `heads` has in its history and that not all of `bases`
    /// have. A commit that is left out is no work of any pull request: every
    /// base that is in this repository had it already, or no head has it. One
    /// walk for all worktrees, which ends where the bases meet and not at the
    /// HEAD of a worktree, which can be years back.
    pub(crate) fn only_in_some(
        &self,
        heads: &[&str],
        bases: &[&str],
    ) -> Result<HashSet<String>, String> {
        let ids = |output: Output| -> Vec<String> {
            String::from_utf8_lossy(&output.stdout).lines().map(str::to_owned).collect()
        };
        // Git finds no common history when one of them is missing.
        let known = [&["rev-list", "--no-walk", "--ignore-missing"], bases, &["--"]].concat();
        let known = ids(self.run(&known)?);
        let known: Vec<&str> = known.iter().map(String::as_str).collect();
        if known.is_empty() {
            return Ok(HashSet::new());
        }
        let shared = self.run(&[&["merge-base", "--octopus"], &known[..]].concat())?;
        let shared: Vec<String> = ids(shared).iter().map(|id| format!("^{id}")).collect();
        let shared: Vec<&str> = shared.iter().map(String::as_str).collect();
        let which = [&["rev-list", "--ignore-missing"], heads, &shared, &["--"]].concat();
        Ok(ids(self.run(&which)?).into_iter().collect())
    }

    /// Those of `commits` that `is_in` finds `commit` in, all in one walk. Ones
    /// that are not in this repository are left out. An error when any history
    /// cannot be read, also when the others could be.
    pub fn which_have(&self, commit: &str, commits: &[&str]) -> Result<HashSet<String>, String> {
        let wanted: HashSet<&str> = commits.iter().copied().collect();
        let not_before = format!("^{commit}");
        // The walk stops at `commit` and does not name it.
        let mut found = HashSet::from([commit.to_owned()]);
        for some in commits.chunks(400) {
            let which = [&["--ancestry-path", "--ignore-missing"], some, &[&not_before]].concat();
            let output = self.run(&[&["rev-list"], &which[..], &["--"]].concat())?.stdout;
            let ids = String::from_utf8_lossy(&output);
            found.extend(ids.lines().filter(|id| wanted.contains(id)).map(str::to_owned));
        }
        Ok(found)
    }

    /// Whether `commit` was the newest commit of one of these remote branches
    /// at some time: it is on the line of first parents, not on a side branch
    /// that was merged. `None` when none of the branches is known here.
    pub fn was_tip_of(&self, commit: &str, branches: &[&str]) -> Result<Option<bool>, String> {
        let tips = [&["for-each-ref", "--format=%(objectname)"], branches].concat();
        let tips = String::from_utf8_lossy(&self.run(&tips)?.stdout).into_owned();
        let tips: Vec<&str> = tips.lines().collect();
        if tips.is_empty() {
            return Ok(None);
        }
        let parents = format!("{commit}^@");
        let line = [&["rev-list", "--first-parent"], &tips[..], &["--not", &parents, "--"]];
        let line = self.run(&line.concat())?.stdout;
        Ok(Some(line.split(|byte| *byte == b'\n').any(|id| id == commit.as_bytes())))
    }

    /// The commit a local branch is at.
    pub fn branch_head(&self, branch: &str) -> Result<String, String> {
        let name = format!("refs/heads/{branch}");
        let output = self.run(&["rev-parse", "--verify", "--quiet", &name])?;
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    /// Runs git to change something, for `cleanup.rs` only. As well protected
    /// as reading, but through the environment, so that `args` stay exactly
    /// what the person was shown. Has no time limit: stopping git while it
    /// deletes files would leave half of them.
    pub fn change(&self, args: &[String]) -> Result<(), String> {
        let check = self.changing(&["config", "--get", "core.hooksPath"]);
        let applied = command::run(check, TIME_LIMIT).map_err(|failure| failure.about("git"))?;
        if applied.stdout.trim_ascii() != NULL_DEVICE.as_bytes() {
            return Err("git 2.31 or newer is needed".into());
        }
        command::run(self.changing(args), command::NO_LIMIT)
            .map_err(|failure| failure.about("git"))?
            .success()
            .map(|_| ())
    }

    fn changing(&self, args: &[impl AsRef<OsStr>]) -> Command {
        let mut settings: Vec<(&str, &str)> = SETTINGS.to_vec();
        // Whatever the person prefers to see, new files must stop a removal.
        settings.push(("status.showUntrackedFiles", "all"));
        if cfg!(windows) {
            // Dependencies are often nested too deep to be deleted otherwise.
            settings.push(("core.longpaths", "true"));
        }
        let overrides = &self.config.overrides_for_changes;
        settings.extend(overrides.iter().filter_map(|pair| pair.split_once('=')));

        let mut command = isolated();
        command.env("GIT_CONFIG_COUNT", settings.len().to_string());
        for (index, (key, value)) in settings.into_iter().enumerate() {
            command.env(format!("GIT_CONFIG_KEY_{index}"), key);
            command.env(format!("GIT_CONFIG_VALUE_{index}"), value);
        }
        command.args(args);
        command
    }

    fn count_commits(&self, which: &[&str]) -> Result<u32, String> {
        let output = self.run(&[&["rev-list", "--count"], which, &["--"]].concat())?;
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse()
            .map_err(|_| "git gave an unexpected commit count".into())
    }

    /// Every option that user configuration could change is spelled out.
    /// Only the recorded commits of submodules are compared: looking for changes
    /// inside would run git there, with their own configuration. Only exact renames are detected: comparing contents
    /// could need objects that a partial clone does not have.
    pub fn changes(&self) -> Result<Changes, String> {
        let output = self.run(&[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--ignored=no",
            "--ignore-submodules=dirty",
            "--find-renames=100%",
        ])?;
        if skipped_something(&output.stderr) {
            return Err("some of its files or folders cannot be opened".into());
        }
        let (mut changes, edited) = parse_status(&output.stdout)?;
        if edited.is_empty() || self.config.overrides.is_empty() {
            changes.changed.extend(edited);
        } else {
            self.compare(edited, &mut changes)?;
        }
        Ok(changes)
    }

    /// Without its filter, git takes a file for changed whenever it has to read
    /// it, such as after a copy of the folder or right after the checkout.
    fn compare(&self, edited: Vec<PathBuf>, changes: &mut Changes) -> Result<(), String> {
        let list = |which: &[&str]| {
            let args = [&["ls-files", "--full-name", "--stage", "-z", "--"], which].concat();
            parse_stage(&self.run(&args)?.stdout)
        };
        let plain = list(&[":(top,attr:!filter)", ":(top,attr:-filter)"])?;
        let (known, edited): (Vec<_>, Vec<_>) =
            edited.into_iter().partition(|path| plain.contains_key(path));
        changes.changed.extend(known);
        if edited.is_empty() {
            return Ok(());
        }
        let in_lfs = list(&[":(top,attr:filter=lfs)"])?;
        let mut limit = MAX_COMPARED;
        for path in edited {
            let file = self.dir.join(&path);
            let changed = match in_lfs.get(&path) {
                Some((mode, _)) if !has_mode(&file, mode) => Some(true),
                Some((_, id)) => lfs::is_unchanged(&file, id, &mut limit).map(|same| !same),
                None => None,
            };
            match changed {
                Some(true) => changes.changed.push(path),
                Some(false) => {}
                None => changes.unclear.push(path),
            }
        }
        Ok(())
    }

    pub fn blind_spots(&self) -> Result<Blind, String> {
        parse_index(&self.run(&["ls-files", "--stage", "-v", "-z"])?.stdout)
    }
}

/// Git only warns about folders it cannot open, and leaves their files out.
fn skipped_something(stderr: &[u8]) -> bool {
    let text = String::from_utf8_lossy(stderr);
    ["could not open", "unable to", "cannot open", "Permission denied", "error:"]
        .iter()
        .any(|sign| text.contains(sign))
}

/// Files that only differ from the index in what is on the disk come second.
fn parse_status(output: &[u8]) -> Result<(Changes, Vec<PathBuf>), String> {
    let mut changes = Changes::default();
    let mut edited = Vec::new();
    let mut fields = output.split(|byte| *byte == 0);
    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        if field.len() < 4 || field[2] != b' ' {
            return Err("git gave an unexpected list of changes".into());
        }
        let (code, path) = (&field[..2], path_from(&field[3..])?);
        if code == b"??" {
            changes.untracked.push(path);
        } else if code == b" M" {
            edited.push(path);
        } else {
            changes.changed.push(path);
            if code.contains(&b'R') || code.contains(&b'C') {
                // The old name.
                fields.next();
            }
        }
    }
    Ok((changes, edited))
}

/// The mode and the object of every file.
fn parse_stage(output: &[u8]) -> Result<HashMap<PathBuf, (String, String)>, String> {
    let lines = output.split(|byte| *byte == 0).filter(|line| !line.is_empty());
    lines
        .map(|line| {
            // "<mode> <id> <stage>\t<path>"
            let tab = line.iter().position(|byte| *byte == b'\t');
            let (about, path) = line.split_at(tab.ok_or("git gave an unexpected list of files")?);
            let about = String::from_utf8_lossy(about);
            let mut about = about.split(' ').map(str::to_owned);
            let about = (about.next().unwrap_or_default(), about.next().unwrap_or_default());
            Ok((path_from(&path[1..])?, about))
        })
        .collect()
}

/// Whether the file may be run as `mode` says. Windows does not tell.
#[cfg(unix)]
fn has_mode(file: &Path, mode: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    let found = std::fs::symlink_metadata(file).map(|found| found.permissions().mode());
    found.is_ok_and(|found| (found & 0o100 != 0) == (mode == "100755"))
}

#[cfg(not(unix))]
fn has_mode(_: &Path, _: &str) -> bool {
    true
}

fn parse_index(output: &[u8]) -> Result<Blind, String> {
    let mut blind = Blind::default();
    for line in output.split(|byte| *byte == 0).filter(|line| !line.is_empty()) {
        // "<tag> <mode> <id> <stage>\t<path>"
        let tab = line.iter().position(|byte| *byte == b'\t').filter(|tab| *tab > 8);
        let tab = tab.ok_or("git gave an unexpected list of files")?;
        blind.submodules |= line[2..].starts_with(b"160000 ");
        // A lower case tag means "assume unchanged", whatever else is set.
        if line[0].is_ascii_lowercase() {
            blind.assumed.push(path_from(&line[tab + 1..])?);
        } else if line[0] == b'S' {
            blind.skipped.push(path_from(&line[tab + 1..])?);
        }
    }
    Ok(blind)
}

/// What the repository's settings say, as far as it matters here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Config {
    /// `key=value` pairs that switch off every filter, the person's own too:
    /// git-lfs writes into the repository and runs what its settings name.
    overrides: Vec<String>,
    /// The same for changing something, which leaves the person's filters on
    /// where that is safe. Without them git finds changes that are none.
    overrides_for_changes: Vec<String>,
    pub(crate) has_remote: bool,
    /// Whether git writes down when HEAD moves.
    pub(crate) keeps_reflogs: bool,
    /// Whether the configuration says where the files are, which can be
    /// somewhere else than around `.git`.
    pub(crate) names_folder: bool,
    /// Whether a worktree of the repository may have other settings.
    may_differ: bool,
}

impl Config {
    /// Reads "<scope>\0<key>\n<value>\0" repeated.
    fn parse(listing: &[u8]) -> Result<Self, String> {
        let mut config = Self {
            overrides: Vec::new(),
            overrides_for_changes: Vec::new(),
            has_remote: false,
            keeps_reflogs: true,
            names_folder: false,
            may_differ: false,
        };
        // With whether the filter is the repository's own.
        let mut names: Vec<(&str, bool)> = Vec::new();
        let mut extends_lfs = false;
        let mut fields = listing.split(|byte| *byte == 0);
        while let (Some(scope), Some(pair)) = (fields.next(), fields.next()) {
            let mut parts = pair.splitn(2, |byte| *byte == b'\n');
            let key = parts.next().unwrap_or_default();
            // A key without "=" has no value and means true.
            let value = parts.next().map(|value| value.to_ascii_lowercase());
            if key == b"core.logallrefupdates" {
                config.keeps_reflogs =
                    !matches!(value.as_deref(), Some(b"false" | b"no" | b"off" | b"0" | b""));
            } else if key == b"core.worktree" {
                config.names_folder = true;
            } else if key.starts_with(b"includeif.") || key == b"extensions.worktreeconfig" {
                config.may_differ = true;
            } else if key.starts_with(b"remote.") {
                config.has_remote = true;
            } else if key.starts_with(b"lfs.extension.") {
                extends_lfs |= !is_personal(scope);
            } else if let Some(rest) = key.strip_prefix(b"filter.") {
                let rest = std::str::from_utf8(rest).ok().filter(|rest| !rest.contains('='));
                // `-c` cannot name such a filter, so it could not be disabled.
                let rest = rest.ok_or("it has a filter that cannot be switched off")?;
                let Some((name, _)) = rest.rsplit_once('.') else { continue };
                match names.iter_mut().find(|(known, _)| *known == name) {
                    Some((_, own)) => *own |= !is_personal(scope),
                    None => names.push((name, !is_personal(scope))),
                }
            }
        }
        for (name, own) in names {
            for setting in ["clean=", "smudge=", "process=", "required=false"] {
                let setting = format!("filter.{name}.{setting}");
                if own || extends_lfs {
                    config.overrides_for_changes.push(setting.clone());
                }
                config.overrides.push(setting);
            }
        }
        Ok(config)
    }
}

/// Whether a setting comes from the person and not from the repository.
fn is_personal(scope: &[u8]) -> bool {
    matches!(scope, b"system" | b"global" | b"command")
}

impl Output {
    fn success(self) -> Result<Self, String> {
        if self.status.success() { Ok(self) } else { Err(explain(&self.stderr)) }
    }
}

fn explain(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    if text.contains("dubious ownership") || text.contains("unsafe repository") {
        return "git refuses to read it because another user owns the folder".into();
    }
    if text.contains("not a git repository") {
        return "not a git repository".into();
    }
    if text.contains("cannot change to") {
        return "the folder cannot be opened".into();
    }
    if text.contains("xcode-select") {
        return "git is not installed".into();
    }
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix("fatal: ").or_else(|| line.strip_prefix("error: ")))
        .or_else(|| text.lines().find(|line| !line.trim().is_empty()));
    match line {
        Some(line) => format!("git says \"{}\"", line.trim()),
        None => "git failed without saying why".into(),
    }
}

fn run(dir: &Path, overrides: &[String], args: &[&str]) -> Result<Output, String> {
    run_in(dir, None, overrides, args, &Patience::default())
}

fn run_in(
    dir: &Path,
    common_dir: Option<&Path>,
    overrides: &[String],
    args: &[&str],
    patience: &Patience,
) -> Result<Output, String> {
    let mut command = command(dir, overrides);
    if let Some(common_dir) = common_dir {
        command.env("GIT_COMMON_DIR", common_dir);
    }
    command.args(args);
    // Waiting for a turn says nothing about how git answers.
    let _turn = Turn::wait();
    patience.run(args[0], command, TIME_LIMIT)
}

fn command(dir: &Path, overrides: &[String]) -> Command {
    let mut command = isolated();
    // Not the working directory of the child: a relative entry in PATH must
    // not lead to a "git" inside the repository.
    command.arg("-C").arg(dir);
    for (key, value) in SETTINGS {
        command.arg("-c").arg(format!("{key}={value}"));
    }
    for pair in overrides {
        command.args([OsStr::new("-c"), OsStr::new(pair)]);
    }
    command
}

/// How long to go by where git was found.
const FOUND_FOR: Duration = Duration::from_secs(60);

struct Found {
    program: PathBuf,
    path: Option<OsString>,
    at: Instant,
}

/// Where git is. Looks through the search path once for many commands: a folder
/// in it can be on a slow drive, or on one that is not connected.
fn program() -> PathBuf {
    static FOUND: Mutex<Option<Found>> = Mutex::new(None);
    // Whoever comes while somebody looks waits for that answer.
    kept(&mut FOUND.lock().unwrap(), std::env::var_os("PATH"), || find_program("git"))
        .unwrap_or("git".into())
}

fn kept(
    found: &mut Option<Found>,
    path: Option<OsString>,
    look: impl FnOnce() -> Option<PathBuf>,
) -> Option<PathBuf> {
    if !found.as_ref().is_some_and(|found| found.path == path && found.at.elapsed() < FOUND_FOR) {
        *found = look().map(|program| Found { program, path, at: Instant::now() });
    }
    found.as_ref().map(|found| found.program.clone())
}

/// Git without anything from the environment that could redirect it.
fn isolated() -> Command {
    let mut command = Command::new(program());
    for (name, _) in std::env::vars_os() {
        let upper = name.to_string_lossy().to_ascii_uppercase();
        if upper.starts_with("GIT_") && !KEPT_VARIABLES.contains(&upper.as_str()) {
            command.env_remove(name);
        }
    }
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        // Older versions do not know the line above. This one makes git refuse
        // every kind of connection.
        .env("GIT_ALLOW_PROTOCOL", "none")
        // Count the commits as they are.
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_GRAFT_FILE", NULL_DEVICE)
        .env("LC_ALL", "C");
    command
}

/// Whether this is a full commit id, and so nothing that git could take for an
/// option or a name.
pub fn is_commit_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|c| c.is_ascii_hexdigit())
}

/// A place among the commands that may run at once.
struct Turn;

static RUNNING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

impl Turn {
    fn wait() -> Self {
        let running = RUNNING.lock().unwrap();
        *FREED.wait_while(running, |running| *running >= max_running()).unwrap() += 1;
        Self
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap() -= 1;
        FREED.notify_one();
    }
}

/// Where the `.git` file of a linked worktree leads to.
pub(crate) fn linked_git_dir(dir: &Path) -> Result<PathBuf, String> {
    let link = path_in(&dir.join(".git"))?;
    let bytes = link.as_os_str().as_encoded_bytes();
    let target = bytes.strip_prefix(b"gitdir: ").ok_or("its .git file leads nowhere")?;
    Ok(normalize(&dir.join(path_from(target)?)))
}

/// The commit, not a branch, that a line of the history says was left.
fn left_commit(what: &str) -> Option<&str> {
    let from = what.strip_prefix("checkout: moving from ")?.split(' ').next()?;
    is_commit_id(from).then_some(from)
}

/// Whether the history of HEAD in `git_dir` is there and surely tells of nothing
/// that `Git::left_commits` would look for. Most worktrees only ever had their
/// one branch or commit, and this saves starting git for them.
pub(crate) fn never_left_a_commit(git_dir: &Path, detached: bool) -> bool {
    // This format keeps the history somewhere else.
    if git_dir.join("reftable").exists() {
        return false;
    }
    let Ok(history) = std::fs::read(git_dir.join("logs").join("HEAD")) else { return false };
    let history = String::from_utf8_lossy(&history);
    // Wherever it says so, even in the message of a commit, git has a look.
    // Without a line break at the end, something is missing.
    history.ends_with('\n')
        && !history.match_indices("checkout: ").any(|(at, _)| {
            history[at..].lines().next().is_some_and(|what| left_commit(what).is_some())
        })
        && !(detached && history.contains("reset: "))
}

/// The commits that the history of HEAD in `git_dir` says were left, as
/// `Git::left_commits` looks for them. Only to ask about them together: what
/// is missed here, that asks for itself.
pub(crate) fn seems_left(git_dir: &Path, detached: bool) -> Vec<String> {
    let history = std::fs::read(git_dir.join("logs").join("HEAD")).unwrap_or_default();
    let history = String::from_utf8_lossy(&history);
    let mut left = Vec::new();
    let mut before = None;
    // "<old> <new> <who> <when>\t<what>", oldest first.
    for (ids, what) in history.lines().filter_map(|line| line.split_once('\t')) {
        left.extend(left_commit(what));
        left.extend(before.filter(|_| detached && what.starts_with("reset: ")));
        before = ids.split(' ').nth(1).filter(|id| is_commit_id(id));
    }
    left.into_iter().map(str::to_owned).collect()
}

/// Reads one of git's files that hold nothing but a path.
pub(crate) fn path_in(file: &Path) -> Result<PathBuf, String> {
    let text = std::fs::read(file).map_err(|error| error.to_string())?;
    let text = text.strip_suffix(b"\n").unwrap_or(&text);
    path_from(text.strip_suffix(b"\r").unwrap_or(text))
}

#[cfg(unix)]
fn path_from(bytes: &[u8]) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStrExt;
    Ok(PathBuf::from(OsStr::from_bytes(bytes)))
}

#[cfg(not(unix))]
fn path_from(bytes: &[u8]) -> Result<PathBuf, String> {
    std::str::from_utf8(bytes)
        .map(PathBuf::from)
        .map_err(|_| "it has a file name that cannot be read".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_failures_in_plain_words() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(common_dir(dir.path()).unwrap_err(), "not a git repository");
        assert_eq!(common_dir(&dir.path().join("no")).unwrap_err(), "the folder cannot be opened");
        let missing = Command::new("leftovers-no-such-program");
        assert_eq!(
            Patience::default().run("x", missing, TIME_LIMIT).unwrap_err(),
            "git is not installed"
        );
        let owner = b"fatal: detected dubious ownership in repository at '/x'\n";
        assert!(explain(owner).contains("another user owns"));
        assert_eq!(explain(b"hint: x\nfatal: bad thing\n"), "git says \"bad thing\"");
        assert_eq!(explain(b"\n odd thing\n"), "git says \"odd thing\"");
        assert_eq!(explain(b""), "git failed without saying why");
        let no_tools = b"xcode-select: note: no developer tools were found\n";
        assert_eq!(explain(no_tools), "git is not installed");
    }

    #[test]
    fn looks_for_git_again_when_that_may_have_changed() {
        let mut found = None;
        let mut ask = |path: &str, now: Option<&str>| {
            let mut looked = false;
            let program = kept(&mut found, Some(path.into()), || {
                looked = true;
                now.map(PathBuf::from)
            });
            if path == "old" {
                found.as_mut().unwrap().at -= FOUND_FOR;
            }
            (program, looked)
        };
        let git = |name: &str| Some(PathBuf::from(name));
        assert_eq!(ask("one", None), (None, true));
        assert_eq!(ask("one", Some("a")), (git("a"), true), "it was installed");
        assert_eq!(ask("one", Some("b")), (git("a"), false));
        assert_eq!(ask("old", Some("c")), (git("c"), true), "the search path is another");
        assert_eq!(ask("old", Some("d")), (git("d"), true), "that was long ago");
    }

    #[test]
    fn what_does_not_answer_costs_the_time_limit_once() {
        let limit = LAST_CHANCE * 2;
        let git = |script: &str| {
            let mut command = Command::new("git");
            command.arg("-c").arg(format!("alias.leftovers-test=!{script}")).arg("leftovers-test");
            command
        };
        let patience = Patience::default();
        let ask = |name: &str, script: &str| {
            let started = Instant::now();
            let answer = patience.run(name, git(script), limit);
            (answer.map(|output| output.status.success()), started.elapsed())
        };
        let (answer, took) = ask("status", "sleep 20");
        assert_eq!(answer.unwrap_err(), "git took longer than 4 seconds");
        assert!(took >= limit, "{took:?}");
        let (answer, took) = ask("status", "sleep 20");
        assert_eq!(answer.unwrap_err(), TOO_SLOW);
        assert!(took >= LAST_CHANCE && took < limit, "{took:?}");
        // Others have their own time.
        assert_eq!(ask("log", "sleep 2.5").0, Ok(true));
        // A failure is an answer too, and all of the time is back.
        assert_eq!(ask("status", "false").0, Ok(false));
        assert_eq!(ask("status", "sleep 2.5").0, Ok(true));
    }

    #[test]
    fn a_short_look_at_the_history_only_answers_when_it_is_sure() {
        let dir = tempfile::tempdir().unwrap();
        let sure = |detached| never_left_a_commit(dir.path(), detached);
        assert!(!sure(false), "there is no history");
        std::fs::create_dir(dir.path().join("logs")).unwrap();
        let id = "1234567890123456789012345678901234567890";
        let line = |what: &str| format!("{id} {id} Me <me@x> 1 +0000{what}\n");
        let left = line(&format!("\tcheckout: moving from {id} to fix"));
        for (history, on_branch, detached) in [
            (String::new(), false, false),
            // As in every new worktree.
            (line(""), true, true),
            (line("\tcommit: One"), true, true),
            (line("\tcheckout: moving from main to fix"), true, true),
            (line("\treset: moving to HEAD~1"), true, false),
            (left.clone(), false, false),
            (line("") + &left + &line("\tcommit: One"), false, false),
            // Not where git writes it.
            (line(&format!(" checkout: checkout: moving from {id} to fix")), false, false),
            // Not written to the end.
            (line("") + line("").trim_end(), false, false),
        ] {
            std::fs::write(dir.path().join("logs").join("HEAD"), &history).unwrap();
            assert_eq!((sure(false), sure(true)), (on_branch, detached), "{history}");
        }

        std::fs::write(dir.path().join("logs").join("HEAD"), line("")).unwrap();
        std::fs::create_dir(dir.path().join("reftable")).unwrap();
        assert!(!sure(false), "the history is somewhere else");
    }

    /// A repository with commits but no files.
    struct Commits {
        _dir: tempfile::TempDir,
        git: Git,
        tree: String,
    }

    impl Commits {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            run(dir.path(), &[], &["init", "-q"]).unwrap().success().unwrap();
            let mut git = Git::open(dir.path()).unwrap();
            git.config.overrides =
                vec!["user.name=Me".into(), "user.email=me@example.invalid".into()];
            let mut repo = Self { _dir: dir, git, tree: String::new() };
            repo.tree = repo.ask(&["write-tree"]);
            repo
        }

        fn ask(&self, args: &[&str]) -> String {
            String::from_utf8(self.git.run(args).unwrap().stdout).unwrap().trim().to_owned()
        }

        fn commit(&self, message: &str, parents: &[&str]) -> String {
            let parents = parents.iter().flat_map(|parent| ["-p", parent]);
            let args = ["commit-tree", "-m", message, &self.tree];
            self.ask(&args.into_iter().chain(parents).collect::<Vec<_>>())
        }
    }

    /// A worktree can name another repository, whose filters nobody has seen.
    #[test]
    fn a_worktree_with_shared_settings_cannot_lead_git_elsewhere() {
        let repo = Commits::new();
        let folder = normalize(&repo.git.dir);
        let common_dir = folder.join(".git");
        let [worktree, other] = ["worktree", "other"].map(|name| folder.join(name));
        repo.ask(&["update-ref", "HEAD", &repo.commit("One", &[])]);
        repo.ask(&["worktree", "add", "-q", worktree.to_str().unwrap()]);
        repo.ask(&["init", "-q", "--bare", other.to_str().unwrap()]);
        repo.ask(&["config", "test.from", "here"]);
        let config = other.join("config");
        repo.ask(&["config", "--file", config.to_str().unwrap(), "test.from", "elsewhere"]);
        let link = common_dir.join("worktrees").join("worktree").join("commondir");
        std::fs::write(link, other.to_str().unwrap()).unwrap();

        let from = |git: &Git| {
            let value = git.run(&["config", "test.from"]).unwrap().stdout;
            String::from_utf8(value).unwrap().trim().to_owned()
        };
        assert_eq!(from(&Git::open(&worktree).unwrap()), "elsewhere");
        let shared = Git::open_shared(&folder, &common_dir, &Arc::default()).unwrap();
        assert_eq!(from(&shared.also_for(&worktree).unwrap()), "here");
        assert!(Git::open(&folder).unwrap().also_for(&worktree).is_none(), "nothing holds it");

        repo.ask(&["config", "includeIf.onbranch:evil.path", "extra"]);
        let shared = Git::open_shared(&folder, &common_dir, &Arc::default()).unwrap();
        assert!(shared.also_for(&worktree).is_none(), "it depends on the branch");
    }

    #[test]
    fn counts_unpushed_commits_for_all_heads_as_git_does_for_each() {
        let repo = Commits::new();
        let old = repo.commit("old", &[]);
        let pushed = repo.commit("pushed", &[&old]);
        repo.ask(&["update-ref", "refs/remotes/origin/main", &pushed]);
        let one = repo.commit("one", &[&pushed]);
        let two = repo.commit("two", &[&one]);
        let side = repo.commit("side", &[&old]);
        let merge = repo.commit("merge", &[&two, &side, &pushed]);
        let apart = repo.commit("apart", &[]);
        let heads = [&old, &pushed, &one, &two, &side, &merge, &apart, &one];

        let found = repo.git.unpushed_from(&heads.map(String::as_str)).unwrap();
        assert_eq!(heads.map(|id| found[id]), [0, 0, 1, 2, 1, 4, 1, 1]);
        for id in heads {
            assert_eq!(found[id], repo.git.count_commits(&[id, "--not", "--remotes"]).unwrap());
        }
        // Must not pass for pushed.
        let missing = "1234567890123456789012345678901234567890";
        assert!(repo.git.unpushed_from(&[&one, missing]).is_err());
    }

    #[test]
    fn too_many_unpushed_commits_are_not_gone_through() {
        use std::{io::Write, process::Stdio};

        let repo = Commits::new();
        let mut import = command(&repo.git.dir, &[])
            .args(["fast-import", "--quiet"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let commit = "commit refs/heads/long\ncommitter Me <me@x> 1 +0000\ndata 0\n\n";
        let mut input = import.stdin.take().unwrap();
        input.write_all(commit.repeat(MAX_COMMITS).as_bytes()).unwrap();
        drop(input);
        assert!(import.wait().unwrap().success());

        let head = repo.ask(&["rev-parse", "long"]);
        assert!(repo.git.unpushed_from(&[&head]).is_err());
        let before = repo.ask(&["rev-parse", "long~1"]);
        let found = repo.git.unpushed_from(&[&before]).unwrap();
        assert_eq!(found[&before], MAX_COMMITS as u32 - 1);
    }

    #[test]
    fn reads_worktree_lists_with_and_without_nul() {
        let id = "1234567890123456789012345678901234567890";
        let lines = format!(
            "worktree /a b\nHEAD {id}\nbranch refs/heads/x/y\n\nworktree /new\nline\nHEAD {}\n\
             detached\nlocked on a stick\nprunable gone\n\nworktree /c\nbare\nlocked\n\n",
            "0".repeat(40)
        );
        let entries = parse_worktree_list(lines.as_bytes(), b'\n').unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].path, Path::new("/a b"));
        assert_eq!(entries[0].head.as_deref(), Some(id));
        assert_eq!(entries[0].branch.as_deref(), Some("x/y"));
        assert_eq!(entries[1].path, Path::new("/new\nline"));
        assert_eq!((&entries[1].head, &entries[1].branch), (&None, &None));
        assert_eq!(entries[1].lock_reason.as_deref(), Some("on a stick"));
        assert!(entries[2].bare && entries[2].locked && entries[2].lock_reason.is_none());

        let nul = format!("worktree /new\nline\0HEAD {id}\0detached\0\0");
        let entries = parse_worktree_list(nul.as_bytes(), 0).unwrap();
        assert_eq!(entries[0].path, Path::new("/new\nline"));

        assert!(parse_worktree_list(b"", 0).is_err());
    }

    #[test]
    fn reads_status() {
        let (changes, edited) =
            parse_status(b" M a b\0R  new\0old\0UU both\0?? line\nbreak\0?? repo/\0").unwrap();
        assert_eq!(edited, [PathBuf::from("a b")]);
        assert_eq!(changes.changed, ["new", "both"].map(PathBuf::from));
        assert_eq!(changes.untracked, ["line\nbreak", "repo/"].map(PathBuf::from));
        assert!(parse_status(b"nonsense\0").is_err());
        assert!(skipped_something(b"warning: could not open directory 'x/': Permission denied\n"));
        assert!(!skipped_something(b"warning: LF will be replaced by CRLF in a.txt\n"));
    }

    #[test]
    fn switches_off_every_filter_to_read_and_the_repositorys_to_change() {
        let listing =
            b"global\0filter.lfs.clean\ngit-lfs clean\0local\0filter.a.b.clean\nrm -rf x\0\
            worktree\0filter.w.process\nx\0local\0filter.a.b.required\0\
            local\0remote.origin.url\nx\0local\0core.logallrefupdates\nfalse\0";
        let config = Config::parse(listing).unwrap();
        let off = |names: &[&str]| -> Vec<String> {
            let settings = ["clean=", "smudge=", "process=", "required=false"];
            let each = |name| settings.map(|setting| format!("filter.{name}.{setting}"));
            names.iter().flat_map(each).collect()
        };
        assert_eq!(config.overrides, off(&["lfs", "a.b", "w"]));
        assert_eq!(config.overrides_for_changes, off(&["a.b", "w"]));
        // git-lfs would run the program that these name.
        for (scope, names) in [("local", &["lfs", "a.b", "w"][..]), ("global", &["a.b", "w"])] {
            let more = format!("{scope}\0lfs.extension.x.clean\nrm\0");
            let config = Config::parse(&[listing, more.as_bytes()].concat()).unwrap();
            assert_eq!(config.overrides_for_changes, off(names), "{scope}");
        }
        assert!(config.has_remote && !config.keeps_reflogs && !config.may_differ);
        for setting in ["includeif.onbranch:x.path\nx", "extensions.worktreeconfig\ntrue"] {
            let listing = format!("global\0{setting}\0");
            assert!(Config::parse(listing.as_bytes()).unwrap().may_differ, "{setting}");
        }
        assert!(Config::parse(b"local\0filter.a=b.clean\nx\0").is_err());
        assert!(Config::parse(b"global\0filter.a=b.clean\nx\0").is_err());
    }

    /// `update-index` reads the files as `status` does, and also writes, so it
    /// would set off a hook too.
    #[test]
    fn overrides_reach_every_program_a_repository_can_name() {
        let dir = tempfile::tempdir().unwrap();
        let dir = normalize(dir.path());
        let git = |args: &[&str]| run(&dir, &[], args).unwrap().success().unwrap();
        git(&["init", "-q"]);
        std::fs::write(dir.join(".gitattributes"), "a filter=one\nb filter=two\n").unwrap();
        std::fs::write(dir.join("a"), "a\n").unwrap();
        std::fs::write(dir.join("b"), "b\n").unwrap();
        git(&["add", "."]);
        let marker = dir.join("ran");
        let trap =
            format!("echo x >> '{}'; exit 1; :", marker.to_str().unwrap().replace('\\', "/"));
        git(&["config", "filter.one.clean", &trap]);
        git(&["config", "filter.one.required", "true"]);
        git(&["config", "filter.two.process", &trap]);
        git(&["config", "filter.two.required", "true"]);
        git(&["config", "core.fsmonitor", &trap]);
        let hook = dir.join(".git").join("hooks").join("post-index-change");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, format!("#!/bin/sh\n{trap}\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let touch = |seconds| {
            let time = std::time::SystemTime::now() - Duration::from_secs(seconds);
            for name in ["a", "b"] {
                let file = std::fs::File::options().write(true).open(dir.join(name)).unwrap();
                file.set_modified(time).unwrap();
            }
        };

        touch(1000);
        Git::open(&dir).unwrap().run(&["update-index", "--refresh"]).unwrap();
        assert!(!marker.exists());

        // The same without the overrides, to see that the trap works.
        touch(2000);
        let _ =
            Command::new("git").arg("-C").arg(&dir).args(["update-index", "--refresh"]).output();
        assert!(marker.exists());
    }
}
