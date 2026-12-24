//! Reads containers and volumes through the `docker` command, if it is there.

mod cli;
mod inspect;
mod time;

#[cfg(test)]
mod tests;

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use crate::{
    Context, agents,
    model::{Agent, Container, Status, Volume},
    paths::{contains, normalize},
    processes::Place,
};
pub(crate) use cli::stay_with;
pub use cli::volume_sizes;
use inspect::{RawContainer, RawVolume, State};

#[derive(Debug, Default)]
pub struct Found {
    /// In the same order as `places`.
    pub projects: Vec<crate::model::Docker>,
    pub other: crate::model::Docker,
    pub warnings: Vec<String>,
    /// The engine that was asked. `None` when it is Podman's or was not found.
    pub host: Option<String>,
}

/// What Docker says, before anything is decided about it.
#[derive(Debug, Default)]
pub struct Snapshot {
    containers: Vec<RawContainer>,
    volumes: Vec<RawVolume>,
    /// Some containers could not be read, so a volume that looks unused may
    /// belong to one of them.
    containers_missed: bool,
    warnings: Vec<String>,
    host: Option<String>,
}

/// Gives up when Docker does not answer. Without Docker there is nothing in it.
pub fn snapshot() -> Snapshot {
    read(None)
}

/// The same with only these volumes. Many take long to read, and this happens
/// before each cleanup.
pub fn snapshot_with(volumes: &[String]) -> Snapshot {
    read(Some(volumes))
}

fn read(volumes: Option<&[String]>) -> Snapshot {
    let mut snapshot = cli::read(volumes).unwrap_or_else(|why| Snapshot {
        warnings: why.into_iter().collect(),
        ..Snapshot::default()
    });
    for container in &mut snapshot.containers {
        container.folder = container.folder.take().map(|folder| normalize(&folder));
        container.binds = container.binds.iter().map(|bind| normalize(bind)).collect();
    }
    snapshot
}

impl Snapshot {
    /// Folders containers were started for; they may lead to repositories.
    pub fn folders(&self) -> Vec<PathBuf> {
        self.containers.iter().filter_map(|container| container.folder.clone()).collect()
    }
}

/// Decides each status and sorts everything into its project.
pub fn assign(snapshot: Snapshot, places: &[Place], ctx: &Context) -> Found {
    let mut found = Found {
        projects: places.iter().map(|_| Default::default()).collect(),
        other: Default::default(),
        warnings: snapshot.warnings,
        host: snapshot.host,
    };

    let mut owners: Vec<Owner> = Vec::new();
    for raw in snapshot.containers {
        let home = Home::of(&raw, places);
        let (status, reason) = container_status(&raw, &home, ctx);
        let location = home.path.as_deref().and_then(|path| locate(places, path));
        let agent = home.path.as_deref().map_or(Agent::Unknown, agents::from_path);
        owners.push(Owner {
            name: raw.name.clone(),
            state: raw.state,
            volumes: raw.volumes.clone(),
            compose_project: raw.compose_project.clone(),
            place: location.map(|location| location.place),
            agent,
        });
        let docker = match location {
            Some(location) => &mut found.projects[location.place],
            None => &mut found.other,
        };
        docker.containers.push(Container {
            id: raw.id,
            name: raw.name,
            image: raw.image,
            status,
            reason,
            agent,
            running: raw.state.is_alive(),
            removes_itself: raw.removes_itself,
            created_at: raw.created_at,
            changed_at: if raw.state.is_alive() { raw.started_at } else { raw.finished_at },
            folder: home.path,
            folder_missing: home.fate == Fate::Deleted,
            worktree_path: location.and_then(|location| {
                Some(places[location.place].worktrees[location.worktree?].clone())
            }),
            compose_project: raw.compose_project,
            ports: raw.ports,
            volumes: raw.volumes,
        });
    }

    for raw in snapshot.volumes {
        let mut users: Vec<&Owner> =
            owners.iter().filter(|owner| owner.volumes.contains(&raw.name)).collect();
        users.sort_by_key(|user| (!user.state.is_alive(), &user.name));
        let (status, reason) = volume_status(&raw, &users, snapshot.containers_missed, ctx);
        let siblings: Vec<&Owner> = owners
            .iter()
            .filter(|owner| {
                raw.compose_project.is_some() && owner.compose_project == raw.compose_project
            })
            .collect();
        let owners = if users.is_empty() { &siblings } else { &users };
        let docker = match shared(owners, |owner| owner.place).flatten() {
            Some(place) => &mut found.projects[place],
            None => &mut found.other,
        };
        docker.volumes.push(Volume {
            status,
            reason,
            agent: shared(owners, |owner| owner.agent).unwrap_or(Agent::Unknown),
            created_at: raw.created_at,
            anonymous: raw.anonymous,
            compose_project: raw.compose_project,
            used_by: users.iter().map(|user| user.name.clone()).collect(),
            name: raw.name,
        });
    }

    for docker in found.projects.iter_mut().chain([&mut found.other]) {
        docker.containers.sort_by(|a, b| {
            let key = |row: &Container| (rank(row.status), row.changed_at.unwrap_or(i64::MAX));
            key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
        });
        docker.volumes.sort_by(|a, b| {
            let key = |row: &Volume| (rank(row.status), row.created_at.unwrap_or(i64::MAX));
            key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
        });
    }
    found
}

/// What the volumes need to know about a container.
struct Owner {
    name: String,
    state: State,
    volumes: Vec<String>,
    compose_project: Option<String>,
    place: Option<usize>,
    agent: Agent,
}

/// The answer that all of them give, if they agree.
fn shared<T: PartialEq>(owners: &[&Owner], answer: impl Fn(&Owner) -> T) -> Option<T> {
    let mut answers = owners.iter().map(|owner| answer(owner));
    let first = answers.next()?;
    answers.all(|other| other == first).then_some(first)
}

fn rank(status: Status) -> u8 {
    match status {
        Status::ProbablyDone => 0,
        Status::Unknown => 1,
        Status::InUse => 2,
    }
}

/// The folder a container was started for.
struct Home {
    path: Option<PathBuf>,
    fate: Fate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fate {
    Exists,
    Deleted,
    /// It cannot be seen, which may have other reasons, such as a drive that
    /// is not connected.
    Unclear,
}

impl Home {
    fn of(raw: &RawContainer, places: &[Place]) -> Self {
        let is_known = |dir: &Path| {
            locate(places, dir).is_some()
                || agents::worktree_folders().iter().any(|folder| contains(folder, dir))
        };
        if let Some(folder) = &raw.folder {
            let fate = match look(folder) {
                Sight::Exists => Fate::Exists,
                // A deleted worktree takes the folders in it along. Elsewhere,
                // a missing parent may be a drive that is not connected.
                Sight::Missing { top, parent } if top == folder || is_known(parent) => {
                    Fate::Deleted
                }
                _ => Fate::Unclear,
            };
            return Self { path: Some(folder.clone()), fate };
        }

        // Mounts are a weaker sign: many point to shared folders, and build
        // output comes and goes. Only the loss of the checkout around it
        // means that the folder was deleted.
        let deepest = raw
            .binds
            .iter()
            .filter_map(|bind| {
                let depth = locate(places, bind).map(|location| location.depth);
                let made_by_agent = agents::from_path(bind) != Agent::Unknown;
                (depth.is_some() || made_by_agent).then_some((depth, bind))
            })
            // Of several in one checkout, the outermost.
            .max_by_key(|(depth, bind)| (*depth, std::cmp::Reverse(bind.components().count())));
        let Some((_, bind)) = deepest else { return Self { path: None, fate: Fate::Unclear } };
        let is_checkout = |dir: &Path| {
            is_agent_worktree(dir)
                || places.iter().any(|place| {
                    let mut checkouts = place.worktrees.iter().chain([&place.project]);
                    checkouts.any(|path| contains(path, dir) && contains(dir, path))
                })
        };
        let fate = match look(bind) {
            Sight::Exists => Fate::Exists,
            Sight::Missing { top, .. } if is_checkout(top) => Fate::Deleted,
            _ => Fate::Unclear,
        };
        let path = if bind.is_file() { bind.parent().unwrap_or(bind) } else { bind };
        Self { path: Some(path.to_path_buf()), fate }
    }
}

/// Claude Code keeps worktrees right below `worktrees`, Codex and Cursor one
/// folder deeper.
fn is_agent_worktree(dir: &Path) -> bool {
    let deepest = match agents::from_path(dir) {
        Agent::Unknown => return false,
        Agent::ClaudeCode => 1,
        Agent::Codex | Agent::Cursor => 2,
    };
    let mut above = dir.ancestors().skip(1).take(deepest);
    above.any(|folder| folder.file_name().is_some_and(|name| name == "worktrees"))
}

enum Sight<'a> {
    Exists,
    /// `top` is the outermost folder that is gone. `parent` is there and can
    /// be read.
    Missing {
        top: &'a Path,
        parent: &'a Path,
    },
    Unclear,
}

fn look(path: &Path) -> Sight<'_> {
    let mut top = None;
    for dir in path.ancestors() {
        match (fs::metadata(dir), top) {
            (Ok(_), None) => return Sight::Exists,
            (Ok(_), Some(top)) => {
                // A link to a place that is not there right now still exists.
                let is_link = fs::symlink_metadata(top).is_ok();
                let readable = fs::read_dir(dir).is_ok();
                return if is_link || !readable || holds_drives(dir) {
                    Sight::Unclear
                } else {
                    Sight::Missing { top, parent: dir }
                };
            }
            (Err(error), _) if error.kind() == ErrorKind::NotFound => top = Some(dir),
            _ => return Sight::Unclear,
        }
    }
    Sight::Unclear
}

/// Something missing here may be a drive that was unplugged. In the first two,
/// it is likely a path inside a container that uses this engine, such as
/// "/app" in a dev container where Compose was run.
fn holds_drives(dir: &Path) -> bool {
    let is = |dir: &Path, names: &[&str]| names.iter().any(|name| dir == Path::new(name));
    is(dir, &["/", "/usr/src", "/Volumes", "/mnt", "/media", "/run/media"])
        || dir.parent().is_some_and(|above| is(above, &["/media", "/run/media"]))
}

/// First match wins; see "Status rules" in AGENTS.md. Everything that could
/// not be read or proved ends as `Unknown`.
fn container_status(raw: &RawContainer, home: &Home, ctx: &Context) -> (Status, String) {
    let unknown = |reason: String| (Status::Unknown, reason);
    let since = |time: Option<i64>| time.map(|time| (ctx.now - time).max(0));
    let running = match since(raw.started_at) {
        Some(age) => format!("running for {}", duration(age)),
        None => "running".into(),
    };
    let stopped = match since(raw.finished_at) {
        Some(idle) => format!("stopped {} ago", duration(idle)),
        None => "stopped".into(),
    };

    if let Some(manager) = raw.manager {
        let doing = match raw.state {
            State::Running => format!(", {running}"),
            State::Exited => format!(", {stopped}"),
            _ => String::new(),
        };
        return unknown(format!("Managed by {manager}{doing}"));
    }
    match raw.state {
        State::Removing => return unknown("Docker is removing it".into()),
        State::Dead => return unknown("Docker tried to remove it and failed".into()),
        State::Unclear => return unknown("Docker does not say whether it is running".into()),
        _ => {}
    }
    if home.fate == Fate::Deleted {
        let doing = match raw.state {
            State::Exited => stopped,
            State::Created => "never started".into(),
            State::Paused => "paused".into(),
            State::Restarting => "keeps restarting".into(),
            _ => "still running".into(),
        };
        return (Status::ProbablyDone, format!("Its folder was deleted, {doing}"));
    }
    match raw.state {
        State::Running => return (Status::InUse, capital(&running)),
        State::Paused => return (Status::InUse, "Paused, and can continue where it was".into()),
        State::Restarting => return unknown("Keeps restarting".into()),
        State::Created => {
            return unknown(match since(raw.created_at) {
                Some(age) => format!("Made {} ago and never started", duration(age)),
                None => "Never started".into(),
            });
        }
        _ => {}
    }

    let stopped = capital(&stopped);
    let Some(recipe) = &raw.recipe else {
        return unknown(format!("{stopped}, and changes inside it would be lost"));
    };
    if home.fate != Fate::Exists {
        return unknown(format!("{stopped}, but its folder cannot be seen from here"));
    }
    if recipe.iter().any(|file| matches!(look(file), Sight::Missing { .. })) {
        return unknown(format!("{stopped}, but its Compose file is gone"));
    }
    let Some(idle) = since(raw.finished_at) else {
        return unknown("Stopped, but Docker does not say when".into());
    };
    let reason = format!("{stopped}, Compose can recreate it");
    if idle >= i64::from(ctx.limits.worktree_idle_hours) * HOUR {
        (Status::ProbablyDone, reason)
    } else {
        unknown(reason)
    }
}

/// `users` are sorted with the running ones first.
fn volume_status(
    raw: &RawVolume,
    users: &[&Owner],
    containers_missed: bool,
    ctx: &Context,
) -> (Status, String) {
    if let Some(user) = users.first() {
        let more = match users.len() - 1 {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        return if user.state.is_alive() {
            (Status::InUse, format!("Used by {}{more}, running", user.name))
        } else {
            (Status::Unknown, format!("Used by {}{more}, not running", user.name))
        };
    }
    if containers_missed {
        return (Status::Unknown, "Could not tell whether a container uses it".into());
    }
    if raw.anonymous {
        // Its container is gone, but maybe only since a moment ago. When a
        // volume was last used, Docker does not say.
        let Some(age) = raw.created_at.map(|time| (ctx.now - time).max(0)) else {
            return (Status::Unknown, "Unused and unnamed, but its age is not known".into());
        };
        return if age >= i64::from(ctx.limits.worktree_idle_hours) * HOUR {
            (Status::ProbablyDone, format!("Unused and unnamed, made {} ago", duration(age)))
        } else {
            (Status::Unknown, format!("Unused and unnamed, but only made {} ago", duration(age)))
        };
    }
    (Status::Unknown, "No container uses it, but it may hold data".into())
}

fn capital(text: &str) -> String {
    text[..1].to_uppercase() + &text[1..]
}

const HOUR: i64 = 60 * 60 * 1000;

fn duration(ms: i64) -> String {
    let (count, unit) = match ms / (HOUR / 60) {
        0 => return "less than a minute".to_owned(),
        minutes @ 1..60 => (minutes, "minute"),
        minutes if minutes < 48 * 60 => (minutes / 60, "hour"),
        minutes => (minutes / (24 * 60), "day"),
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

#[derive(Debug, Clone, Copy)]
struct Location {
    place: usize,
    /// Index into `Place::worktrees`; `None` for the main checkout.
    worktree: Option<usize>,
    /// Of the checkout's folder.
    depth: usize,
}

/// The innermost checkout that holds `path`: worktrees often sit inside the
/// main checkout.
fn locate(places: &[Place], path: &Path) -> Option<Location> {
    let mut best: Option<Location> = None;
    for (place, checkouts) in places.iter().enumerate() {
        let worktrees = checkouts.worktrees.iter().enumerate().map(|(i, path)| (Some(i), path));
        for (worktree, checkout) in std::iter::once((None, &checkouts.project)).chain(worktrees) {
            let depth = checkout.components().count();
            if contains(checkout, path) && best.is_none_or(|best| depth > best.depth) {
                best = Some(Location { place, worktree, depth });
            }
        }
    }
    best
}
