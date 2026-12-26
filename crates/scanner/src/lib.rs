//! Finds the git worktrees, processes and containers that coding agents leave
//! behind. A scan only looks. `cleanup` is the one module that changes things,
//! after the person agreed.

pub mod agents;
pub mod cleanup;
pub mod command;
pub mod discover;
pub mod disk;
pub mod docker;
pub mod git;
pub mod github;
mod lfs;
pub mod model;
pub mod paths;
pub mod processes;
mod time;
pub mod worktrees;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Sender},
    },
    thread::Scope,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use discover::Discovery;
use model::{Limits, Project, Report, SCHEMA_VERSION, Worktree};
use processes::Place;
use worktrees::{Listing, Repo};

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Folders to search for repositories.
    pub roots: Vec<PathBuf>,
    pub limits: Limits,
    /// Ask GitHub which pull requests were merged. Uses the network.
    pub github: bool,
}

/// What the status rules need to know besides the item itself.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    /// Milliseconds since the Unix epoch.
    pub now: i64,
    pub limits: Limits,
    /// Whether GitHub may be asked about merged pull requests.
    pub github: bool,
}

/// How long the rest of a scan waits for Docker and GitHub before it is shown
/// without.
const LATE: Duration = Duration::from_millis(500);

/// How long after an early report the next one may follow.
const PAUSE: Duration = Duration::from_millis(100);

/// What an early report says while it waits.
pub const WAITING_FOR_DOCKER: &str = "Docker has not answered yet.";
pub const WAITING_FOR_GITHUB: &str = "GitHub has not answered yet.";

/// What a scan has so far. Only for looking.
#[derive(Debug, Clone)]
pub struct Early {
    pub report: Report,
    /// Every project was looked at, and only Docker or GitHub is late.
    pub found_all: bool,
}

/// Which search led to a repository, and its place among what that found.
type At = (usize, usize);

/// What the threads of a scan tell the one that makes the reports.
enum News {
    /// With the repositories that containers lead to.
    Docker(docker::Snapshot, Vec<PathBuf>),
    /// The repositories that something runs in.
    Processes(Vec<PathBuf>),
    /// The repositories in the chosen folders and in those of the agents.
    Folders(Discovery),
    /// Git listed the worktrees of a repository.
    Listed(At, Found),
    Worktree(At, Worktree),
    /// Every worktree of a repository was looked at.
    Looked(At, Repo),
    Unreadable(At, String),
    /// Everything that one search found was looked at.
    LookedAtAll {
        /// And GitHub was asked about it.
        asks: bool,
    },
    /// The same repositories with what GitHub said.
    GitHub(Vec<(At, Repo)>),
    /// A thread panicked, and the scan will too.
    Broken,
}

/// A repository, as far as it was looked at.
#[derive(Clone)]
struct Found {
    /// With all of its worktrees from the start.
    place: Place,
    repo: Repo,
}

/// What the threads of a scan share.
struct Scan {
    ctx: Context,
    connection: github::Connection,
    /// Where the repositories are that a search has found.
    known: Mutex<HashSet<PathBuf>>,
    /// The same, as git says it.
    listed: Mutex<HashSet<PathBuf>>,
    snapshot: OnceLock<processes::Snapshot>,
}

impl Scan {
    /// Looks at the repositories that one search found, and tells about each
    /// worktree as soon as it is known. GitHub is asked in the meantime.
    fn look(
        &self,
        search: usize,
        dirs: &[PathBuf],
        snapshot: &processes::Snapshot,
        sender: &Sender<News>,
    ) {
        let ctx = &self.ctx;
        // Nobody listens any more once another thread has panicked.
        let tell = |news| drop(sender.send(news));
        let mut dirs: Vec<(At, &PathBuf)> =
            dirs.iter().enumerate().map(|(index, dir)| ((search, index), dir)).collect();
        // Those with something to show go first. Most have no linked worktrees.
        dirs.sort_by_cached_key(|(_, dir)| {
            let git = dir.join(".git");
            git.is_dir() && !git.join("worktrees").is_dir()
        });
        let read = |at: At, dir: &Path| match Listing::read(dir) {
            Ok(listing) => {
                let is_new = self.listed.lock().unwrap().insert(listing.common_dir.clone());
                is_new.then(|| {
                    let place = listing.place();
                    let path = place.project.clone();
                    let repo = Repo { path, worktrees: Vec::new(), warnings: Vec::new() };
                    tell(News::Listed(at, Found { place, repo }));
                    listing
                })
            }
            Err(error) => {
                let warning = format!("Could not read {}: {error}", dir.display());
                tell(News::Unreadable(at, warning));
                None
            }
        };
        let (ask, questions) = mpsc::channel();
        let questions = Mutex::new(questions);
        std::thread::scope(|scope| {
            // Each of these answers until there are no more questions.
            let answers = ctx.github.then(|| {
                let answer = |_: &()| {
                    let next = || questions.lock().unwrap().recv().ok();
                    let questions = std::iter::from_fn(next);
                    let answered = questions
                        .map(|(at, dir): (At, &Path)| (at, github::merged(dir, &self.connection)));
                    answered.collect::<Vec<_>>()
                };
                let some = vec![(); threads().min(dirs.len())];
                scope.spawn(move || in_parallel(&some, answer))
            });
            let looked = in_parallel(&dirs, |(at, dir)| {
                let listing = read(*at, dir)?;
                if ctx.github && listing.has_worktrees() {
                    let _ = ask.send((*at, dir.as_path()));
                }
                let found = |worktree: &Worktree| tell(News::Worktree(*at, worktree.clone()));
                let looked = listing.look(dir, snapshot, ctx, &found);
                tell(News::Looked(*at, looked.repo.clone()));
                Some((*at, (*dir, listing, looked)))
            });
            drop(ask);
            let asks = |(_, listing, _): &(_, Listing, _)| ctx.github && listing.has_worktrees();
            let looked: HashMap<At, _> =
                looked.into_iter().flatten().filter(|(_, it)| asks(it)).collect();
            tell(News::LookedAtAll { asks: !looked.is_empty() });
            let Some(answers) = answers.filter(|_| !looked.is_empty()) else { return };
            let answers = answers.join().unwrap_or_else(|panic| resume_unwind(panic)).concat();
            tell(News::GitHub(in_parallel(&answers, |(at, merged)| {
                let (dir, listing, looked) = &looked[at];
                (*at, listing.with_answer(dir, looked, snapshot, ctx, merged))
            })));
        });
    }
}

/// Runs a part of a scan on a thread of its own.
fn start<'scope>(
    scope: &'scope Scope<'scope, '_>,
    sender: &Sender<News>,
    work: impl FnOnce(&Sender<News>) + Send + 'scope,
) {
    let sender = sender.clone();
    scope.spawn(move || {
        if let Err(panic) = catch_unwind(AssertUnwindSafe(|| work(&sender))) {
            let _ = sender.send(News::Broken);
            resume_unwind(panic);
        }
    });
}

/// What has come in, and what is still on its way.
struct SoFar {
    repos: BTreeMap<At, Found>,
    unreadable: BTreeMap<At, String>,
    folder_warnings: Vec<String>,
    containers: Option<docker::Snapshot>,
    /// For processes and in folders.
    searches: usize,
    /// Searches whose repositories are being looked at.
    looking: usize,
    /// Questions to GitHub without an answer.
    asking: usize,
}

impl SoFar {
    /// Returns repositories to look at.
    fn hear(&mut self, news: News) -> Vec<PathBuf> {
        match news {
            News::Docker(containers, repos) => {
                self.containers = Some(containers);
                return repos;
            }
            News::Processes(repos) => {
                self.searches -= 1;
                return repos;
            }
            News::Folders(found) => {
                self.searches -= 1;
                self.folder_warnings = found.warnings;
                return found.repos;
            }
            News::Listed(at, found) => drop(self.repos.insert(at, found)),
            News::Worktree(at, worktree) => {
                self.repos.entry(at).and_modify(|found| found.repo.worktrees.push(worktree));
            }
            News::Looked(at, repo) => self.replace(at, repo),
            News::Unreadable(at, warning) => drop(self.unreadable.insert(at, warning)),
            News::LookedAtAll { asks } => {
                self.looking -= 1;
                self.asking += usize::from(asks);
            }
            News::GitHub(repos) => {
                self.asking -= 1;
                repos.into_iter().for_each(|(at, repo)| self.replace(at, repo));
            }
            News::Broken => {}
        }
        Vec::new()
    }

    fn replace(&mut self, at: At, repo: Repo) {
        self.repos.entry(at).and_modify(|found| found.repo = repo);
    }

    fn found_all(&self) -> bool {
        self.searches == 0 && self.looking == 0
    }

    fn is_complete(&self) -> bool {
        self.found_all() && self.asking == 0 && self.containers.is_some()
    }

    fn report(&self, snapshot: &processes::Snapshot, ctx: &Context, started: Instant) -> Report {
        let mut warnings = [&snapshot.warnings[..], &self.folder_warnings].concat();
        warnings.extend(self.unreadable.values().cloned());
        warnings.extend(self.repos.values().flat_map(|found| &found.repo.warnings).cloned());
        // Before that, a container may seem to belong to no project.
        let containers = self.containers.clone().filter(|_| self.found_all());
        if self.found_all() {
            warnings.extend(containers.is_none().then(|| WAITING_FOR_DOCKER.into()));
            warnings.extend((self.asking > 0).then(|| WAITING_FOR_GITHUB.into()));
        }
        let repos = self.repos.values().cloned().collect();
        put_together(repos, snapshot, containers.unwrap_or_default(), warnings, ctx, started)
    }
}

pub fn scan(options: &Options) -> Report {
    scan_showing(options, &|_| ())
}

/// The same. `early` gets what there is so far while the scan goes on.
pub fn scan_showing(options: &Options, early: &dyn Fn(Early)) -> Report {
    let started = Instant::now();
    let scan = &Scan {
        ctx: Context { now: now_ms(), limits: options.limits, github: options.github },
        connection: github::Connection::default(),
        known: Mutex::default(),
        listed: Mutex::default(),
        snapshot: OnceLock::new(),
    };

    std::thread::scope(|scope| {
        let (sender, news) = mpsc::channel();
        start(scope, &sender, |sender| {
            let found = catch_unwind(docker::snapshot).unwrap_or_default();
            let repos = discover::repos_above(&found.folders(), &scan.known);
            let _ = sender.send(News::Docker(found, repos));
        });
        start(scope, &sender, |sender| {
            let snapshot = scan.snapshot.get_or_init(processes::snapshot);
            let folders: Vec<PathBuf> =
                snapshot.processes.iter().filter_map(|process| process.cwd.clone()).collect();
            let repos = discover::repos_above(&folders, &scan.known);
            let _ = sender.send(News::Processes(repos));
        });
        start(scope, &sender, |sender| {
            let found = discover::find_repos(&options.roots, &scan.known);
            let _ = sender.send(News::Folders(found));
        });

        let mut so_far = SoFar {
            repos: BTreeMap::new(),
            unreadable: BTreeMap::new(),
            folder_warnings: Vec::new(),
            containers: None,
            searches: 2,
            looking: 0,
            asking: 0,
        };
        // A status depends on what runs, so the processes have to be known.
        let mut waiting = Vec::new();
        let mut searches = 0..;
        // When to show an early report, and from when on Docker and GitHub are late.
        let (mut next, mut late) = (started + PAUSE, None);
        let (mut changed, mut was_late) = (false, false);
        while !so_far.is_complete() {
            let found_all = so_far.found_all();
            let now = Instant::now();
            let is_late = found_all && now >= *late.get_or_insert(now + LATE);
            changed |= is_late && !was_late;
            was_late |= is_late;
            let snapshot = scan.snapshot.get();
            if let Some(snapshot) = snapshot.filter(|_| changed && now >= next) {
                let report = so_far.report(snapshot, &scan.ctx, started);
                early(Early { report, found_all: is_late });
                changed = false;
                next = Instant::now() + PAUSE;
            }
            let next = (changed && snapshot.is_some()).then_some(next);
            let until = next.into_iter().chain(late.filter(|_| found_all && !is_late)).min();
            let left = |until: Instant| until.saturating_duration_since(Instant::now());
            match news.recv_timeout(until.map_or(command::NO_LIMIT, left)) {
                // The scope ends with the same panic.
                Ok(News::Broken) => break,
                Ok(news) => {
                    waiting.push(so_far.hear(news));
                    changed = true;
                }
                Err(_) => {}
            }
            let Some(snapshot) = scan.snapshot.get() else { continue };
            for repos in waiting.drain(..).filter(|repos| !repos.is_empty()) {
                so_far.looking += 1;
                let search = searches.next().unwrap_or_default();
                start(scope, &sender, move |sender| scan.look(search, &repos, snapshot, sender));
            }
        }
        let empty = processes::Snapshot::default();
        so_far.report(scan.snapshot.get().unwrap_or(&empty), &scan.ctx, started)
    })
}

/// Sorts what was found into projects.
fn put_together(
    mut repos: Vec<Found>,
    snapshot: &processes::Snapshot,
    containers: docker::Snapshot,
    mut warnings: Vec<String>,
    ctx: &Context,
    started: Instant,
) -> Report {
    repos.sort_by(|a, b| a.repo.path.cmp(&b.repo.path));
    let (places, repos): (Vec<Place>, Vec<Repo>) =
        repos.into_iter().map(|found| (found.place, found.repo)).unzip();
    let rows = processes::rows(snapshot, &places, ctx);
    let docker = docker::assign(containers, &places, ctx);
    warnings.extend(docker.warnings);
    // One cause, such as a missing `gh`, can show up in every repository.
    let mut said = HashSet::new();
    warnings.retain(|warning| said.insert(warning.clone()));

    let projects = repos
        .into_iter()
        .zip(rows)
        .zip(docker.projects)
        .map(|((repo, processes), docker)| Project {
            name: repo
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| repo.path.display().to_string()),
            path: repo.path,
            worktrees: repo.worktrees,
            processes,
            docker,
        })
        .filter(|project| {
            !project.worktrees.is_empty()
                || !project.processes.is_empty()
                || !project.docker.is_empty()
        })
        .collect();

    Report {
        schema_version: SCHEMA_VERSION,
        scanned_at: ctx.now,
        duration_ms: started.elapsed().as_millis() as u64,
        limits: ctx.limits,
        projects,
        other: docker.other,
        warnings,
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// One for each core, and some more on a small machine: much of a scan is
/// waiting for programs to start and for the disk.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(8, |cores| cores.get()).clamp(8, 24)
}

/// Runs `work` on every item using a few threads and keeps the order.
pub(crate) fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = threads().min(items.len());
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some((index, item)) = {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    items.get(index).map(|item| (index, item))
                } {
                    let result = work(item);
                    done.lock().unwrap().push((index, result));
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by_key(|(index, _)| *index);
    done.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn in_parallel_keeps_the_order() {
        let items: Vec<u32> = (0..100).collect();
        assert_eq!(
            super::in_parallel(&items, |n| n * 2),
            items.iter().map(|n| n * 2).collect::<Vec<_>>()
        );
        assert!(super::in_parallel(&[] as &[u32], |n| *n).is_empty());
    }
}
