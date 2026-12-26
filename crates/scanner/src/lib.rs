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
    collections::HashSet,
    panic::catch_unwind,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use github::Merged;
use model::{Limits, Project, Report, SCHEMA_VERSION};
use worktrees::{Listing, Looked, Repo};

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

/// What an early report says while it waits.
pub const WAITING_FOR_DOCKER: &str = "Docker has not answered yet.";
pub const WAITING_FOR_GITHUB: &str = "GitHub has not answered yet.";

/// Repositories that were read together.
struct Batch {
    warnings: Vec<String>,
    listings: Vec<(PathBuf, Listing)>,
    looked: Vec<Looked>,
}

impl Batch {
    /// Adds what GitHub said about each repository.
    fn hear(
        &mut self,
        merged: &[Result<Vec<Merged>, String>],
        snapshot: &processes::Snapshot,
        ctx: &Context,
    ) {
        let work: Vec<_> = self.listings.iter().zip(&self.looked).zip(merged).collect();
        let repos = in_parallel(&work, |(((dir, listing), looked), merged)| {
            listing.with_answer(dir, looked, snapshot, ctx, merged)
        });
        for (looked, repo) in self.looked.iter_mut().zip(repos) {
            looked.repo = repo;
        }
    }
}

enum Answer {
    Docker(docker::Snapshot),
    /// For the batch with this index, one for each of its repositories.
    GitHub(usize, Vec<Result<Vec<Merged>, String>>),
}

pub fn scan(options: &Options) -> Report {
    scan_showing(options, &|_| ())
}

/// The same. When Docker or GitHub takes long to answer, `early` gets everything
/// else first, only for looking, and again once one of the two has answered.
pub fn scan_showing(options: &Options, early: &dyn Fn(Report)) -> Report {
    let started = Instant::now();
    let ctx = Context { now: now_ms(), limits: options.limits, github: options.github };
    let connection = &github::Connection::default();

    std::thread::scope(|scope| {
        let (sender, answers) = mpsc::channel();
        let tell = sender.clone();
        scope.spawn(move || {
            let found = catch_unwind(docker::snapshot).unwrap_or_default();
            let _ = tell.send(Answer::Docker(found));
        });
        let snapshot = processes::snapshot();
        let mut warnings = snapshot.warnings.clone();
        let folders: Vec<PathBuf> =
            snapshot.processes.iter().filter_map(|process| process.cwd.clone()).collect();
        let found = discover::find_repos(&options.roots, &folders);
        warnings.extend(found.warnings);

        let mut seen = HashSet::new();
        // GitHub is asked while git looks at the worktrees.
        let mut read = |dirs: &[PathBuf], batches: &mut Vec<Batch>, sender: Sender<Answer>| {
            let (mut listings, mut warnings) = (Vec::new(), Vec::new());
            for (dir, listing) in in_parallel(dirs, |dir| (dir.clone(), Listing::read(dir))) {
                match listing {
                    Ok(listing) if seen.insert(listing.common_dir.clone()) => {
                        listings.push((dir, listing));
                    }
                    Ok(_) => {}
                    Err(error) => {
                        warnings.push(format!("Could not read {}: {error}", dir.display()));
                    }
                }
            }
            let ask = ctx.github && listings.iter().any(|(_, listing)| listing.has_worktrees());
            if ask {
                let index = batches.len();
                let about = |(dir, listing): &(PathBuf, Listing)| {
                    listing.has_worktrees().then(|| dir.clone())
                };
                let about: Vec<Option<PathBuf>> = listings.iter().map(about).collect();
                scope.spawn(move || {
                    let merged = in_parallel(&about, |dir| match dir {
                        Some(dir) => github::merged(dir, connection),
                        None => Ok(Vec::new()),
                    });
                    let _ = sender.send(Answer::GitHub(index, merged));
                });
            }
            let looked =
                in_parallel(&listings, |(dir, listing)| listing.look(dir, &snapshot, &ctx));
            batches.push(Batch { warnings, listings, looked });
            usize::from(ask)
        };
        let mut batches = Vec::new();
        let mut asking = read(&found.repos, &mut batches, sender.clone());

        let report = |batches: &[Batch], containers: Option<docker::Snapshot>, asking: usize| {
            let mut warnings = warnings.clone();
            let mut repos = Vec::new();
            for batch in batches {
                warnings.extend(batch.warnings.iter().cloned());
                repos.extend(batch.looked.iter().map(|looked| looked.repo.clone()));
                let said = batch.looked.iter().flat_map(|looked| &looked.repo.warnings);
                warnings.extend(said.cloned());
            }
            warnings.extend(containers.is_none().then(|| WAITING_FOR_DOCKER.into()));
            warnings.extend((asking > 0).then(|| WAITING_FOR_GITHUB.into()));
            put_together(repos, &snapshot, containers.unwrap_or_default(), warnings, &ctx, started)
        };

        let mut containers = None;
        // Only Docker can lead to more repositories to ask GitHub about.
        let mut sender = Some(sender);
        let late = Instant::now() + LATE;
        let mut shown = false;
        while containers.is_none() || asking > 0 {
            let wait = match shown {
                true => command::NO_LIMIT,
                false => late.saturating_duration_since(Instant::now()),
            };
            match answers.recv_timeout(wait) {
                Ok(Answer::Docker(found_in_docker)) => {
                    let more =
                        discover::repos_above(&found_in_docker.folders(), &found.common_dirs);
                    containers = Some(found_in_docker);
                    if let Some(sender) = sender.take() {
                        asking += read(&more, &mut batches, sender);
                    }
                }
                Ok(Answer::GitHub(index, merged)) => {
                    batches[index].hear(&merged, &snapshot, &ctx);
                    asking -= 1;
                }
                Err(RecvTimeoutError::Timeout) => shown = true,
                // A thread panicked, and this scope will too.
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if shown && (containers.is_none() || asking > 0) {
                early(report(&batches, containers.clone(), asking));
            }
        }
        report(&batches, containers, asking)
    })
}

/// Sorts what was found into projects.
fn put_together(
    mut repos: Vec<Repo>,
    snapshot: &processes::Snapshot,
    containers: docker::Snapshot,
    mut warnings: Vec<String>,
    ctx: &Context,
    started: Instant,
) -> Report {
    repos.sort_by(|a, b| a.path.cmp(&b.path));
    let places: Vec<processes::Place> = repos
        .iter()
        .map(|repo| processes::Place {
            project: repo.path.clone(),
            worktrees: repo.worktrees.iter().map(|worktree| worktree.path.clone()).collect(),
        })
        .collect();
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
