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
pub mod model;
pub mod paths;
pub mod processes;
pub mod worktrees;

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use model::{Limits, Project, Report, SCHEMA_VERSION};
use worktrees::Repo;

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

pub fn scan(options: &Options) -> Report {
    let started = Instant::now();
    let ctx = Context { now: now_ms(), limits: options.limits, github: options.github };

    let (snapshot, containers) = std::thread::scope(|scope| {
        let containers = scope.spawn(docker::snapshot);
        (processes::snapshot(), containers.join().unwrap_or_default())
    });
    let mut warnings = snapshot.warnings.clone();

    let mut dirs: Vec<PathBuf> =
        snapshot.processes.iter().filter_map(|process| process.cwd.clone()).collect();
    dirs.extend(containers.folders());
    let found = discover::find_repos(&options.roots, &dirs);
    warnings.extend(found.warnings);

    let mut seen = HashSet::new();
    let mut repo_dirs = Vec::new();
    for (dir, common) in in_parallel(&found.repos, |dir| (dir.clone(), worktrees::common_dir(dir)))
    {
        match common {
            Ok(common) if seen.insert(common.clone()) => repo_dirs.push(dir),
            Ok(_) => {}
            Err(error) => warnings.push(format!("Could not read {}: {error}", dir.display())),
        }
    }

    let connection = github::Connection::default();
    let mut repos: Vec<Repo> = Vec::new();
    for (dir, repo) in in_parallel(&repo_dirs, |dir| {
        (dir.clone(), worktrees::scan_repo(dir, &snapshot, &ctx, &connection))
    }) {
        match repo {
            Ok(repo) => {
                warnings.extend(repo.warnings.iter().cloned());
                repos.push(repo);
            }
            Err(error) => warnings.push(format!("Could not read {}: {error}", dir.display())),
        }
    }
    repos.sort_by(|a, b| a.path.cmp(&b.path));

    let places: Vec<processes::Place> = repos
        .iter()
        .map(|repo| processes::Place {
            project: repo.path.clone(),
            worktrees: repo.worktrees.iter().map(|worktree| worktree.path.clone()).collect(),
        })
        .collect();
    let rows = processes::rows(&snapshot, &places, &ctx);
    let docker = docker::assign(containers, &places, &ctx);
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
        limits: options.limits,
        projects,
        other: docker.other,
        warnings,
    }
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// One for each core, and some more on a small machine: much of a scan is
/// waiting for programs to start and for the disk.
fn threads() -> usize {
    std::thread::available_parallelism().map_or(4, |cores| cores.get()).clamp(8, 24)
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
