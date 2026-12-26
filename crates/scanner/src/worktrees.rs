//! Reads a repository's linked worktrees and decides their status.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, Instant, UNIX_EPOCH},
};

use crate::{
    Context, agents,
    git::{self, Entry, Git, Lost, Patience},
    github::{self, Connection, Merged},
    in_parallel,
    model::{PullRequest, Status, Worktree},
    paths::{contains, normalize},
    processes::{self, Place, RawProcess, Snapshot},
    time::{HOUR, duration},
};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * HOUR;

/// Something that changed this recently is in use, whatever the limits say.
const RECENT: i64 = DAY;

/// How far ahead of our clock a file time may be and still mean "just now".
const CLOCK_SLACK: i64 = 5 * MINUTE;

/// Reasons that `cleanup.rs` accepts although the status is unknown. Every other
/// one is a doubt about whether something would be lost.
pub(crate) const ONLY_TOO_RECENT: &str = "Clean and pushed, but idle only";
pub(crate) const ONLY_LISTED: &str = "Folder is gone, but git still lists it";

/// How long what git said about a worktree is good enough to call it done once
/// GitHub answers.
const OLD: Duration = Duration::from_secs(2);

/// How many changed files to read the time of.
const MAX_TIMES: usize = 5_000;

#[derive(Debug, Clone)]
pub struct Repo {
    /// Normalized path of the main checkout, or of the repository if bare.
    pub path: PathBuf,
    pub worktrees: Vec<Worktree>,
    pub warnings: Vec<String>,
}

pub fn scan_repo(
    dir: &Path,
    snapshot: &Snapshot,
    ctx: &Context,
    connection: &Connection,
) -> Result<Repo, String> {
    let listing = Listing::read(dir)?;
    let looked = listing.look(dir, snapshot, ctx, &|_| ());
    if !ctx.github || !listing.has_worktrees() {
        return Ok(looked.repo);
    }
    let answer = github::merged(dir, connection);
    Ok(listing.with_answer(dir, &looked, snapshot, ctx, &answer))
}

/// Like `scan_repo`, with the merged pull requests already known.
pub fn scan_with(
    dir: &Path,
    snapshot: &Snapshot,
    ctx: &Context,
    merged: &[Merged],
) -> Result<Repo, String> {
    let listing = Listing::read(dir)?;
    let looked = listing.look(dir, snapshot, ctx, &|_| ());
    Ok(listing.with_answer(dir, &looked, snapshot, ctx, &Ok(merged.to_vec())))
}

/// The state of one worktree right before it is removed.
#[derive(Debug)]
pub(crate) struct Again {
    pub status: Status,
    pub reason: String,
    /// Full commit id.
    pub head: Option<String>,
    pub branch: Option<String>,
    pub folder_missing: bool,
    pub locked: bool,
    /// Every process that runs inside: its id and name.
    pub inside: Vec<(u32, String)>,
}

/// Looks at one worktree of `project` again. `merged` is the pull request that
/// was found to hold its HEAD commit; whoever asks makes sure that HEAD is
/// still the same.
pub(crate) fn look_again(
    project: &Path,
    path: &Path,
    snapshot: &Snapshot,
    ctx: &Context,
    merged: Option<&PullRequest>,
) -> Result<Again, String> {
    let listing = Listing::read(project)?;
    if listing.path != project {
        return Err(format!("{} is no longer the main checkout", project.display()));
    }
    let index = listing
        .entries
        .iter()
        .position(|entry| entry.path == path)
        .ok_or("Git no longer lists this worktree")?;
    let entry = &listing.entries[index];
    let has_remote_branches = Git::open(project)?.has_remote_branches()?;
    let inside = listing.inside(snapshot).swap_remove(index);
    let abandoned = listing.abandoned(snapshot, ctx);
    // Without anything shared: right before a removal, git is asked everything.
    let look = look_at(entry, &listing, has_remote_branches, None);
    let facts = listing.facts(entry, &look, &inside, &abandoned, None, merged.cloned());
    let (status, reason) = decide(&facts, ctx);
    Ok(Again {
        status,
        reason,
        head: entry.head.clone(),
        branch: entry.branch.clone(),
        folder_missing: facts.folder_missing,
        locked: facts.locked,
        inside: inside.iter().map(|process| (process.pid, called(process).1)).collect(),
    })
}

/// What git said about the worktrees of a repository, kept until GitHub answers.
pub(crate) struct Looked {
    /// As it is without a merged pull request.
    pub repo: Repo,
    /// In the order of the worktrees.
    looks: Vec<Look>,
    /// When git was done.
    at: Instant,
    shared: Option<Shared>,
}

/// A repository and its linked worktrees, as git lists them.
pub(crate) struct Listing {
    /// Normalized; identifies the repository.
    pub common_dir: PathBuf,
    path: PathBuf,
    /// Without the main checkout.
    entries: Vec<Entry>,
    patience: Arc<Patience>,
}

impl Listing {
    pub fn read(dir: &Path) -> Result<Self, String> {
        let mut entries = git::worktree_list(dir)?;
        for entry in &mut entries {
            entry.path = normalize(&entry.path);
        }
        let main = entries.remove(0);
        // Git names the main checkout after the folder around the repository.
        // When that is this one, there is no need to ask where it is.
        let own = dir.join(".git");
        let is_own =
            main.path == normalize(dir) && fs::symlink_metadata(&own).is_ok_and(|own| own.is_dir());
        let common_dir = if is_own { normalize(&own) } else { git::common_dir(dir)? };
        let path = project_path(dir, &main, &common_dir);

        let mut seen = HashSet::from([path.clone()]);
        entries.retain(|entry| seen.insert(entry.path.clone()));
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Self { common_dir, path, entries, patience: Arc::default() })
    }

    /// Without linked worktrees there is nothing to ask GitHub about.
    pub fn has_worktrees(&self) -> bool {
        !self.entries.is_empty()
    }

    pub fn place(&self) -> Place {
        let worktrees = self.entries.iter().map(|entry| entry.path.clone()).collect();
        Place { project: self.path.clone(), worktrees }
    }

    /// Asks git about every worktree, and describes them without GitHub. Each
    /// goes to `found` at once, in any order.
    pub fn look(
        &self,
        dir: &Path,
        snapshot: &Snapshot,
        ctx: &Context,
        found: &(dyn Fn(&Worktree) + Sync),
    ) -> Looked {
        let mut warnings = Vec::new();
        let mut has_remote_branches = false;
        let mut shared = None;
        if self.has_worktrees() {
            let settings = Git::open_shared(dir, &self.common_dir, &self.patience);
            let opened = settings.as_ref().map_err(String::clone);
            match opened.and_then(|git| git.has_remote_branches()) {
                Ok(found) => has_remote_branches = found,
                Err(error) => warnings.push(format!(
                    "Could not read the remote branches of {}: {error}",
                    self.path.display()
                )),
            }
            shared = settings.ok().map(|git| Shared::new(self, git, has_remote_branches, ctx));
        }
        let work: Vec<_> = self.entries.iter().zip(self.inside(snapshot)).collect();
        let looked = in_parallel(&work, |(entry, inside)| {
            let shared = shared.as_ref();
            let look = look_at(entry, self, has_remote_branches, shared);
            // Only a merged pull request makes a difference between them.
            let abandoned = HashSet::new();
            let facts = self.facts(entry, &look, inside, &abandoned, shared, None);
            let worktree = describe(entry, &self.path, facts, ctx);
            found(&worktree);
            (look, worktree)
        });
        let (looks, worktrees) = looked.into_iter().unzip();
        Looked {
            repo: Repo { path: self.path.clone(), worktrees, warnings },
            looks,
            at: Instant::now(),
            shared,
        }
    }

    /// The same repository with what GitHub said. Asks git only what matters
    /// because of a merged pull request.
    pub fn with_answer(
        &self,
        dir: &Path,
        looked: &Looked,
        snapshot: &Snapshot,
        ctx: &Context,
        answer: &Result<Vec<Merged>, String>,
    ) -> Repo {
        let mut repo = looked.repo.clone();
        let merged = match answer {
            Ok(merged) if merged.is_empty() => return repo,
            Ok(merged) => merged,
            Err(warning) => {
                repo.warnings.push(warning.clone());
                return repo;
            }
        };
        let shared = looked.shared.as_ref();
        let inside = self.inside(snapshot);
        // Only makes a difference for processes inside a worktree.
        let abandoned = match inside.iter().all(Vec::is_empty) {
            true => HashSet::new(),
            false => self.abandoned(snapshot, ctx),
        };
        // Asked by the first worktree that needs it. `None` when git cannot tell.
        let work_of_merged = OnceLock::new();
        let work_of_merged = || {
            let ask = || only_in_merged(&shared?.git, merged).ok();
            work_of_merged.get_or_init(ask).as_ref()
        };
        // What was seen that long ago may have changed since.
        let is_old = looked.at.elapsed() >= OLD;
        let entries_now = match is_old {
            true => Self::read(dir).map_or_else(|_| Vec::new(), |listing| listing.entries),
            false => Vec::new(),
        };
        let work: Vec<_> = self.entries.iter().zip(&looked.looks).zip(&inside).collect();
        let found = in_parallel(&work, |((entry, look), inside)| {
            // Without an answer, the other rules still hold.
            let git = &look.open.as_ref()?.git;
            let merged = merged_into(git, entry, merged, work_of_merged).ok().flatten()?;
            let again;
            let look = match is_old {
                // Commits that were added are in no merged pull request.
                true if !entries_now.contains(entry) => return None,
                true => {
                    again = look_at(entry, self, !look.facts.no_remote, shared);
                    &again
                }
                false => look,
            };
            let facts = self.facts(entry, look, inside, &abandoned, shared, Some(merged));
            Some(describe(entry, &self.path, facts, ctx))
        });
        for (worktree, found) in repo.worktrees.iter_mut().zip(found) {
            if let Some(found) = found {
                *worktree = found;
            }
        }
        repo
    }

    fn facts(
        &self,
        entry: &Entry,
        look: &Look,
        inside: &[&RawProcess],
        abandoned: &HashSet<u32>,
        shared: Option<&Shared>,
        merged: Option<PullRequest>,
    ) -> Facts {
        let mut facts = look.facts(entry, shared, merged);
        facts.open_in = most_telling(inside);
        let held: Vec<&RawProcess> =
            inside.iter().copied().filter(|process| !abandoned.contains(&process.pid)).collect();
        facts.held_by = most_telling(&held);
        facts.holds_worktree = self.entries.iter().any(|other| {
            other.path != entry.path && contains(&entry.path, &other.path) && other.path.exists()
        });
        facts.holds_repository = contains(&entry.path, &self.common_dir);
        facts
    }

    /// The processes in each worktree, in the order of `entries`.
    fn inside<'a>(&self, snapshot: &'a Snapshot) -> Vec<Vec<&'a RawProcess>> {
        let paths: Vec<&Path> = self.entries.iter().map(|entry| entry.path.as_path()).collect();
        let mut inside: Vec<Vec<&RawProcess>> = vec![Vec::new(); paths.len()];
        for process in &snapshot.processes {
            if let Some(cwd) = &process.cwd
                && let Some(index) = innermost(&paths, cwd)
            {
                inside[index].push(process);
            }
        }
        inside
    }

    /// Processes that nobody holds open any more. Agents, editors, shells,
    /// services and other things that are in no row are never among them.
    fn abandoned(&self, snapshot: &Snapshot, ctx: &Context) -> HashSet<u32> {
        let worked_in: HashSet<u32> = snapshot
            .processes
            .iter()
            .filter(|process| processes::is_worked_in(process))
            .map(|process| process.pid)
            .collect();
        let is_service = |pid: u32| {
            let mut processes = snapshot.processes.iter();
            processes.any(|process| process.pid == pid && process.service == Some(true))
        };
        processes::rows(snapshot, &[self.place()], ctx)
            .into_iter()
            .flatten()
            .filter(|row| row.status != Status::InUse)
            // A service manager keeps it running on purpose.
            .filter(|row| row.started_by.is_none() && !is_service(row.pid))
            .flat_map(|row| {
                let children = row.children.into_iter().map(|child| child.pid);
                children.chain([row.pid]).collect::<Vec<_>>()
            })
            .filter(|pid| !worked_in.contains(pid))
            .collect()
    }
}

/// The commits that can be the work of a merged pull request.
fn only_in_merged(git: &Git, merged: &[Merged]) -> Result<HashSet<String>, String> {
    let distinct = |id: fn(&Merged) -> &str| -> Vec<&str> {
        merged.iter().map(id).collect::<BTreeSet<_>>().into_iter().collect()
    };
    git.only_in_some(&distinct(|pr| &pr.head), &distinct(|pr| &pr.base))
}

/// The merged pull request that holds HEAD. An old commit of the branch it was
/// merged into is in it as well, but a worktree there has no work of its own.
fn merged_into<'a>(
    git: &Git,
    entry: &Entry,
    merged: &[Merged],
    work_of_merged: impl Fn() -> Option<&'a HashSet<String>>,
) -> Result<Option<PullRequest>, String> {
    let Some(head) = entry.head.as_deref() else { return Ok(None) };
    let same_branch = |pr: &Merged| Some(&pr.branch) == entry.branch.as_ref();
    let found = |pr: &Merged| Ok(Some(pr.pull_request.clone()));

    if let Some(pr) = merged.iter().find(|pr| pr.head == head && same_branch(pr)) {
        return found(pr);
    }
    // Whether HEAD was simply what the base branch once pointed to. Most pull
    // requests went to the same branch, so the answers are kept.
    let mut ordinary: HashMap<String, Result<Option<bool>, String>> = HashMap::new();
    let mut is_ordinary = |pr: &Merged| {
        if let Some(answer) = ordinary.get(&pr.base_branch) {
            return answer.clone();
        }
        let names = ["origin", "upstream"].map(|remote| {
            let refs = format!("refs/remotes/{remote}");
            [format!("{refs}/HEAD"), format!("{refs}/{}", pr.base_branch)]
        });
        let names = names.concat();
        let answer = git.was_tip_of(head, &names.iter().map(String::as_str).collect::<Vec<_>>());
        ordinary.insert(pr.base_branch.clone(), answer.clone());
        answer
    };
    for pr in merged.iter().filter(|pr| pr.head == head) {
        // Pushed straight to the base branch, both look the same.
        if is_ordinary(pr)? != Some(true) {
            return found(pr);
        }
    }

    if merged.is_empty() {
        return Ok(None);
    }
    let may_be_in_one = match work_of_merged() {
        Some(work) => work.contains(head),
        None => {
            let heads: Vec<&str> = merged.iter().map(|pr| pr.head.as_str()).collect();
            git.is_in_any(head, &heads)?
        }
    };
    if !may_be_in_one {
        return Ok(None);
    }
    let mut candidates: Vec<&Merged> = merged.iter().collect();
    candidates.sort_by_key(|pr| !same_branch(pr));
    let ends = merged.iter().flat_map(|pr| [pr.head.as_str(), pr.base.as_str()]);
    let ends: Vec<&str> = ends.collect();
    let mut holding = None;
    for (index, pr) in candidates.into_iter().enumerate() {
        // One walk instead of two questions for each pull request. It only
        // rules out: what is left is asked one by one, and so is everything
        // when it fails. Not worth it when the branch already tells which one.
        if index > 0 || !same_branch(pr) {
            let ids = holding.get_or_insert_with(|| git.which_have(head, &ends).ok());
            if ids.as_ref().is_some_and(|ids| !ids.contains(&pr.head) || ids.contains(&pr.base)) {
                continue;
            }
        }
        if matches!(is_ordinary(pr), Ok(None | Some(true))) {
            continue;
        }
        // Errors mean that a commit is missing here, so nothing is proved.
        if git.is_in(head, &pr.head) == Ok(true)
            && git.is_in(head, &pr.base) == Ok(false)
            && is_ordinary(pr)? == Some(false)
        {
            return found(pr);
        }
    }
    Ok(None)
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
    /// The same, without programs that nobody holds open any more.
    held_by: Option<String>,
    /// Holds the HEAD commit.
    merged: Option<PullRequest>,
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
    fn uncommitted(&self) -> u32 {
        self.changed.unwrap_or(0) + self.untracked.unwrap_or(0)
    }

    /// Whether everything here is known to be kept elsewhere, given that the
    /// commits are.
    fn nothing_to_lose(&self) -> bool {
        [self.changed, self.untracked, self.left] == [Some(0); 3]
            && self.unfinished.is_none()
            && self.unwatched == 0
            && self.problem.is_none()
            && !(self.locked
                || self.submodules
                || self.no_commits
                || self.holds_worktree
                || self.holds_repository
                || self.folder_missing)
    }

    /// Whether the worktree is described the same, whatever git's list of files
    /// says. That depends on the rules alone: they are tried with a list that
    /// has nothing to tell and with one that has everything.
    fn is_clear_without_list(&self, ctx: &Context) -> bool {
        let problem = self.problem.clone().or(Some(String::new()));
        let worst = Self { unwatched: 1, submodules: true, problem, ..self.clone() };
        decide(self, ctx) == decide(&worst, ctx)
    }

    fn note<T>(&mut self, what: &str, result: Result<T, String>) -> Option<T> {
        result
            .map_err(|error| {
                self.problem.get_or_insert(format!("Could not read {what}: {error}"));
            })
            .ok()
    }
}

/// What a scan asks git once for all worktrees of a repository, because
/// starting it takes long on Windows. Whatever is not in here is asked for each.
struct Shared {
    ctx: Context,
    git: Git,
    /// By HEAD commit. Empty when git could not tell for all of them.
    unpushed: HashMap<String, u32>,
    /// What worktrees left behind whose HEAD is pushed. `None` when only one of
    /// them has to ask, or when git could not tell for all of them.
    lost: Option<Lost>,
    /// Only read when the folder of a worktree is gone.
    records: OnceLock<Result<Records, String>>,
    /// By HEAD commit of the worktrees whose folder is gone. Empty when git could
    /// not tell for all of them.
    stranded: HashMap<String, u32>,
}

impl Shared {
    fn new(listing: &Listing, git: Git, has_remote_branches: bool, ctx: &Context) -> Self {
        let can_tell = has_remote_branches && git.config.has_remote;
        let with_head = listing.entries.iter();
        let with_head = with_head.filter_map(|entry| Some((entry, entry.head.as_deref()?)));
        // Without its folder, a worktree is asked about other things.
        let (mut there, gone): (Vec<_>, Vec<_>) =
            with_head.partition(|(entry, _)| entry.path.is_dir());
        if !can_tell {
            there.clear();
        }
        let heads: Vec<&str> = there.iter().map(|(_, head)| *head).collect();
        let unpushed = git.unpushed_from(&heads).unwrap_or_default();

        let pushed = there.iter().filter(|(_, head)| unpushed.get(*head) == Some(&0));
        let left = pushed.filter_map(|(entry, _)| {
            let git_dir = own_git_dir(&entry.path, &listing.common_dir).ok()?;
            let left = git::seems_left(&git_dir, entry.branch.is_none());
            (!left.is_empty()).then_some(left)
        });
        let left: Vec<Vec<String>> = left.collect();
        let lost = match left.len() {
            0 | 1 => None,
            _ => git.on_no_branch(left.into_iter().flatten().collect()).ok(),
        };
        // Asked from the repository, whose HEAD is not that of a worktree.
        let heads: Vec<&str> = gone.iter().map(|(_, head)| *head).collect();
        let stranded = git
            .also_for(&listing.common_dir)
            .and_then(|git| git.stranded_from(&heads).ok())
            .unwrap_or_default();
        Self { ctx: *ctx, git, unpushed, lost, records: OnceLock::new(), stranded }
    }

    /// `None` when the HEAD of `entry` is not on a remote branch: that has to
    /// be known to use it.
    fn lost(&self, entry: &Entry) -> Option<&Lost> {
        let head = entry.head.as_ref()?;
        self.lost.as_ref().filter(|_| self.unpushed.get(head) == Some(&0))
    }
}

/// What was read about one worktree. Nothing in it depends on GitHub.
struct Look {
    facts: Facts,
    /// `None` when the folder is gone or cannot be read. Then a merged pull
    /// request makes no difference.
    open: Option<Open>,
}

struct Open {
    git: Git,
    git_dir: PathBuf,
    changes: Result<Changed, String>,
    last_activity: Result<i64, String>,
    /// These two are only asked when they matter, and only once.
    left: OnceLock<Result<u32, String>>,
    listed: OnceLock<Result<Listed, String>>,
}

/// How many files `git::Changes` holds.
#[derive(Clone, Copy)]
struct Changed {
    changed: u32,
    untracked: u32,
    unclear: u32,
}

/// What git's list of files adds.
#[derive(Clone, Copy)]
struct Listed {
    unwatched: u32,
    submodules: bool,
}

fn look_at(
    entry: &Entry,
    listing: &Listing,
    has_remote_branches: bool,
    shared: Option<&Shared>,
) -> Look {
    let mut facts = Facts {
        locked: entry.locked,
        lock_reason: entry.lock_reason.clone(),
        no_commits: entry.head.is_none(),
        no_remote: !has_remote_branches,
        ..Facts::default()
    };
    let open = open(&mut facts, entry, listing, shared);
    Look { facts, open }
}

fn open(
    facts: &mut Facts,
    entry: &Entry,
    listing: &Listing,
    shared: Option<&Shared>,
) -> Option<Open> {
    let Listing { common_dir, patience, .. } = listing;
    let folder = match fs::metadata(&entry.path) {
        Ok(folder) if folder.is_dir() => folder,
        Err(error) if !is_gone(&error) => {
            facts.problem = Some(format!("Could not open the folder: {error}"));
            return None;
        }
        _ => {
            facts.folder_missing = true;
            look_at_record(facts, entry, listing, shared);
            return None;
        }
    };
    let git_dir = facts.note("it", own_git_dir(&entry.path, common_dir))?;
    let settings = shared
        .and_then(|shared| shared.git.also_for(&entry.path))
        .map_or_else(|| Git::open_with(&entry.path, patience), Ok);
    let git = facts.note("its git settings", settings)?;
    if git.config.names_folder
        && let Some(top) = facts.note("it", git::top_level(&entry.path))
        && top != entry.path
    {
        facts.note("it", Err::<(), _>(NOT_LINKED.into()));
        return None;
    }

    // Git before 2.31 does not list locks.
    facts.locked |= git_dir.join("locked").exists();
    facts.unfinished = unfinished(&git_dir);
    facts.no_remote |= !git.config.has_remote;
    if !facts.no_remote && !facts.no_commits {
        let known = shared.zip(entry.head.as_ref());
        let known = known.and_then(|(shared, head)| shared.unpushed.get(head).copied());
        let unpushed = known.map_or_else(|| git.unpushed_commits(), Ok);
        facts.unpushed = facts.note("which commits are pushed", unpushed);
    }

    let changes = git.changes();
    let nothing = git::Changes::default();
    let found = changes.as_ref().unwrap_or(&nothing);
    let files = [&found.changed, &found.untracked, &found.unclear];
    let files: Vec<&PathBuf> = files.into_iter().flatten().collect();
    let last_activity = last_activity(&folder, &entry.path, &git_dir, &git, &files);
    let changes = changes.map(|found| Changed {
        changed: found.changed.len() as u32,
        untracked: found.untracked.len() as u32,
        unclear: found.unclear.len() as u32,
    });
    let (left, listed) = (OnceLock::new(), OnceLock::new());
    Some(Open { git, git_dir, changes, last_activity, left, listed })
}

impl Look {
    fn facts(&self, entry: &Entry, shared: Option<&Shared>, merged: Option<PullRequest>) -> Facts {
        let mut facts = self.facts.clone();
        let Some(open) = &self.open else { return facts };
        facts.merged = merged;
        if facts.unpushed == Some(0) || facts.merged.is_some() {
            let left = open.left.get_or_init(|| open.ask_left(entry, shared));
            facts.left = facts.note("which commits it had before", left.clone());
        }

        let changes = facts.note("its changes", open.changes.clone());
        facts.changed = changes.map(|found| found.changed);
        facts.untracked = changes.map(|found| found.untracked);
        if let Some(Changed { unclear: unclear @ 1.., .. }) = changes {
            // Zero would say that nothing changed.
            facts.changed = facts.changed.filter(|changed| *changed > 0);
            let files = count(unclear.into(), "file");
            facts.problem.get_or_insert(format!("Could not compare {files} without a git filter"));
        }
        facts.last_activity = open.last_activity.as_ref().ok().copied();

        if !shared.is_some_and(|shared| facts.is_clear_without_list(&shared.ctx)) {
            let listed = open.listed.get_or_init(|| open.ask_listed(entry));
            if let Some(listed) = facts.note("its list of files", listed.clone()) {
                facts.unwatched = listed.unwatched;
                facts.submodules = listed.submodules;
            }
        }

        facts.note("when it last changed", open.last_activity.clone());
        facts
    }
}

impl Open {
    fn ask_left(&self, entry: &Entry, shared: Option<&Shared>) -> Result<u32, String> {
        let detached = entry.branch.is_none();
        if shared.is_some() && git::never_left_a_commit(&self.git_dir, detached) {
            return Ok(0);
        }
        match shared.and_then(|shared| shared.lost(entry)) {
            Some(lost) => self.git.left_commits_among(detached, lost),
            None => self.git.left_commits(detached),
        }
    }

    fn ask_listed(&self, entry: &Entry) -> Result<Listed, String> {
        let blind = self.git.blind_spots()?;
        // A skipped file that is not there has nothing to lose.
        let on_disk = |path: &&PathBuf| {
            !fs::symlink_metadata(entry.path.join(path)).is_err_and(|error| is_gone(&error))
        };
        Ok(Listed {
            unwatched: (blind.assumed.len() + blind.skipped.iter().filter(on_disk).count()) as u32,
            // Submodules of another branch leave their repositories here.
            submodules: blind.submodules || self.git_dir.join("modules").exists(),
        })
    }
}

/// What the repository still holds of a worktree whose folder is gone.
fn look_at_record(facts: &mut Facts, entry: &Entry, listing: &Listing, shared: Option<&Shared>) {
    let Listing { common_dir, patience, .. } = listing;
    let record = match shared {
        Some(shared) => record_of(&entry.path, shared.records.get_or_init(|| records(common_dir))),
        None => record_of(&entry.path, &records(common_dir)),
    };
    let Some(git_dir) = facts.note("what is left of it", record) else { return };
    facts.locked |= git_dir.join("locked").exists();
    facts.unfinished = unfinished(&git_dir);
    let id = git_dir.file_name().unwrap_or_default().to_string_lossy();
    if let Some(head) = &entry.head {
        let detached = entry.branch.is_none();
        let known = shared.and_then(|shared| shared.stranded.get(head).copied());
        facts.left = match known {
            Some(commits) if git::never_left_a_commit(&git_dir, detached) => Some(commits),
            _ => {
                let left = Git::open_with(common_dir, patience)
                    .and_then(|git| git.stranded_commits(&id, detached, head));
                facts.note("which commits it had", left)
            }
        };
    }
}

/// The folders where a repository keeps its side of the worktrees, by the path
/// of the worktree. More than one can name the same.
type Records = HashMap<PathBuf, Vec<PathBuf>>;

fn records(common_dir: &Path) -> Result<Records, String> {
    let entries = fs::read_dir(common_dir.join("worktrees")).map_err(|error| error.to_string())?;
    let entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    let paths = in_parallel(&entries, |record| {
        // It names the `.git` file in the worktree.
        let link = git::path_in(&record.join("gitdir")).ok()?;
        record.join(link).parent().map(normalize)
    });
    let mut records = Records::new();
    for (record, path) in entries.into_iter().zip(paths) {
        if let Some(path) = path {
            records.entry(path).or_default().push(record);
        }
    }
    Ok(records)
}

/// Where the repository keeps its side of the worktree at `path`.
fn record_of(path: &Path, records: &Result<Records, String>) -> Result<PathBuf, String> {
    match records.as_ref().map_err(String::clone)?.get(path).map(Vec::as_slice) {
        Some([record]) => Ok(record.clone()),
        _ => Err("the repository has no single record of it".into()),
    }
}

const NOT_LINKED: &str = "the folder is no longer linked to this repository";

/// The git directory of the worktree at `path`, after making sure that it is
/// this repository's. When its `.git` file is lost, git would look further up
/// and answer for whatever checkout is around it. Read without git, because
/// starting it twice for every worktree takes long on Windows.
fn own_git_dir(path: &Path, common_dir: &Path) -> Result<PathBuf, String> {
    git::linked_git_dir(path)
        .ok()
        .filter(|git_dir| git_dir.parent() == Some(&normalize(&common_dir.join("worktrees"))))
        .filter(|git_dir| git_dir.join("HEAD").exists())
        .ok_or_else(|| NOT_LINKED.into())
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
    if !has_history && !git.config.keeps_reflogs {
        return Err("git keeps no history of it".into());
    }
    if files.len() > MAX_TIMES {
        return Err("too many changed files".into());
    }
    for file in files {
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
        merged_pr: facts.merged,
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
    if let Some(merged) = &facts.merged {
        if let Some(program) = &facts.held_by {
            return (Status::InUse, format!("{program} is open in it"));
        }
        let since = ago(ctx.now - merged.merged_at);
        let fact = format!("Pull request #{} was merged {since}", merged.number);
        if facts.uncommitted() > 0 {
            let files = count(facts.uncommitted().into(), "uncommitted file");
            return (Status::Unknown, format!("{fact}, but it has {files}"));
        }
        if facts.nothing_to_lose() {
            return (Status::ProbablyDone, fact);
        }
    }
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
        return unknown(match (facts.unfinished, facts.left, facts.no_commits) {
            (Some(operation), ..) => format!("Folder is gone, with an unfinished {operation}"),
            (_, Some(commits @ 1..), _) => {
                format!("Folder is gone, with {} on no branch", count(commits.into(), "commit"))
            }
            (_, Some(0), _) | (_, None, true) => ONLY_LISTED.into(),
            _ => facts.problem.clone().unwrap_or("Folder is gone".into()),
        });
    }
    if facts.uncommitted() > 0 {
        return unknown(with_idle(count(facts.uncommitted().into(), "uncommitted file")));
    }
    if let Some(operation) = facts.unfinished {
        return unknown(with_idle(format!("Unfinished {operation}")));
    }
    if facts.merged.is_none()
        && let Some(commits @ 1..) = facts.unpushed
    {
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
    if facts.no_remote && facts.merged.is_none() {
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
        return unknown(format!("{ONLY_TOO_RECENT} {days}"));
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
    if idle < MINUTE { "just now".into() } else { format!("{} ago", duration(idle)) }
}

/// Names the process that says most about who is working there.
fn most_telling(processes: &[&RawProcess]) -> Option<String> {
    processes
        .iter()
        .map(|process| (called(process), process.pid))
        .min_by(|((a, _), a_pid), ((b, _), b_pid)| (a, a_pid).cmp(&(b, b_pid)))
        .map(|((_, name), _)| name)
}

/// What to call a process, and how much it tells: an agent, then something
/// that serves a port, then any program, then a shell.
fn called(process: &RawProcess) -> (u8, String) {
    const SHELLS: [&str; 11] =
        ["sh", "bash", "zsh", "fish", "dash", "ksh", "nu", "cmd", "powershell", "pwsh", "conhost"];
    let name = processes::program(&process.name).to_owned();
    let (rank, name) = match processes::agent(process) {
        Some(agent) => (0, agent.name().to_owned()),
        None if !process.ports.is_empty() => (1, name),
        None if SHELLS.contains(&name.to_ascii_lowercase().as_str()) => (3, name),
        None => (2, name),
    };
    (rank, if name.is_empty() { format!("Process {}", process.pid) } else { name })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Agent, Limits, Port};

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

    /// Every mix of facts, and whatever the list of files could add to them.
    #[test]
    fn the_list_of_files_is_only_left_out_when_it_changes_nothing() {
        let ctx = Context { now: NOW, limits: Limits::default(), github: false };
        let known = [None, Some(0), Some(1)];
        let idle = [None, Some(HOUR), Some(2 * DAY), Some(9 * DAY), Some(-DAY)];
        let (mut left_out, mut asked) = (0, 0);
        for mix in 0..3 * 3 * 3 * 5 * 128 {
            let mut rest = mix;
            let mut pick = |choices: usize| {
                let choice = rest % choices;
                rest /= choices;
                choice
            };
            let facts = Facts {
                changed: known[pick(3)],
                unpushed: known[pick(3)],
                left: known[pick(3)],
                last_activity: idle[pick(5)].map(|idle| NOW - idle),
                merged: merged(0).merged.filter(|_| pick(2) == 1),
                locked: pick(2) == 1,
                no_commits: pick(2) == 1,
                no_remote: pick(2) == 1,
                unfinished: (pick(2) == 1).then_some("merge"),
                problem: (pick(2) == 1).then(|| "Broken".into()),
                untracked: Some(pick(2) as u32),
                ..Facts::default()
            };
            if !facts.is_clear_without_list(&ctx) {
                asked += 1;
                continue;
            }
            left_out += 1;
            // What else is only known later.
            for later in 0..5 {
                let expected = Facts {
                    open_in: [1, 2].contains(&later).then(|| "vim".into()),
                    held_by: (later == 2).then(|| "vim".into()),
                    holds_worktree: later == 3,
                    holds_repository: later == 4,
                    ..facts.clone()
                };
                for list in 1..8 {
                    let list = Facts {
                        unwatched: list & 1,
                        submodules: list & 2 != 0,
                        problem: facts.problem.clone().or((list & 4 != 0).then(|| "No".into())),
                        ..expected.clone()
                    };
                    assert_eq!(decide(&list, &ctx), decide(&expected, &ctx), "{list:?}");
                }
            }
        }
        assert!(left_out > 0 && asked > 0);
        for idle in [2 * DAY, 9 * DAY] {
            assert!(!clean(idle).is_clear_without_list(&ctx), "it could be done");
        }
        assert!(clean(HOUR).is_clear_without_list(&ctx));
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

    fn merged(idle: i64) -> Facts {
        let pull_request = PullRequest {
            number: 12,
            title: "Fix login".into(),
            url: "https://github.com/me/app/pull/12".into(),
            merged_at: NOW - 2 * DAY,
        };
        // Its remote branch is gone.
        Facts { merged: Some(pull_request), unpushed: Some(3), ..clean(idle) }
    }

    #[test]
    fn a_merged_pull_request_is_enough() {
        let done = (Status::ProbablyDone, "Pull request #12 was merged 2 days ago".into());
        assert_eq!(judge(merged(0)), done);
        assert_eq!(judge(Facts { last_activity: None, ..merged(0) }), done);
        assert_eq!(judge(Facts { no_remote: true, unpushed: None, ..merged(0) }), done);
        let server = || Some("node".to_owned());
        assert_eq!(judge(Facts { open_in: server(), ..merged(0) }), done);
        assert_eq!(
            judge(Facts { open_in: server(), held_by: server(), ..merged(0) }),
            (Status::InUse, "node is open in it".into())
        );
    }

    #[test]
    fn a_merged_pull_request_does_not_hide_what_would_be_lost() {
        let old = || merged(5 * DAY);
        is_unknown(
            Facts { untracked: Some(2), ..merged(0) },
            "Pull request #12 was merged 2 days ago, but it has 2 uncommitted files",
        );
        is_unknown(Facts { left: Some(1), ..old() }, "1 commit left on no branch, idle 5 days");
        is_unknown(Facts { left: None, ..old() }, "Could not be checked completely");
        is_unknown(Facts { changed: None, ..old() }, "Could not be checked completely");
        is_unknown(Facts { locked: true, ..old() }, "Locked");
        is_unknown(Facts { unfinished: Some("merge"), ..old() }, "Unfinished merge, idle 5 days");
        is_unknown(Facts { submodules: true, ..old() }, "Has submodules, which are not checked");
        is_unknown(Facts { holds_worktree: true, ..old() }, "Another worktree is inside it");
        is_unknown(Facts { holds_repository: true, ..old() }, "The repository itself is inside it");
        is_unknown(Facts { unwatched: 1, ..old() }, "Git is set to ignore changes in 1 file");
        is_unknown(Facts { problem: Some("Could not x".into()), ..old() }, "Could not x");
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

    #[test]
    fn knows_agents_by_their_command() {
        let name = |args: &[&str]| {
            let args = args.iter().map(|arg| (*arg).to_owned()).collect();
            processes::agent(&RawProcess { args, ..RawProcess::default() }).map(Agent::name)
        };
        assert_eq!(name(&["/opt/cursor-agent"]), Some("Cursor"));
        assert_eq!(name(&["codex.exe"]), Some("Codex"));
        for (script, agent) in [
            ("/x/node_modules/@anthropic-ai/claude-code/cli.js", Some("Claude Code")),
            (r"C:\x\node_modules\@openai\codex\bin\codex.js", Some("Codex")),
            ("/home/me/.local/bin/claude", Some("Claude Code")),
            ("/code/app/server.js", None),
        ] {
            assert_eq!(name(&["node", script]), agent, "{script}");
            // Only something to work on for other programs.
            assert_eq!(name(&["vim", script]), None, "{script}");
        }
    }
}
