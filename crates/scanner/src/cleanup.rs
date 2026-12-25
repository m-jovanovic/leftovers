//! Turns findings into exact commands, and runs them once the person agrees.
//! Nothing here runs by itself.
//!
//! This is the only code that changes anything. A plan is made from what a
//! scan found, and everything it relies on is looked at again right before it
//! runs. Any difference, and anything unclear, ends it.

use std::{
    cell::RefCell,
    collections::HashSet,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};

use crate::{
    Context,
    command::{self, NO_LIMIT, find_program},
    docker,
    git::{self, Git},
    model::{Container, Docker, Limits, Member, Process, Report, Status, Volume, Worktree, lossy},
    now_ms,
    paths::{contains, normalize},
    processes::{self, Place, Snapshot},
    worktrees::{self, ONLY_LISTED, ONLY_TOO_RECENT},
};

mod changes;
mod folder;
mod known;
mod quote;
mod together;

use known::Known;
pub use quote::is_hidden;

#[cfg(test)]
mod tests;

pub use changes::{is_changing, start_no_more};
pub use together::{Event, run_all};
use together::{MOST_LOOKS, Shared, Turn};

/// How long a process gets to end after it was asked to.
const PATIENCE: Duration = Duration::from_secs(10);

/// Branches that stay, whatever was merged from them.
const KEPT_BRANCHES: [&str; 10] = [
    "main",
    "master",
    "trunk",
    "develop",
    "development",
    "dev",
    "staging",
    "production",
    "release",
    "HEAD",
];

/// Something to clean up.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    /// Also covers the abandoned processes and containers inside it.
    Worktree(#[serde(serialize_with = "lossy")] PathBuf),
    Process {
        pid: u32,
        started_at: Option<i64>,
    },
    /// Full id.
    Container(String),
    Volume(String),
}

/// What cleaning up one target takes. Only `plan` makes ones that run.
#[derive(Debug, Clone)]
pub struct Plan {
    pub target: Target,
    /// Such as "Remove worktree fix-login".
    pub title: String,
    /// In the order they run. If one fails, the rest do not run.
    pub steps: Vec<Step>,
    /// What cannot be undone, in plain words.
    pub warning: Option<String>,
    /// What each step does, in the same order.
    actions: Vec<Action>,
    /// Every checkout of the scan, to sort processes the way it did. The plans
    /// of one scan share them.
    places: Arc<[Place]>,
    limits: Limits,
}

impl Plan {
    /// For made-up data. `run` refuses it, because nothing backs its steps.
    pub fn example(
        target: Target,
        title: String,
        steps: Vec<Step>,
        warning: Option<String>,
    ) -> Self {
        let (actions, limits) = Default::default();
        let places = Arc::from([]);
        Self { target, title, steps, warning, actions, places, limits }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub program: String,
    pub args: Vec<String>,
}

/// A step, with what must still be true when it runs.
#[derive(Debug, Clone)]
enum Action {
    StopProcess { name: String, members: Vec<Member> },
    StopContainer(Container),
    RemoveContainer(Container),
    RemoveWorktree { project: PathBuf, worktree: Worktree },
    DeleteBranch { project: PathBuf, branch: String },
    RemoveVolume(Volume),
}

impl Step {
    /// Refuses what could not be shown as it is.
    fn new(program: &str, args: Vec<String>) -> Result<Self, String> {
        if args.iter().any(|arg| arg.is_empty() || !quote::can_show(arg)) {
            return Err("Its name has characters that cannot be shown in a command".into());
        }
        Ok(Self { program: program.into(), args })
    }

    /// Exactly what runs, ready to paste into this system's usual shell.
    pub fn shown(&self) -> String {
        let quote = if cfg!(windows) { quote::powershell } else { quote::sh };
        let words = std::iter::once(&self.program).chain(&self.args);
        words.map(|word| quote(word)).collect::<Vec<_>>().join(" ")
    }
}

impl Action {
    fn step(&self) -> Result<Step, String> {
        let text = |path: &Path| {
            path.to_str()
                .map(str::to_owned)
                .ok_or_else(|| "Its path cannot be shown in a command".to_owned())
        };
        let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
        match self {
            Self::StopProcess { members, .. } => {
                let pids = members.iter().map(|member| member.pid.to_string());
                if cfg!(windows) {
                    // Without /F, only programs with a window can be asked to
                    // close. Not /T: it goes by parent ids, which Windows gives
                    // to new processes, so it could take a stranger along.
                    let pids = pids.flat_map(|pid| ["/PID".into(), pid]);
                    Step::new("taskkill", ["/F".into()].into_iter().chain(pids).collect())
                } else {
                    Step::new("kill", pids.collect())
                }
            }
            Self::StopContainer(container) => Step::new("docker", words(&["stop", &container.id])),
            Self::RemoveContainer(container) => Step::new("docker", words(&["rm", &container.id])),
            Self::RemoveVolume(volume) => {
                Step::new("docker", words(&["volume", "rm", &volume.name]))
            }
            Self::RemoveWorktree { project, worktree } => {
                let (project, path) = (text(project)?, text(&worktree.path)?);
                Step::new("git", words(&["-C", &project, "worktree", "remove", &path]))
            }
            Self::DeleteBranch { project, branch } => {
                Step::new("git", words(&["-C", &text(project)?, "branch", "-D", branch]))
            }
        }
    }
}

/// The commands for one target, or why it cannot be cleaned up from here.
/// Pure: only looks at the report.
pub fn plan(report: &Report, target: &Target) -> Result<Plan, String> {
    plan_with(&Known::new(report), target)
}

/// The same for many, without going through the whole report for each.
pub fn plans(report: &Report, targets: &[&Target]) -> Vec<Result<Plan, String>> {
    let known = Known::new(report);
    targets.iter().map(|target| plan_with(&known, target)).collect()
}

fn plan_with(known: &Known, target: &Target) -> Result<Plan, String> {
    let report = known.report;
    let mut plan = Plan {
        target: target.clone(),
        title: String::new(),
        steps: Vec::new(),
        warning: None,
        actions: Vec::new(),
        places: known.places.clone(),
        limits: report.limits,
    };
    match target {
        Target::Worktree(path) => plan.worktree(known, path)?,
        Target::Process { pid, started_at } => {
            let row = processes_in(report)
                .find(|row| row.pid == *pid && row.started_at == *started_at)
                .ok_or(NOT_FOUND)?;
            plan.title = format!("Stop {}", row.name);
            plan.actions.push(stop(row)?);
            if cfg!(windows) {
                plan.warning = Some("It ends at once, without a chance to save anything.".into());
            }
        }
        Target::Container(id) => {
            let container = containers_in(report).find(|row| row.id == *id).ok_or(NOT_FOUND)?;
            plan.title = format!("Remove container {}", container.name);
            plan.actions.extend(remove_container(container)?);
            let volumes = match goes_when_stopped(container) {
                true => {
                    "Docker removes it as soon as it stops, with its volumes that have no name."
                }
                false => "Its volumes stay.",
            };
            plan.warning =
                Some(format!("Files that exist only inside the container are deleted. {volumes}"));
        }
        Target::Volume(name) => {
            let volume = volumes_in(report).find(|row| row.name == *name).ok_or(NOT_FOUND)?;
            check_volume(volume)?;
            if !is_docker_name(name) {
                return Err("Its name is not one that Docker gives".into());
            }
            plan.title = format!("Delete volume {name}");
            plan.actions.push(Action::RemoveVolume(volume.clone()));
            plan.warning = Some("All data in it is deleted for good.".into());
        }
    }
    plan.steps = plan.actions.iter().map(Action::step).collect::<Result<_, _>>()?;
    Ok(plan)
}

const NOT_FOUND: &str = "It was not found in the last scan";

fn dockers(report: &Report) -> impl Iterator<Item = &Docker> {
    report.projects.iter().map(|project| &project.docker).chain([&report.other])
}

fn containers_in(report: &Report) -> impl Iterator<Item = &Container> {
    dockers(report).flat_map(|docker| &docker.containers)
}

fn volumes_in(report: &Report) -> impl Iterator<Item = &Volume> {
    dockers(report).flat_map(|docker| &docker.volumes)
}

fn processes_in(report: &Report) -> impl Iterator<Item = &Process> {
    report.projects.iter().flat_map(|project| &project.processes)
}

impl Plan {
    fn worktree(&mut self, known: &Known, path: &Path) -> Result<(), String> {
        let (project, worktree) = *known.worktrees.get(path).ok_or(NOT_FOUND)?;
        check_worktree(worktree)?;
        check_surroundings(known, &project.path, path)?;

        for row in known.processes.get(path).into_iter().flatten() {
            self.actions.push(stop(row).map_err(|why| format!("{} runs in it. {why}", row.name))?);
        }
        for container in known.containers.get(path).into_iter().flatten() {
            match container.status {
                Status::ProbablyDone if goes_when_stopped(container) => {
                    return Err(format!(
                        "Container {} runs in it, and its data goes when it stops. Remove the \
                         container first",
                        container.name
                    ));
                }
                Status::ProbablyDone => self.actions.extend(remove_container(container)?),
                // One that is not running loses nothing with the folder.
                _ if !container.running => {}
                _ => return Err(format!("Container {} is running from it", container.name)),
            }
        }

        self.title = format!("Remove worktree {}", worktree.name);
        let project = project.path.clone();
        self.actions
            .push(Action::RemoveWorktree { project: project.clone(), worktree: worktree.clone() });
        if worktree.folder_missing {
            self.warning = Some(
                "Git forgets this worktree. Only do this if its folder is gone for good, not \
                 moved or on a drive that is not connected."
                    .into(),
            );
            return Ok(());
        }
        let mut warning = "Everything in the folder is deleted for good, also files that git \
                           ignores, such as .env."
            .to_owned();
        // Only GitHub proves that nobody needs the branch any more.
        if let (Some(merged), Some(branch)) = (&worktree.merged_pr, &worktree.branch)
            && can_delete_branch(branch)
        {
            warning += &format!(
                " Branch {branch} is deleted too. Its commits are in pull request #{}.",
                merged.number
            );
            self.actions.push(Action::DeleteBranch { project, branch: branch.clone() });
        }
        self.warning = Some(warning);
        Ok(())
    }
}

/// Every reason why removing it could lose something, as far as the scan knows.
fn check_worktree(worktree: &Worktree) -> Result<(), String> {
    let reason = &worktree.reason;
    if worktree.status == Status::InUse {
        return Err(format!("It is in use. {reason}"));
    }
    if worktree.locked {
        return Err("It is locked. Unlock it with git first".into());
    }
    let pushed = worktree.unpushed_commits == Some(0) || worktree.merged_pr.is_some();
    let clean = [worktree.changed_files, worktree.untracked_files] == [Some(0); 2];
    let safe = match worktree.status {
        _ if worktree.folder_missing => reason == ONLY_LISTED,
        Status::ProbablyDone => clean && pushed,
        // Any other reason is a doubt that numbers do not show.
        _ => clean && pushed && reason.starts_with(ONLY_TOO_RECENT),
    };
    let head = worktree.head.as_ref().is_some_and(|head| head.len() >= 7);
    if safe && (head || worktree.folder_missing) {
        Ok(())
    } else {
        Err(format!("Something in it could be lost. {reason}"))
    }
}

/// Nothing else that is known may be inside the folder.
fn check_surroundings(known: &Known, project: &Path, path: &Path) -> Result<(), String> {
    let plain = |part: Component| !matches!(part, Component::ParentDir | Component::CurDir);
    if !path.is_absolute() || !project.is_absolute() || !path.components().all(plain) {
        return Err("Its path is not complete".into());
    }
    if contains(path, project) {
        return Err("The main checkout is inside it".into());
    }
    // Most are, and looking at every checkout for each of them takes long.
    if known.is_alone(path) {
        return Ok(());
    }
    for other in &known.report.projects {
        let worktrees = other.worktrees.iter().filter(|tree| !tree.folder_missing);
        let mut folders = worktrees.map(|tree| &tree.path).chain([&other.path]);
        if let Some(inside) = folders.find(|other| *other != path && contains(path, other)) {
            return Err(format!("Another checkout is inside it: {}", inside.display()));
        }
    }
    Ok(())
}

fn can_delete_branch(branch: &str) -> bool {
    // A name that is not plain text, or not below refs/heads, is not spelled
    // here the way git knows it.
    !KEPT_BRANCHES.contains(&branch)
        && !branch.starts_with(['-', '@'])
        && !branch.starts_with("refs/")
        && quote::can_show(branch)
}

fn stop(row: &Process) -> Result<Action, String> {
    if row.status == Status::InUse {
        return Err(format!("It is in use. {}", row.reason));
    }
    let own = Member { pid: row.pid, started_at: row.started_at };
    let mut members = vec![own];
    members.extend(&row.children);
    for member in &members {
        // 0 and numbers that turn negative stand for whole groups, 1 for the
        // system itself.
        if member.pid < 2 || i32::try_from(member.pid).is_err() {
            return Err("It is a part of the system".into());
        }
        if member.pid == std::process::id() {
            return Err("It is Leftovers itself".into());
        }
        if member.started_at.is_none() {
            return Err("The system does not say when it started, so it cannot be told apart \
                        from another process"
                .into());
        }
    }
    Ok(Action::StopProcess { name: row.name.clone(), members })
}

/// Then "docker rm" has nothing left to do, and would fail.
fn goes_when_stopped(container: &Container) -> bool {
    container.running && container.removes_itself
}

fn remove_container(container: &Container) -> Result<Vec<Action>, String> {
    if container.status == Status::InUse {
        return Err(format!("It is in use. {}", container.reason));
    }
    // A name can pass to a new container, and part of an id can be a name.
    if container.id.len() != 64 || !container.id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("Docker did not give its full id".into());
    }
    let stop = container.running.then(|| Action::StopContainer(container.clone()));
    let remove =
        (!goes_when_stopped(container)).then(|| Action::RemoveContainer(container.clone()));
    Ok(stop.into_iter().chain(remove).collect())
}

fn check_volume(volume: &Volume) -> Result<(), String> {
    match volume.used_by.first() {
        Some(container) => Err(format!("Container {container} uses it")),
        None if volume.status == Status::InUse => Err(format!("It is in use. {}", volume.reason)),
        None => Ok(()),
    }
}

/// Docker's own rule for the names of volumes. Never looks like an option.
fn is_docker_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
}

/// Checks that nothing changed since the plan was made, then runs its steps.
/// Blocks. `done` is called with the number of finished steps. `run_all` says
/// which can run at the same time; any other one waits for its turn.
pub fn run(plan: &Plan, done: impl FnMut(usize)) -> Result<(), String> {
    static DOCKER: DockerLook = Shared::new(MOST_LOOKS);
    let host = RefCell::new(None);
    let volumes: Vec<String> = plan
        .actions
        .iter()
        .filter_map(|action| match action {
            Action::RemoveVolume(volume) => Some(volume.name.clone()),
            _ => None,
        })
        .collect();
    let engine = Engine {
        look: &|places, ctx| {
            let snapshot = look_at_docker(&DOCKER, &volumes, docker::snapshot_with);
            let found = docker::assign(snapshot, places, ctx);
            host.replace(found.host.clone());
            found
        },
        run: &|step| execute(step, host.borrow().as_deref()),
    };
    run_with(plan, done, &engine)
}

/// Docker, or what stands in for it in tests.
struct Engine<'a> {
    look: &'a dyn Fn(&[Place], &Context) -> docker::Found,
    run: &'a dyn Fn(&Step) -> Result<(), String>,
}

fn run_with(plan: &Plan, mut done: impl FnMut(usize), engine: &Engine) -> Result<(), String> {
    let _turn = Turn::wait_for(plan);
    changes::may_start()?;

    // The steps are public. What was shown must be what is checked.
    let expected: Vec<Step> = plan.actions.iter().map(Action::step).collect::<Result<_, _>>()?;
    if expected != plan.steps {
        return Err("The commands are not the ones that were planned".into());
    }

    let head = plan.check(engine)?;
    for (index, (action, step)) in plan.actions.iter().zip(&plan.steps).enumerate() {
        match action {
            Action::StopProcess { name, members } => stop_processes(name, members, step, PATIENCE)?,
            Action::StopContainer(_) | Action::RemoveContainer(_) | Action::RemoveVolume(_) => {
                (engine.run)(step)?;
            }
            Action::RemoveWorktree { project, worktree } => {
                if index > 0 {
                    // The steps before took time, and may have had effects.
                    plan.check_worktree_after_stopping(project, worktree, engine)?;
                }
                remove_worktree(project, worktree, step)?;
            }
            Action::DeleteBranch { project, branch } => {
                delete_branch(project, branch, head.as_deref(), step)?;
            }
        }
        done(index + 1);
    }
    Ok(())
}

impl Plan {
    fn context(&self) -> Context {
        Context { now: now_ms(), limits: self.limits, github: false }
    }

    /// Looks at everything again. Gives the full id of the worktree's commit.
    fn check(&self, engine: &Engine) -> Result<Option<String>, String> {
        let ctx = self.context();
        let is_docker = |action: &Action| {
            matches!(
                action,
                Action::StopContainer(_) | Action::RemoveContainer(_) | Action::RemoveVolume(_)
            )
        };
        let deletes_folder = |action: &Action| matches!(action, Action::RemoveWorktree { worktree, .. } if !worktree.folder_missing);
        if self.actions.iter().any(|action| is_docker(action) || deletes_folder(action)) {
            let found = (engine.look)(&self.places, &ctx);
            self.check_docker(&found)?;
        }
        if self.actions.iter().all(is_docker) {
            return Ok(None);
        }

        let snapshot = look_at_processes()?;
        self.check_processes(&snapshot, &ctx)?;
        for action in &self.actions {
            if let Action::RemoveWorktree { project, worktree } = action {
                let planned = self.pids();
                return self.check_worktree(project, worktree, &snapshot, &planned).map(Some);
            }
        }
        Ok(None)
    }

    fn check_docker(&self, found: &docker::Found) -> Result<(), String> {
        let dockers = || found.projects.iter().chain([&found.other]);
        let missing = |what: &str| match found.warnings.first() {
            Some(warning) => warning.clone(),
            None => format!("{what} is not there any more"),
        };
        for action in &self.actions {
            match action {
                Action::StopContainer(before) | Action::RemoveContainer(before) => {
                    let name = &before.name;
                    let now = dockers()
                        .flat_map(|docker| &docker.containers)
                        .find(|container| container.id == before.id)
                        .ok_or_else(|| missing(&format!("Container {name}")))?;
                    if now.status == Status::InUse {
                        return Err(format!("Container {name} is in use now. {}", now.reason));
                    }
                    let state =
                        |it: &Container| (it.running, it.changed_at, it.status, it.removes_itself);
                    if state(now) != state(before) {
                        return Err(format!("Container {name} has changed. {}", now.reason));
                    }
                }
                Action::RemoveVolume(before) => {
                    let name = &before.name;
                    let now = dockers()
                        .flat_map(|docker| &docker.volumes)
                        .find(|volume| volume.name == *name)
                        .ok_or_else(|| missing(&format!("Volume {name}")))?;
                    check_volume(now)?;
                    // Another one can have the name by now, also because
                    // Docker was switched to another engine.
                    if now.created_at != before.created_at {
                        return Err(format!("Volume {name} is not the same one any more"));
                    }
                    // A container that was not read could be using it.
                    if let Some(warning) = found.warnings.first() {
                        return Err(warning.clone());
                    }
                }
                Action::RemoveWorktree { worktree, .. } => {
                    self.check_containers_in(worktree, found)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Its processes are often hidden, so only Docker can tell.
    fn check_containers_in(
        &self,
        worktree: &Worktree,
        found: &docker::Found,
    ) -> Result<(), String> {
        let dockers = found.projects.iter().chain([&found.other]);
        let running = dockers.flat_map(|docker| &docker.containers).find(|it| {
            it.running
                && it.worktree_path.as_ref() == Some(&worktree.path)
                && !self.stops_container(&it.id)
        });
        match running {
            Some(container) => Err(format!("Container {} is running from it", container.name)),
            None => Ok(()),
        }
    }

    fn stops_container(&self, id: &str) -> bool {
        self.actions.iter().any(|action| matches!(action, Action::StopContainer(it) if it.id == id))
    }

    fn pids(&self) -> HashSet<u32> {
        let mut pids = HashSet::new();
        for action in &self.actions {
            if let Action::StopProcess { members, .. } = action {
                pids.extend(members.iter().map(|member| member.pid));
            }
        }
        pids
    }

    /// The same processes must still belong together, and still be abandoned.
    fn check_processes(&self, snapshot: &Snapshot, ctx: &Context) -> Result<(), String> {
        let pids = self.pids();
        if pids.is_empty() {
            return Ok(());
        }
        let rows: Vec<Process> =
            processes::rows(snapshot, &self.places, ctx).into_iter().flatten().collect();
        for action in &self.actions {
            let Action::StopProcess { name, members } = action else { continue };
            let root = members[0];
            let row = rows
                .iter()
                .find(|row| row.pid == root.pid && row.started_at == root.started_at)
                .ok_or_else(|| format!("{name} is not running any more"))?;
            let Action::StopProcess { members: now, .. } = stop(row)? else { continue };
            let sorted = |members: &[Member]| {
                let mut members = members.to_vec();
                members.sort_by_key(|member| member.pid);
                members
            };
            if sorted(&now) != sorted(members) {
                return Err(format!("{name} has started or ended other processes since"));
            }
        }
        for process in snapshot.processes.iter().filter(|process| pids.contains(&process.pid)) {
            if processes::is_worked_in(process) {
                return Err("It includes an agent, an editor or a shell".into());
            }
        }
        if snapshot.scanner_ancestors.iter().any(|pid| pids.contains(pid)) {
            return Err("Leftovers itself was started by it".into());
        }
        Ok(())
    }

    /// `planned` are the processes that may still run inside.
    fn check_worktree(
        &self,
        project: &Path,
        before: &Worktree,
        snapshot: &Snapshot,
        planned: &HashSet<u32>,
    ) -> Result<String, String> {
        let path = &before.path;
        check_own_folders(path)?;
        let now = worktrees::look_again(
            project,
            path,
            snapshot,
            &self.context(),
            before.merged_pr.as_ref(),
        )?;
        if now.folder_missing != before.folder_missing {
            let gone = if now.folder_missing { "gone" } else { "back" };
            return Err(format!("Its folder is {gone}"));
        }
        if let Some((_, name)) = now.inside.iter().find(|(pid, _)| !planned.contains(pid)) {
            return Err(format!("{name} is open in it now"));
        }
        let head = now.head.unwrap_or_default();
        if now.branch != before.branch || !head.starts_with(before.head.as_deref().unwrap_or("")) {
            return Err("Something else is checked out in it now".into());
        }
        if now.locked {
            return Err("It is locked now".into());
        }
        // The same rules as in the scan, applied to how things are now.
        let safe = match now.status {
            Status::ProbablyDone => true,
            _ if now.folder_missing => now.reason == ONLY_LISTED,
            Status::Unknown => now.reason.starts_with(ONLY_TOO_RECENT),
            Status::InUse => false,
        };
        if !safe {
            return Err(format!("It cannot be removed safely any more. {}", now.reason));
        }
        // Programs can run from a folder without being in it.
        let runs_from = |process: &&processes::RawProcess| {
            !planned.contains(&process.pid)
                && process.exe.as_ref().is_some_and(|exe| contains(path, &normalize(exe)))
        };
        if let Some(process) = snapshot.processes.iter().find(runs_from) {
            return Err(format!("{} is running from it", process.name));
        }
        // An editor or a server can have been given a file in it. The folder
        // itself says little: terminals keep where they once started.
        let is_inside = |arg: &str| {
            let file = Path::new(arg);
            file.is_absolute() && {
                let file = normalize(file);
                file != *path && contains(path, &file) && file.exists()
            }
        };
        let uses_file = |process: &&processes::RawProcess| {
            let mut args = process.args.iter();
            !planned.contains(&process.pid)
                && args.any(|arg| {
                    is_inside(arg) || arg.split_once('=').is_some_and(|(_, value)| is_inside(value))
                })
        };
        if let Some(process) = snapshot.processes.iter().find(uses_file) {
            return Err(format!("{} uses a file in it", process.name));
        }
        if !now.folder_missing {
            folder::check(path)?;
        }
        Ok(head)
    }

    fn check_worktree_after_stopping(
        &self,
        project: &Path,
        worktree: &Worktree,
        engine: &Engine,
    ) -> Result<(), String> {
        if !worktree.folder_missing {
            let found = (engine.look)(&self.places, &self.context());
            self.check_containers_in(worktree, &found)?;
        }
        // Helpers of a program end shortly after it.
        let mut tries = 3;
        loop {
            let snapshot = look_at_processes()?;
            match self.check_worktree(project, worktree, &snapshot, &HashSet::new()) {
                Ok(_) => return Ok(()),
                Err(why) if tries == 0 => return Err(why),
                Err(_) => tries -= 1,
            }
            thread::sleep(Duration::from_secs(1));
        }
    }
}

type DockerLook = Shared<String, (usize, docker::Snapshot)>;

/// Looks at these volumes, and at all containers.
fn look_at_docker(
    shared: &DockerLook,
    volumes: &[String],
    look: impl Fn(&[String]) -> docker::Snapshot,
) -> docker::Snapshot {
    let found = shared.look(volumes, |all| (all.len(), look(all)));
    let (asked, snapshot) = &*found;
    if !volumes.is_empty() && *asked > volumes.len() && !snapshot.warnings.is_empty() {
        // Perhaps only the volume of another plan could not be read.
        return look(volumes);
    }
    snapshot.clone()
}

fn look_at_processes() -> Result<Arc<Snapshot>, String> {
    static LOOK: Shared<(), Snapshot> = Shared::new(MOST_LOOKS);
    let snapshot = LOOK.look(&[], |_| processes::snapshot());
    match snapshot.warnings.first() {
        // It could have hidden the one thing that matters.
        Some(warning) => Err(warning.clone()),
        None => Ok(snapshot),
    }
}

/// Deleting the folder this program works in or was started from would break
/// it, and on Windows leave half of the folder.
fn check_own_folders(path: &Path) -> Result<(), String> {
    let own = [std::env::current_dir(), std::env::current_exe()];
    if own.into_iter().flatten().any(|own| contains(path, &normalize(&own))) {
        return Err("Leftovers itself is running in it".into());
    }
    Ok(())
}

fn stop_processes(
    name: &str,
    members: &[Member],
    step: &Step,
    patience: Duration,
) -> Result<(), String> {
    match presence(members)? {
        // Stopping another one took it along.
        Presence::Gone => return Ok(()),
        Presence::Replaced => return Err(format!("{name} is not running any more")),
        Presence::There => {}
    }
    let result = execute(step, None);
    // It also fails when one of several ended by itself, so what counts is
    // whether they are gone.
    let limit = if result.is_ok() { patience } else { patience / 5 };
    let started = Instant::now();
    while presence(members)? == Presence::There {
        if started.elapsed() > limit {
            return Err(match result {
                Err(why) => format!("{name} could not be stopped. {why}"),
                Ok(()) => format!("{name} is still running {} seconds later", patience.as_secs()),
            });
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Presence {
    /// At least one of them is running, and the other ids are free.
    There,
    /// At least one of them is running, and another id has a new owner.
    Replaced,
    Gone,
}

fn presence(members: &[Member]) -> Result<Presence, String> {
    let mut system =
        System::new().map_err(|error| format!("Could not list the running processes: {error}"))?;
    let own = sysinfo::Pid::from_u32(std::process::id());
    let mut pids: Vec<_> = members.iter().map(|it| sysinfo::Pid::from_u32(it.pid)).collect();
    pids.push(own);
    let wanted = ProcessRefreshKind::nothing().without_tasks();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, wanted);
    if system.process(own).is_none() {
        // An empty list does not mean that they are gone.
        return Err("Could not list the running processes".into());
    }
    let (mut there, mut replaced) = (false, false);
    for (member, pid) in members.iter().zip(&pids) {
        let Some(process) = system.process(*pid) else { continue };
        // Ended, but whatever started it has not taken notice yet.
        if matches!(process.status(), ProcessStatus::Zombie | ProcessStatus::Dead) {
            continue;
        }
        let same = member.started_at == i64::try_from(process.start_time() * 1000).ok();
        there |= same;
        replaced |= !same;
    }
    Ok(match (there, replaced) {
        (false, _) => Presence::Gone,
        (true, false) => Presence::There,
        (true, true) => Presence::Replaced,
    })
}

fn remove_worktree(project: &Path, worktree: &Worktree, step: &Step) -> Result<(), String> {
    let path = &worktree.path;
    let git = Git::open(if worktree.folder_missing { project } else { path })?;
    let Err(why) = change(&git, step) else { return Ok(()) };
    let listed = git::worktree_list(project)
        .is_ok_and(|entries| entries.iter().any(|entry| normalize(&entry.path) == *path));
    if listed || !path.exists() {
        return Err(format!("The worktree was not removed: {why}"));
    }
    // Git goes on after a file it cannot delete, and then forgets the worktree.
    Err(format!(
        "Git removed the worktree but could not delete all of its folder: {why}. Close what uses \
         it, then delete {} yourself",
        path.display()
    ))
}

/// The worktree is gone by now, so this looks again: time has passed, and git
/// deletes a branch wherever it points to.
fn delete_branch(
    project: &Path,
    branch: &str,
    head: Option<&str>,
    step: &Step,
) -> Result<(), String> {
    let kept =
        |why: String| format!("The worktree is removed, but branch {branch} was kept: {why}");
    let git = Git::open(project).map_err(kept)?;
    if git.branch_head(branch).ok().as_deref() != head {
        return Err(kept("it has changed".into()));
    }
    change(&git, step).map_err(kept)
}

fn change(git: &Git, step: &Step) -> Result<(), String> {
    let _change = changes::start()?;
    git.change(&step.args)
}

/// Runs a step of any program but git, to its end. `host` is the Docker engine
/// that was looked at.
fn execute(step: &Step, host: Option<&str>) -> Result<(), String> {
    let program = find_program(&step.program)
        .ok_or_else(|| format!("{} was not found on this computer", step.program))?;
    let mut command = Command::new(program);
    command.args(&step.args).env("DOCKER_CLI_HINTS", "false").env("LC_ALL", "C");
    if let Some(host) = host {
        docker::stay_with(&mut command, host);
    }
    let _change = changes::start()?;
    let output = command::run(command, NO_LIMIT).map_err(|failure| failure.about(&step.program))?;
    if output.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&output.stderr);
    Err(match text.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(line) => format!("{} says \"{line}\"", step.program),
        None => format!("{} failed without saying why", step.program),
    })
}
