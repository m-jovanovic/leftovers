//! What the window shows: the last report, the settings, the filter. Lives as
//! long as the app, also while the window is closed.

use std::{
    any::Any,
    collections::{BTreeSet, HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{App, Context, PathPromptOptions, SystemNotification};
use leftovers::{
    Early, Options, WAITING_FOR_DOCKER,
    cleanup::{self, Event, Plan, Target},
    disk::{self, Size},
    model::{Limits, Project, Report, Status},
    now_ms as now,
};

use crate::{
    handoff::Assistant,
    items::{
        Choices, Counts, Filter, Group, Item, Kind, Narrow, choices, count_by_status,
        filter_by_status, group_report, keep_places, narrow_down, search,
    },
    merged::MergedPullRequests,
    saved::{self, Saved, SavedFile},
    settings::{Settings, SettingsFile},
    update,
};

/// How often `now` moves.
const TICK: Duration = Duration::from_secs(20);
/// How often the app looks again by itself while no window is open.
const RESCAN: Duration = Duration::from_secs(15 * 60);
/// A scan that is this young is as good as a new one.
const JUST_STARTED: Duration = Duration::from_secs(2);
/// How often it asks for a new version, and how soon again without an answer.
const LOOK: Duration = Duration::from_secs(24 * 60 * 60);
const LOOK_AGAIN: Duration = Duration::from_secs(60 * 60);

/// Everything the store asks of the computer. Tests and `--sample` answer the
/// same questions without touching it.
pub trait Machine: Send + Sync + 'static {
    /// Blocks. Called on a background thread, as is `run`. In the meantime,
    /// `early` gets what there is so far, only for looking.
    fn scan(&self, options: &Options, early: &dyn Fn(Early)) -> Result<Report, String>;
    fn plan(&self, report: &Report, target: &Target) -> Result<Plan, String>;
    /// The same for many at once, in their order.
    fn plans(&self, report: &Report, targets: &[&Target]) -> Vec<Result<Plan, String>> {
        targets.iter().map(|target| self.plan(report, target)).collect()
    }
    fn run(&self, plan: &Plan, done: &mut dyn FnMut(usize)) -> Result<(), String>;
    /// Blocks, for minutes if need be. Ends early once `stop` is set.
    fn measure(
        &self,
        _targets: &[Target],
        _stop: &AtomicBool,
        _found: &(dyn Fn(Vec<(Target, Size)>) + Sync),
    ) {
    }
    /// What was kept the last time. Called before the window opens.
    fn last_results(&self) -> Option<Saved> {
        None
    }
    /// Keeps these for the next start. Called on a background thread.
    fn keep_results(&self, _packed: &[u8]) {}
    /// The latest version there is. Blocks, as does `update`.
    fn latest_version(&self) -> Result<String, String> {
        Err("Nobody to ask.".into())
    }
    /// `None` if this copy cannot be updated from here.
    fn update_command(&self) -> Option<String> {
        None
    }
    /// Ends the app if it works, so this only ever comes back with a reason.
    fn update(&self, command: &str) -> String;
    /// The agents on this computer that a list can be handed to. Blocks.
    fn assistants(&self) -> Vec<Assistant> {
        Assistant::ALL.to_vec()
    }
    fn load_settings(&self) -> Result<Settings, String>;
    fn save_settings(&self, settings: Settings) -> Result<Settings, String>;
}

struct ThisMachine {
    settings: Result<SettingsFile, String>,
    saved: Option<SavedFile>,
}

impl Machine for ThisMachine {
    fn scan(&self, options: &Options, early: &dyn Fn(Early)) -> Result<Report, String> {
        Ok(leftovers::scan_showing(options, early))
    }

    fn plan(&self, report: &Report, target: &Target) -> Result<Plan, String> {
        cleanup::plan(report, target)
    }

    fn plans(&self, report: &Report, targets: &[&Target]) -> Vec<Result<Plan, String>> {
        cleanup::plans(report, targets)
    }

    fn run(&self, plan: &Plan, done: &mut dyn FnMut(usize)) -> Result<(), String> {
        cleanup::run(plan, done)
    }

    fn measure(
        &self,
        targets: &[Target],
        stop: &AtomicBool,
        found: &(dyn Fn(Vec<(Target, Size)>) + Sync),
    ) {
        disk::measure(targets, stop, found);
    }

    fn last_results(&self) -> Option<Saved> {
        self.saved.as_ref()?.load()
    }

    fn keep_results(&self, packed: &[u8]) {
        if let Some(saved) = &self.saved {
            // The next start just takes longer.
            let _ = saved.save(packed);
        }
    }

    fn latest_version(&self) -> Result<String, String> {
        update::latest()
    }

    fn update_command(&self) -> Option<String> {
        update::command()
    }

    fn update(&self, command: &str) -> String {
        update::install(command)
    }

    fn assistants(&self) -> Vec<Assistant> {
        Assistant::installed()
    }

    fn load_settings(&self) -> Result<Settings, String> {
        self.settings.as_ref().map_err(String::clone)?.load()
    }

    fn save_settings(&self, settings: Settings) -> Result<Settings, String> {
        self.settings.as_ref().map_err(String::clone)?.save(settings)
    }
}

/// Where rows go after a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// Every row stays where it is, new ones slot in.
    Keep,
    /// Probably done first again.
    Sort,
}

/// A newer version of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// What installs it. `None` if this copy cannot be updated from here.
    pub command: Option<String>,
    /// The person pressed the button. If it works, the app is gone soon.
    pub running: bool,
    pub error: Option<String>,
}

/// What became of "Check for updates". A newer version is an `Update`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Asking,
    Latest,
    Failed(String),
}

/// Commands waiting for the person's yes, running, or finished.
#[derive(Debug, Clone)]
pub struct Cleanup {
    pub plans: Vec<PlannedRun>,
    /// Chosen things that cannot be cleaned up from here: name and why.
    pub skipped: Vec<(String, String)>,
    pub running: bool,
    /// The places in `plans` of those whose turn it is.
    pub current: BTreeSet<usize>,
}

#[derive(Debug, Clone)]
pub struct PlannedRun {
    pub plan: Plan,
    /// Steps that have finished.
    pub done: usize,
    /// `None` until this plan has run.
    pub result: Option<Result<(), String>>,
    pub frees: Frees,
}

/// What is gone once a plan has run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frees {
    pub worktrees: usize,
    pub processes: usize,
    pub containers: usize,
    pub volumes: usize,
    /// Only those that are open right now.
    pub ports: Vec<u16>,
    /// Of the processes. What a container uses is not known.
    pub memory: u64,
    pub disk: Room,
}

/// Disk space of worktrees and of volumes. Apart, because on Windows Docker
/// keeps what a volume leaves for itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Room {
    pub worktrees: Size,
    pub volumes: Size,
}

/// What is known so far.
pub type Sizes = HashMap<Target, Size>;

impl Room {
    pub fn add(&mut self, item: &Item, sizes: &Sizes) {
        let room = match &item.kind {
            // Git only has to forget it.
            Kind::Worktree(worktree) if worktree.folder_missing => return,
            Kind::Worktree(_) => &mut self.worktrees,
            Kind::Volume(_) => &mut self.volumes,
            _ => return,
        };
        match sizes.get(&item.target) {
            Some(size) => add(room, *size),
            None => room.at_least = true,
        }
    }

    /// What to say about it: an amount, and where that comes free. Nothing
    /// that is too little to matter.
    pub fn parts(self, docker_apart: bool) -> Vec<(Size, &'static str)> {
        let Self { worktrees: mut disk, volumes } = self;
        let mut parts = Vec::new();
        if docker_apart {
            parts.push((volumes, "inside Docker"));
        } else {
            add(&mut disk, volumes);
        }
        parts.insert(0, (disk, "of disk space"));
        parts.retain(|(size, _)| size.bytes >= 1 << 20);
        parts
    }
}

fn add(sum: &mut Size, size: Size) {
    sum.bytes += size.bytes;
    sum.at_least |= size.at_least;
}

impl Frees {
    pub fn add(&mut self, item: &Item, sizes: &Sizes) {
        self.disk.add(item, sizes);
        match &item.kind {
            Kind::Worktree(_) => self.worktrees += 1,
            Kind::Process { process, .. } => {
                self.processes += 1;
                self.memory += process.memory_bytes;
                self.ports.extend(&item.ports);
            }
            Kind::Container(container) => {
                self.containers += 1;
                if container.running {
                    self.ports.extend(&item.ports);
                }
            }
            Kind::Volume(_) => self.volumes += 1,
        }
    }

    fn join(&mut self, other: &Self) {
        self.worktrees += other.worktrees;
        self.processes += other.processes;
        self.containers += other.containers;
        self.volumes += other.volumes;
        self.ports.extend(&other.ports);
        self.memory += other.memory;
        add(&mut self.disk.worktrees, other.disk.worktrees);
        add(&mut self.disk.volumes, other.disk.volumes);
    }
}

impl Cleanup {
    /// What the plans that finished without an error got rid of.
    pub fn freed(&self) -> Frees {
        let mut freed = Frees::default();
        for run in self.plans.iter().filter(|run| matches!(run.result, Some(Ok(())))) {
            freed.join(&run.frees);
        }
        freed.ports.sort_unstable();
        freed.ports.dedup();
        freed
    }
}

/// A finished scan with everything that is worked out from it once.
struct Scanned {
    report: Report,
    groups: Vec<Group>,
    cleanable: HashSet<Target>,
}

impl Scanned {
    fn new(report: Report, machine: &dyn Machine) -> Self {
        let groups = group_report(&report);
        let targets: Vec<&Target> = items(&groups).map(|item| &item.target).collect();
        let plans = machine.plans(&report, &targets);
        let cleanable = targets
            .into_iter()
            .zip(plans)
            .filter(|(_, plan)| plan.is_ok())
            .map(|(target, _)| target.clone())
            .collect();
        Self { report, groups, cleanable }
    }

    fn leave_out(&mut self, gone: &HashSet<Target>) {
        let report = &mut self.report;
        let mut dockers = vec![&mut report.other];
        for project in &mut report.projects {
            project.worktrees.retain(|it| !gone.contains(&Target::Worktree(it.path.clone())));
            project.processes.retain(|it| {
                !gone.contains(&Target::Process { pid: it.pid, started_at: it.started_at })
            });
            dockers.push(&mut project.docker);
        }
        for docker in dockers {
            docker.containers.retain(|it| !gone.contains(&Target::Container(it.id.clone())));
            docker.volumes.retain(|it| !gone.contains(&Target::Volume(it.name.clone())));
        }
        self.cleanable.retain(|target| !gone.contains(target));
        self.groups = group_report(report);
    }
}

/// Fills in what Docker had the last time, while it has not answered yet.
fn with_last_docker(mut report: Report, last: Option<&Report>) -> Report {
    let Some(last) = last else { return report };
    // Only GitHub is late. What Docker says now is in the report.
    if !report.warnings.iter().any(|warning| warning == WAITING_FOR_DOCKER) {
        return report;
    }
    report.other = last.other.clone();
    for before in last.projects.iter().filter(|project| !project.docker.is_empty()) {
        match report.projects.iter_mut().find(|project| project.path == before.path) {
            Some(project) => project.docker = before.docker.clone(),
            None => report.projects.push(Project {
                worktrees: Vec::new(),
                processes: Vec::new(),
                ..before.clone()
            }),
        }
    }
    report.projects.sort_by(|a, b| a.path.cmp(&b.path));
    report
}

/// Observe it with `cx.observe`; every change calls `cx.notify`.
#[derive(Default)]
pub struct Store {
    pub report: Option<Report>,
    /// `None` until the first scan finishes.
    pub groups: Option<Vec<Group>>,
    /// Things the last scan could not read, in plain words.
    pub warnings: Vec<String>,
    pub scanned_at: Option<i64>,
    pub scanning: bool,
    /// The first list is being filled in, or about to be.
    pub filling: bool,
    pub scan_error: Option<String>,
    /// `None` only if the settings file could not be read.
    pub settings: Option<Settings>,
    pub settings_error: Option<String>,
    /// Change it with `set_filter`, which also updates the list.
    pub filter: Filter,
    /// Change it with `set_query`, which also updates the list.
    pub query: String,
    /// Change it with `set_narrow`, which also updates the list.
    pub narrow: Narrow,
    /// Ids of the ticked rows, also those that a filter hides. Change it with
    /// `select`.
    pub selected: HashSet<String>,
    /// Ids of the expanded rows.
    pub open: HashSet<String>,
    /// Set while the commands are on screen.
    pub cleanup: Option<Cleanup>,
    /// What a list can be handed to.
    pub assistants: Vec<Assistant>,
    /// Set when there is a newer version of the app.
    pub update: Option<Update>,
    pub check: Option<Check>,
    /// Set while the window says which version this is.
    pub about: bool,
    /// How much room things take, as far as it was measured.
    pub sizes: Sizes,
    /// Ticks along, for "scanned 2 minutes ago".
    pub now: i64,

    machine: Option<Arc<dyn Machine>>,
    /// The scan to start when the running one is done.
    queued: Option<Order>,
    /// Sort the list when the running scan is done, however it began.
    sort: bool,
    last_scan: Option<Instant>,
    merged: MergedPullRequests,
    /// Set while sizes are being measured. `true` in it ends that.
    measuring: Option<Arc<AtomicBool>>,
    /// Measured, or found impossible to measure. Not tried again.
    measured: HashSet<Target>,
    /// The list is from the last time the app ran. Good to look at, but
    /// nothing is cleaned up because of it.
    stale: bool,
    /// Cleaned up since the running scan started, which may still have seen it.
    gone: HashSet<Target>,
    /// Set while results are being kept. `true` in it is for newer ones after that.
    keeping: Option<bool>,
    /// When to ask for a new version again. `None` for as soon as possible.
    next_look: Option<Instant>,
    /// The version that the person does not want to hear about now.
    not_now: Option<String>,
    /// What to show the commands of once the list is fresh.
    wanted: Option<Vec<Target>>,

    // Worked out when something changes, because the window asks on every frame.
    choices: Choices,
    found: Rc<[Group]>,
    counts: Counts,
    visible: Rc<[Group]>,
    cleanable: HashSet<Target>,
    done: Vec<Target>,
}

impl Store {
    /// Reads the settings, starts the first scan and keeps time.
    pub fn new(cx: &mut Context<Self>) -> Self {
        let machine = ThisMachine {
            settings: SettingsFile::of_this_user(),
            saved: SavedFile::of_this_user(),
        };
        Self::on(Arc::new(machine), cx)
    }

    fn on(machine: Arc<dyn Machine>, cx: &mut Context<Self>) -> Self {
        let mut store = Self { machine: Some(machine), now: now(), ..Self::default() };
        store.load_settings();
        store.show_last_results();
        store.scan(if store.stale { Order::Keep } else { Order::Sort }, cx);
        store.look_for_update(cx);
        store.look_for_assistants(cx);
        cx.spawn(async move |store, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if store.update(cx, Self::tick).is_err() {
                    break;
                }
            }
        })
        .detach();
        store
    }

    fn show_last_results(&mut self) {
        let Some(machine) = &self.machine else { return };
        if let Some(Saved { report, sizes, done }) = machine.last_results() {
            let groups = group_report(&report);
            let cleanable = done.into_iter().collect();
            self.take(Scanned { report, groups, cleanable }, Order::Sort);
            // Shown until they are measured again.
            self.sizes = sizes;
            self.stale = true;
        }
    }

    /// Whether the list is still the one from the last time.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    /// Whether commands are shown as soon as the list is fresh.
    pub fn checking_first(&self) -> bool {
        self.wanted.is_some()
    }

    /// Keeps the results for the next start. One after the other, so that the
    /// newest ones stay.
    fn keep(&mut self, cx: &mut Context<Self>) {
        if let Some(again) = &mut self.keeping {
            *again = true;
            return;
        }
        let (Some(machine), Some(report)) = (self.machine.clone(), &self.report) else { return };
        let packed = saved::pack(report, &self.sizes, &self.done);
        self.keeping = Some(false);
        let keep = cx.background_executor().spawn(async move { machine.keep_results(&packed) });
        cx.spawn(async move |store, cx| {
            keep.await;
            let _ = store.update(cx, |store, cx| {
                if store.keeping.take() == Some(true) {
                    store.keep(cx);
                }
            });
        })
        .detach();
    }

    /// A store that already has results. It does nothing by itself.
    pub fn with_report(machine: Arc<dyn Machine>, report: Option<Report>) -> Self {
        let mut store = Self { now: now(), ..Self::default() };
        if let Some(report) = report {
            store.take(Scanned::new(report, &*machine), Order::Sort);
        }
        store.assistants = machine.assistants();
        store.machine = Some(machine);
        store.load_settings();
        store
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        self.now = now();
        cx.notify();
        let due = self
            .last_scan
            .is_none_or(|last| cx.background_executor().now().duration_since(last) >= RESCAN);
        let github = self.settings.as_ref().is_some_and(|settings| settings.github);
        if due && github && !self.scanning && !self.busy_cleaning() && in_tray(cx) {
            self.scan(Order::Keep, cx);
        }
        self.look_for_update(cx);
    }

    /// Asks once a day whether there is a newer version, if that is on.
    /// Installs nothing.
    fn look_for_update(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.machine.clone() else { return };
        let now = cx.background_executor().now();
        let on = self.settings.as_ref().is_some_and(|settings| settings.updates);
        if !on || self.next_look.is_some_and(|next| now < next) {
            return;
        }
        self.ask_for_version(machine, false, cx);
    }

    /// The person pressed "Check for updates".
    pub fn check_now(&mut self, cx: &mut Context<Self>) {
        let updating = self.update.as_ref().is_some_and(|update| update.running);
        if updating || self.check == Some(Check::Asking) {
            return;
        }
        let Some(machine) = self.machine.clone() else { return };
        self.check = Some(Check::Asking);
        cx.notify();
        self.ask_for_version(machine, true, cx);
    }

    fn ask_for_version(
        &mut self,
        machine: Arc<dyn Machine>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        self.next_look = Some(cx.background_executor().now() + LOOK);
        let (sender, found) = async_channel::bounded(1);
        on_own_thread(cx, move || {
            let found = machine.latest_version();
            let _ = sender.try_send(found.map(|version| (version, machine.update_command())));
        });
        cx.spawn(async move |store, cx| {
            // Ends without an answer when the work does, which drops the sender.
            let found = found.recv().await.unwrap_or_else(|_| Err("Could not ask GitHub.".into()));
            let _ = store.update(cx, |store, cx| {
                if pressed {
                    store.checked(&found, cx);
                }
                match found {
                    Ok((version, command)) => store.offer(version, command, cx),
                    // Most likely offline. Not worth a word if nobody asked.
                    Err(_) => {
                        store.next_look = Some(cx.background_executor().now() + LOOK_AGAIN);
                    }
                }
            });
        })
        .detach();
    }

    fn checked(
        &mut self,
        found: &Result<(String, Option<String>), String>,
        cx: &mut Context<Self>,
    ) {
        self.check = match found {
            Ok((version, _)) if update::is_newer(version) => {
                // Asked for, so also one that was turned down before. The panel
                // makes way for the strip that offers it.
                self.not_now = None;
                self.about = false;
                None
            }
            Ok(_) => Some(Check::Latest),
            Err(error) => Some(Check::Failed(error.clone())),
        };
        cx.notify();
    }

    /// Again with every scan, for one that was installed in the meantime.
    fn look_for_assistants(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.machine.clone() else { return };
        let look = cx.background_executor().spawn(async move { machine.assistants() });
        cx.spawn(async move |store, cx| {
            let found = look.await;
            let _ = store.update(cx, |store, cx| {
                store.assistants = found;
                cx.notify();
            });
        })
        .detach();
    }

    fn offer(&mut self, version: String, command: Option<String>, cx: &mut Context<Self>) {
        let running = self.update.as_ref().is_some_and(|update| update.running);
        let on = self.settings.as_ref().is_some_and(|settings| settings.updates);
        if on && !running && update::is_newer(&version) && self.not_now.as_ref() != Some(&version) {
            self.update = Some(Update { version, command, running: false, error: None });
            cx.notify();
        }
    }

    /// The person read the command and pressed "Update and restart".
    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        if self.busy_cleaning() {
            return;
        }
        let (Some(machine), Some(update)) = (self.machine.clone(), &mut self.update) else {
            return;
        };
        let Some(command) = update.command.clone().filter(|_| !update.running) else { return };
        update.running = true;
        update.error = None;
        cx.notify();
        let install = cx.background_executor().spawn(async move { machine.update(&command) });
        cx.spawn(async move |store, cx| {
            let error = install.await;
            let _ = store.update(cx, |store, cx| {
                if let Some(update) = &mut store.update {
                    update.running = false;
                    update.error = Some(error);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Says no more about this version until the app starts again.
    pub fn skip_update(&mut self, cx: &mut Context<Self>) {
        if let Some(update) = self.update.take_if(|update| !update.running) {
            self.not_now = Some(update.version);
            cx.notify();
        }
    }

    /// Not in place of the commands, which want an answer first.
    pub fn show_about(&mut self, cx: &mut Context<Self>) {
        if self.cleanup.is_none() {
            self.about = true;
            self.check.take_if(|check| *check != Check::Asking);
            cx.notify();
        }
    }

    pub fn close_about(&mut self, cx: &mut Context<Self>) {
        self.about = false;
        cx.notify();
    }

    fn load_settings(&mut self) {
        let Some(machine) = &self.machine else { return };
        self.settings_error = None;
        // A damaged file is reported once and put aside, so ask again.
        for _ in 0..2 {
            match machine.load_settings() {
                Ok(settings) => {
                    self.settings = Some(settings);
                    return;
                }
                Err(error) => {
                    self.settings_error.get_or_insert(error);
                }
            }
        }
    }

    /// What can be chosen besides a status. Cheap.
    pub fn choices(&self) -> &Choices {
        &self.choices
    }

    /// Counts for the filter tabs, after the search and `narrow`. Cheap.
    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// What the list shows. Cheap.
    pub fn visible(&self) -> Rc<[Group]> {
        self.visible.clone()
    }

    fn update_found(&mut self) {
        let all = self.groups.as_deref().unwrap_or_default();
        // A project that is gone would leave the list empty for no visible reason.
        if let Some(project) = &self.narrow.project
            && !all.iter().any(|group| group.path == *project)
        {
            self.narrow.project = None;
        }
        let matching = search(all, &self.query);
        self.choices = choices(all, &matching, &self.narrow);
        self.found = narrow_down(&matching, &self.narrow).into();
        self.counts = count_by_status(&self.found);
        self.update_visible();
    }

    fn update_visible(&mut self) {
        self.visible = match self.filter {
            Filter::All => self.found.clone(),
            Filter::Only(status) => filter_by_status(&self.found, status).into(),
        };
    }

    /// Ages in the list count to here, so they agree with the reasons.
    pub fn listed_at(&self) -> i64 {
        self.scanned_at.unwrap_or(self.now)
    }

    /// Whether there are commands that clean this up. Cheap.
    pub fn cleanable(&self, item: &Item) -> bool {
        self.cleanable.contains(&item.target)
    }

    /// Everything that is probably done and can be cleaned up from here.
    pub fn all_done_targets(&self) -> Vec<Target> {
        self.done.clone()
    }

    /// Quitting now would cut a cleanup short. A running scan can just be left.
    pub fn busy_cleaning(&self) -> bool {
        self.cleanup.as_ref().is_some_and(|cleanup| cleanup.running)
    }

    /// Scans for a window that is brought to the front. When the app starts, it
    /// has just begun to.
    pub fn look_again(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let young = self.last_scan.is_some_and(|last| now.duration_since(last) < JUST_STARTED);
        if self.scanning && young {
            self.sort = true;
        } else {
            self.scan(Order::Sort, cx);
        }
    }

    /// Scans in the background. The old results stay until the new ones are
    /// there. During a scan, this asks for one more after it.
    pub fn scan(&mut self, order: Order, cx: &mut Context<Self>) {
        let Some(machine) = self.machine.clone() else { return };
        cx.notify();
        if self.scanning {
            if self.queued != Some(Order::Sort) {
                self.queued = Some(order);
            }
            return;
        }
        self.last_scan = Some(cx.background_executor().now());
        if self.settings.is_none() {
            self.load_settings();
        }
        let Some(settings) = self.settings.clone() else {
            self.scan_error = self.settings_error.clone();
            self.wanted = None;
            return;
        };
        self.scanning = true;
        self.filling = self.report.is_none();
        self.gone.clear();
        let options = Options {
            roots: settings.roots,
            limits: Limits {
                worktree_idle_hours: settings.worktree_idle_hours,
                process_age_hours: settings.process_age_hours,
            },
            github: settings.github,
        };
        let asked_github = options.github;
        // A list that is fresh stays until the scan is complete.
        let before = (self.stale || self.report.is_none()).then(|| self.report.clone());
        let (sender, early) = async_channel::unbounded();
        let scan = cx.background_executor().spawn(async move {
            let show = |Early { report, found_all }: Early| {
                if let Some(before) = &before
                    // A whole list from the last time says more than a part of this one.
                    && (found_all || before.is_none())
                {
                    let report = with_last_docker(report, before.as_ref());
                    let _ = sender.try_send(Scanned::new(report, &*machine));
                }
            };
            let scan =
                || machine.scan(&options, &show).map(|report| Scanned::new(report, &*machine));
            catch_unwind(AssertUnwindSafe(scan)).unwrap_or_else(|panic| {
                Err(format!("The scan stopped before it finished: {}.", panic_message(&*panic)))
            })
        });
        cx.spawn(async move |store, cx| {
            let mut order = order;
            // Ends when the scan does, which drops the sender.
            while let Ok(scanned) = early.recv().await {
                let _ = store.update(cx, |store, cx| store.show_early(scanned, order, cx));
                order = Order::Keep;
            }
            let result = scan.await;
            // An error here only means that the app is closing.
            let _ =
                store.update(cx, |store, cx| store.finish_scan(result, order, asked_github, cx));
        })
        .detach();
    }

    /// Shows what a scan has so far. Like the results from the last time, it is
    /// only for looking: a cleanup waits until the scan is complete.
    fn show_early(&mut self, scanned: Scanned, order: Order, cx: &mut Context<Self>) {
        // Nothing yet does not mean that there is nothing.
        if scanned.groups.is_empty() {
            return;
        }
        self.now = now();
        self.take(scanned, order);
        self.stale = true;
        cx.notify();
    }

    fn finish_scan(
        &mut self,
        result: Result<Scanned, String>,
        order: Order,
        asked_github: bool,
        cx: &mut Context<Self>,
    ) {
        self.scanning = false;
        // While the list was filled in, new rows did not move the others. Now
        // they can go where they belong, unless the person is at it already.
        let untouched = self.open.is_empty() && self.selected.is_empty();
        let sort = std::mem::take(&mut self.filling) && untouched;
        let order = if std::mem::take(&mut self.sort) || sort { Order::Sort } else { order };
        self.now = now();
        match result {
            Ok(mut scanned) => {
                if !self.gone.is_empty() {
                    scanned.leave_out(&self.gone);
                }
                let news = self.merged.update(&scanned.report, asked_github, in_tray(cx));
                if let Some(news) = news {
                    cx.show_system_notification(SystemNotification {
                        tag: news.tag.into(),
                        title: news.title.into(),
                        body: news.body.into(),
                        actions: Vec::new(),
                    });
                }
                self.take(scanned, order);
                self.scan_error = None;
                self.stale = false;
                self.keep(cx);
                if let Some(mut wanted) = self.wanted.take() {
                    let there: HashSet<_> = items(self.groups.as_deref().unwrap_or_default())
                        .map(|item| &item.target)
                        .collect();
                    wanted.retain(|target| there.contains(target));
                    self.review(&wanted, cx);
                }
            }
            Err(error) => {
                self.scan_error = Some(error);
                self.wanted = None;
            }
        }
        self.look_for_assistants(cx);
        if !self.stale {
            self.measure(cx);
        }
        cx.notify();
        if let Some(order) = self.queued.take() {
            self.scan(order, cx);
        }
    }

    /// Finds out in the background how much room there is to win. Only looks
    /// at worktrees that are probably done: the others may be large, busy and
    /// are not about to go. Docker measures all volumes at once anyway.
    fn measure(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.machine.clone() else { return };
        let worth = |item: &&Item| match &item.kind {
            Kind::Worktree(worktree) => {
                item.status == Status::ProbablyDone && !worktree.folder_missing
            }
            Kind::Volume(_) => true,
            _ => false,
        };
        let there: HashSet<Target> = items(self.groups.as_deref().unwrap_or_default())
            .filter(worth)
            .map(|item| item.target.clone())
            .collect();
        // One that is used again is measured again once it is done.
        self.measured.retain(|target| there.contains(target));
        self.sizes.retain(|target, _| there.contains(target));
        let targets: Vec<Target> = there.difference(&self.measured).cloned().collect();
        if self.measuring.is_some() || self.busy_cleaning() || targets.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.measuring = Some(stop.clone());
        let (sender, found) = async_channel::unbounded();
        let work = targets.clone();
        let stopped = stop.clone();
        on_own_thread(cx, move || {
            let found = |some| drop(sender.try_send(some));
            machine.measure(&work, &stopped, &found);
        });
        cx.spawn(async move |store, cx| {
            // Ends when the work does, which drops the sender.
            while let Ok(some) = found.recv().await {
                let _ = store.update(cx, |store, cx| {
                    store.measured.extend(some.iter().map(|(target, _)| target.clone()));
                    store.sizes.extend(some);
                    cx.notify();
                });
            }
            let _ = store.update(cx, |store, cx| {
                store.measuring = None;
                if !stop.load(Ordering::Relaxed) {
                    store.measured.extend(targets);
                    store.keep(cx);
                }
                // What a scan found in the meantime.
                store.measure(cx);
            });
        })
        .detach();
    }

    fn take(&mut self, scanned: Scanned, order: Order) {
        let Scanned { report, groups, cleanable } = scanned;
        let groups = match &self.groups {
            Some(previous) if order == Order::Keep => keep_places(groups, previous),
            _ => groups,
        };
        self.done = items(&groups)
            .filter(|item| item.status == Status::ProbablyDone && cleanable.contains(&item.target))
            .map(|item| item.target.clone())
            .collect();
        self.cleanable = cleanable;
        let mut there: HashSet<&str> = items(&groups).map(|item| item.id.as_str()).collect();
        self.selected.retain(|id| there.remove(id.as_str()));
        self.groups = Some(groups);
        self.warnings = report.warnings.clone();
        self.scanned_at = Some(report.scanned_at);
        self.report = Some(report);
        self.update_found();
    }

    /// Saves the changed settings, then scans.
    pub fn save(&mut self, settings: Settings, cx: &mut Context<Self>) {
        let Some(machine) = &self.machine else { return };
        cx.notify();
        match machine.save_settings(settings) {
            Ok(saved) => {
                if !saved.updates {
                    self.update.take_if(|update| !update.running);
                } else if self.update.is_none() {
                    self.next_look = None;
                }
                // These change nothing in the list.
                let (updates, appearance) = (saved.updates, saved.appearance);
                let same = |old| Settings { updates, appearance, ..old } == saved;
                let scan = !self.settings.take().is_some_and(same);
                self.settings = Some(saved);
                self.settings_error = None;
                self.look_for_update(cx);
                if scan {
                    self.scan(Order::Sort, cx);
                }
            }
            // What was saved before still applies.
            Err(error) => self.settings_error = Some(error),
        }
    }

    /// Asks for a folder and adds it.
    pub fn add_folder(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |store, cx| {
            // The system drops the question when the app closes.
            let Ok(answer) = answer.await else { return };
            let _ = store.update(cx, |store, cx| match answer {
                Ok(folders) => store.add_roots(folders.unwrap_or_default(), cx),
                Err(error) => {
                    store.settings_error = Some(format!("Could not ask for a folder: {error}."));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn add_roots(&mut self, folders: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            self.load_settings();
            cx.notify();
        }
        let Some(mut settings) = self.settings.clone() else { return };
        let before = settings.roots.len();
        for folder in folders {
            if !settings.roots.contains(&folder) {
                settings.roots.push(folder);
            }
        }
        if settings.roots.len() > before {
            self.save(settings, cx);
        }
    }

    pub fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.to_owned());
        }
        cx.notify();
    }

    pub fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.filter = filter;
        self.update_visible();
        cx.notify();
    }

    pub fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.query = query;
        self.update_found();
        cx.notify();
    }

    pub fn set_narrow(&mut self, narrow: Narrow, cx: &mut Context<Self>) {
        self.narrow = narrow;
        self.update_found();
        cx.notify();
    }

    /// Ticks rows, or takes the ticks away.
    pub fn select<'a>(
        &mut self,
        ids: impl IntoIterator<Item = &'a str>,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        for id in ids {
            if on {
                self.selected.insert(id.to_owned());
            } else {
                self.selected.remove(id);
            }
        }
        cx.notify();
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.selected.clear();
        cx.notify();
    }

    /// The ticked rows in the order of the list, each with its project. Also
    /// those that a filter hides.
    pub fn selection(&self) -> Vec<(&Group, &Item)> {
        let groups = self.groups.as_deref().unwrap_or_default();
        groups
            .iter()
            .flat_map(|group| group.items.iter().map(move |item| (group, item)))
            .filter(|(_, item)| self.selected.contains(&item.id))
            .collect()
    }

    /// How many ticked rows a filter, the search or a folded project hides.
    pub fn selected_out_of_sight(&self) -> usize {
        let shown = self.visible.iter().filter(|group| !self.is_folded(group));
        let seen = shown
            .flat_map(|group| &group.items)
            .filter(|item| self.selected.contains(&item.id))
            .count();
        self.selected.len() - seen
    }

    /// Whether projects can be folded. What was searched for is always shown.
    pub fn folds(&self) -> bool {
        self.query.is_empty() && self.narrow.project.is_none()
    }

    pub fn is_folded(&self, group: &Group) -> bool {
        self.folds()
            && self.settings.as_ref().is_some_and(|settings| settings.folded.contains(&group.key()))
    }

    /// Folds one project or unfolds it, and remembers that.
    pub fn fold(&mut self, key: String, fold: bool, cx: &mut Context<Self>) {
        self.change_folded(cx, |folded| {
            if fold {
                folded.insert(key);
            } else {
                folded.remove(&key);
            }
        });
    }

    /// Also the projects that a filter hides.
    pub fn fold_all(&mut self, fold: bool, cx: &mut Context<Self>) {
        let all = self.groups.iter().flatten().filter(|_| fold).map(Group::key).collect();
        self.change_folded(cx, |folded| *folded = all);
    }

    fn change_folded(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut BTreeSet<String>),
    ) {
        let (Some(settings), Some(machine)) = (&mut self.settings, &self.machine) else { return };
        change(&mut settings.folded);
        // The window still does it if the disk is full.
        if let Err(error) = machine.save_settings(settings.clone()) {
            self.settings_error = Some(error);
        }
        cx.notify();
    }

    /// Clears the search and every filter.
    pub fn show_everything(&mut self, cx: &mut Context<Self>) {
        self.filter = Filter::All;
        self.narrow = Narrow::default();
        self.set_query(String::new(), cx);
    }

    /// Shows the exact commands for these. Runs nothing. With a list from the
    /// last time, it waits for the scan and goes by what that finds.
    pub fn review(&mut self, targets: &[Target], cx: &mut Context<Self>) {
        if self.stale {
            self.wanted = Some(targets.to_vec());
            self.scan(Order::Keep, cx);
        } else if !self.busy_cleaning() {
            self.cleanup = self.prepare(targets);
            cx.notify();
        }
    }

    /// `None` when there is nothing to show.
    pub(crate) fn prepare(&self, targets: &[Target]) -> Option<Cleanup> {
        let (machine, report) = (self.machine.as_ref()?, self.report.as_ref()?);
        let groups = self.groups.as_deref()?;
        let mut known: HashMap<&Target, &Item> = HashMap::new();
        let mut inside: HashMap<&Path, Vec<&Item>> = HashMap::new();
        for item in items(groups) {
            known.entry(&item.target).or_insert(item);
            if let Some(worktree) = worktree_of(item) {
                inside.entry(worktree).or_default().push(item);
            }
        }
        let mut seen = HashSet::new();
        let targets: Vec<&Target> = targets.iter().filter(|target| seen.insert(*target)).collect();
        let mut plans = Vec::new();
        let mut skipped = Vec::new();
        for (target, plan) in targets.iter().zip(machine.plans(report, &targets)) {
            let item = known.get(target).copied();
            match plan {
                Ok(plan) => plans.push((plan, item)),
                Err(why) => {
                    let name = item.map_or("Something that is gone", |item| &item.name);
                    skipped.push((name.to_owned(), why));
                }
            }
        }
        let of_worktree: HashMap<&Path, &Plan> = plans
            .iter()
            .filter_map(|(plan, _)| match &plan.target {
                Target::Worktree(path) => Some((path.as_path(), plan)),
                _ => None,
            })
            .collect();
        let extra: Vec<bool> = plans
            .iter()
            .map(|(_, item)| {
                item.is_some_and(|item| {
                    let plan = worktree_of(item).and_then(|path| of_worktree.get(path));
                    plan.is_some_and(|plan| covers(plan, item))
                })
            })
            .collect();
        let mut extra = extra.into_iter();
        plans.retain(|_| !extra.next().unwrap_or(false));
        // What runs in a worktree goes before it, and a volume after the
        // containers that use it.
        plans.sort_by_key(|(plan, _)| match plan.target {
            Target::Process { .. } => 0,
            Target::Container(_) => 1,
            Target::Worktree(_) => 2,
            Target::Volume(_) => 3,
        });
        let plans: Vec<_> = plans
            .into_iter()
            .map(|(plan, item)| {
                let mut frees = Frees::default();
                let inside = match &plan.target {
                    Target::Worktree(path) => inside.get(path.as_path()),
                    _ => None,
                };
                let inside = inside.into_iter().flatten().copied();
                let inside = inside.filter(|item| covers(&plan, item));
                item.into_iter().chain(inside).for_each(|item| frees.add(item, &self.sizes));
                PlannedRun { plan, done: 0, result: None, frees }
            })
            .collect();
        (!plans.is_empty() || !skipped.is_empty()).then_some(Cleanup {
            plans,
            skipped,
            running: false,
            current: BTreeSet::new(),
        })
    }

    /// The person read the commands and clicked to run them.
    pub fn run_cleanup(&mut self, cx: &mut Context<Self>) {
        let (Some(machine), Some(cleanup)) = (self.machine.clone(), &mut self.cleanup) else {
            return;
        };
        let ran = cleanup.plans.iter().any(|run| run.result.is_some());
        if cleanup.running || ran || cleanup.plans.is_empty() {
            return;
        }
        cleanup.running = true;
        if let Some(measuring) = &self.measuring {
            measuring.store(true, Ordering::Relaxed);
        }
        cx.notify();
        let plans: Vec<Plan> = cleanup.plans.iter().map(|run| run.plan.clone()).collect();
        let (sender, events) = async_channel::unbounded();
        let run = cx.background_executor().spawn(async move {
            let run = |index: usize, done: &mut dyn FnMut(usize)| {
                let run = || machine.run(&plans[index], done);
                catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|panic| {
                    Err(format!("Something went wrong: {}.", panic_message(&*panic)))
                })
            };
            cleanup::run_all(&plans, run, |index, event| {
                let _ = sender.try_send((index, event));
            });
        });
        cx.spawn(async move |store, cx| {
            // Ends when the last run does, which drops the sender.
            while let Ok((index, event)) = events.recv().await {
                let _ = store.update(cx, |store, cx| store.cleanup_event(index, event, cx));
            }
            run.await;
            let _ = store.update(cx, |store, cx| {
                if let Some(cleanup) = &mut store.cleanup {
                    cleanup.running = false;
                }
                store.scan(Order::Keep, cx);
            });
        })
        .detach();
    }

    /// Takes what a plan has cleaned up out of the list, without waiting for a
    /// scan. If it is still there after all, the next one brings it back.
    fn forget(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(run) = self.cleanup.as_ref().and_then(|cleanup| cleanup.plans.get(index)) else {
            return;
        };
        let gone: HashSet<Target> = items(self.groups.as_deref().unwrap_or_default())
            .filter(|item| item.target == run.plan.target || covers(&run.plan, item))
            .map(|item| item.target.clone())
            .collect();
        let Some(report) = self.report.take() else { return };
        let cleanable = std::mem::take(&mut self.cleanable);
        let mut left = Scanned { report, groups: Vec::new(), cleanable };
        left.leave_out(&gone);
        self.take(left, Order::Keep);
        self.sizes.retain(|target, _| !gone.contains(target));
        self.gone.extend(gone);
        self.keep(cx);
        cx.notify();
    }

    fn cleanup_event(&mut self, index: usize, event: Event, cx: &mut Context<Self>) {
        let Some(cleanup) = &mut self.cleanup else { return };
        let Some(run) = cleanup.plans.get_mut(index) else { return };
        match event {
            Event::Started => {
                cleanup.current.insert(index);
            }
            Event::Done(steps) => run.done = steps,
            Event::Ended(result) => {
                cleanup.current.remove(&index);
                let worked = result.is_ok();
                run.result = Some(result);
                if worked {
                    self.forget(index, cx);
                }
            }
        }
        cx.notify();
    }

    /// Closes the commands. Not possible while they run.
    pub fn close_cleanup(&mut self, cx: &mut Context<Self>) {
        if !self.busy_cleaning() {
            self.cleanup = None;
            cx.notify();
        }
    }
}

/// The worktree that a process or container runs in.
fn worktree_of(item: &Item) -> Option<&Path> {
    match &item.kind {
        Kind::Process { process, .. } => process.worktree_path.as_deref(),
        Kind::Container(container) => container.worktree_path.as_deref(),
        _ => None,
    }
}

/// Whether a worktree's plan already takes care of this process or container.
fn covers(plan: &Plan, item: &Item) -> bool {
    let Target::Worktree(worktree) = &plan.target else { return false };
    if worktree_of(item) != Some(worktree) {
        return false;
    }
    let names = match &item.kind {
        Kind::Process { process, .. } => vec![process.pid.to_string()],
        Kind::Container(container) => vec![container.id.clone(), container.name.clone()],
        _ => return false,
    };
    let named = || {
        plan.steps
            .iter()
            .flat_map(|step| &step.args)
            .any(|arg| names.iter().any(|name| name == arg))
    };
    // A plan leaves out what is not abandoned, and then it needs its own.
    item.status == Status::ProbablyDone || named()
}

fn items(groups: &[Group]) -> impl Iterator<Item = &Item> {
    groups.iter().flat_map(|group| &group.items)
}

/// The app is running, but there is no window to look at.
fn in_tray(cx: &App) -> bool {
    cx.windows().is_empty()
}

/// For work that may wait for minutes on another program. GPUI has as few as
/// two background threads, and a scan needs one of them. If the work panics or
/// there cannot be another thread, it is dropped, with what it holds.
fn on_own_thread(cx: &App, work: impl FnOnce() + Send + 'static) {
    let executor = cx.background_executor().scheduler_executor();
    let work = async move || drop(catch_unwind(AssertUnwindSafe(work)));
    let start = || executor.spawn_dedicated(move |_| work()).detach();
    let _ = catch_unwind(AssertUnwindSafe(start));
}

fn panic_message(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<&str>().copied();
    text.or_else(|| panic.downcast_ref::<String>().map(String::as_str)).unwrap_or("unknown error")
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        collections::VecDeque,
        path::PathBuf,
        sync::{Mutex, MutexGuard},
    };

    use Status::{InUse, ProbablyDone, Unknown};
    use gpui::{AppContext, Entity, TestAppContext};
    use leftovers::{
        cleanup::Step,
        model::{Agent, Container, Process, Worktree},
    };

    use super::*;
    use crate::{appearance::Appearance, fixtures::*, items::Sort};

    type Load = Result<Settings, String>;

    /// Answers from a script and writes down what it was asked.
    #[derive(Default)]
    struct Script {
        /// Reports to give in turn; the last one again and again.
        reports: Mutex<VecDeque<Report>>,
        /// Given in turn by the next scan before its report.
        early: Mutex<Vec<Early>>,
        loads: Mutex<VecDeque<Load>>,
        disk_full: bool,
        scans: Mutex<Vec<Options>>,
        ran: Mutex<Vec<Target>>,
        measured: Mutex<Vec<Target>>,
        kept: Mutex<Vec<u8>>,
        /// Answers to give in turn when asked for the latest version.
        versions: Mutex<VecDeque<Result<String, String>>>,
        updated: Mutex<Vec<String>>,
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    impl Script {
        fn new(reports: impl IntoIterator<Item = Report>) -> Self {
            Self { reports: Mutex::new(reports.into_iter().collect()), ..Self::default() }
        }

        fn loading(mut self, loads: impl IntoIterator<Item = Load>) -> Self {
            self.loads = Mutex::new(loads.into_iter().collect());
            self
        }

        fn scan_count(&self) -> usize {
            lock(&self.scans).len()
        }
    }

    impl Machine for Script {
        fn scan(&self, options: &Options, early: &dyn Fn(Early)) -> Result<Report, String> {
            lock(&self.scans).push(options.clone());
            std::mem::take(&mut *lock(&self.early)).into_iter().for_each(early);
            let mut reports = lock(&self.reports);
            let next =
                if reports.len() > 1 { reports.pop_front() } else { reports.front().cloned() };
            match next {
                Some(report) if report.warnings == ["panic"] => panic!("git went missing"),
                Some(report) if report.warnings == ["error"] => Err("No git".into()),
                Some(report) => Ok(report),
                None => Ok(report(vec![])),
            }
        }

        fn plan(&self, _: &Report, target: &Target) -> Result<Plan, String> {
            let step = |args: &[&str]| Step {
                program: "do".into(),
                args: args.iter().map(|arg| arg.to_string()).collect(),
            };
            let steps = match target {
                Target::Worktree(path) if path.ends_with("dirty") => {
                    return Err("It has uncommitted files.".into());
                }
                Target::Process { pid, .. } => vec![step(&["stop", &pid.to_string()])],
                // The worktree's own processes come first.
                Target::Worktree(_) => vec![step(&["stop", "77"]), step(&["remove"])],
                _ => vec![step(&["one"]), step(&["two"])],
            };
            Ok(Plan::example(target.clone(), String::new(), steps, None))
        }

        fn run(&self, plan: &Plan, done: &mut dyn FnMut(usize)) -> Result<(), String> {
            lock(&self.ran).push(plan.target.clone());
            done(1);
            match &plan.target {
                Target::Container(id) if id.starts_with("fails") => Err("It is back.".into()),
                Target::Container(id) if id.starts_with("panics") => panic!("oh no"),
                _ => {
                    done(plan.steps.len());
                    Ok(())
                }
            }
        }

        fn measure(
            &self,
            targets: &[Target],
            _: &AtomicBool,
            found: &(dyn Fn(Vec<(Target, Size)>) + Sync),
        ) {
            lock(&self.measured).extend(targets.iter().cloned());
            for target in targets.iter().filter(|target| **target != volume_target("odd")) {
                found(vec![(target.clone(), Size { bytes: 5 << 20, at_least: false })]);
            }
        }

        fn last_results(&self) -> Option<Saved> {
            saved::unpack(&lock(&self.kept))
        }

        fn keep_results(&self, packed: &[u8]) {
            *lock(&self.kept) = packed.to_vec();
        }

        fn latest_version(&self) -> Result<String, String> {
            lock(&self.versions).pop_front().unwrap_or_else(|| Err("Offline".into()))
        }

        fn update_command(&self) -> Option<String> {
            Some("install".into())
        }

        fn update(&self, command: &str) -> String {
            lock(&self.updated).push(command.into());
            "It is open.".into()
        }

        fn load_settings(&self) -> Load {
            lock(&self.loads).pop_front().unwrap_or_else(|| Ok(stored()))
        }

        fn save_settings(&self, settings: Settings) -> Load {
            if self.disk_full { Err("Disk full".into()) } else { Ok(settings) }
        }
    }

    fn stored() -> Settings {
        Settings { roots: vec!["/code".into()], ..Settings::default() }
    }

    fn open(script: Script, cx: &mut TestAppContext) -> (Arc<Script>, Entity<Store>) {
        let script = Arc::new(script);
        let store = cx.new(|cx| Store::on(script.clone(), cx));
        (script, store)
    }

    fn one(worktrees: Vec<Worktree>, processes: Vec<Process>) -> Report {
        report(vec![project("app", worktrees, processes)])
    }

    fn names(store: &Store) -> Vec<String> {
        let visible = store.visible();
        items(&visible).map(|item| item.name.clone()).collect()
    }

    /// Everything but Docker or GitHub.
    fn late(report: Report) -> Mutex<Vec<Early>> {
        Mutex::new(vec![Early { report, found_all: true }])
    }

    fn marked(mark: &str) -> Report {
        Report { warnings: vec![mark.into()], ..report(vec![]) }
    }

    fn volume_target(name: &str) -> Target {
        Target::Volume(name.into())
    }

    #[gpui::test]
    fn an_early_list_is_only_for_looking(cx: &mut TestAppContext) {
        let early = Report {
            warnings: vec!["Docker has not answered yet.".into()],
            ..one(vec![worktree("done", ProbablyDone)], vec![])
        };
        let mut complete = Report { warnings: vec![], ..early.clone() };
        complete.other.volumes = vec![volume("data", Unknown)];
        let script = Script { early: late(early.clone()), ..Script::new([complete]) };
        let (script, store) = open(script, cx);
        // What the window can draw while a scan runs: how fresh, and what.
        let drawn = Rc::new(RefCell::new(Vec::<(bool, Vec<String>)>::new()));
        let seen = drawn.clone();
        let _looking = cx.update(|cx| {
            cx.observe(&store, move |store, cx| {
                store.update(cx, |store, cx| {
                    if !store.scanning || store.report.is_none() {
                        return;
                    }
                    seen.borrow_mut().push((store.is_stale(), names(store)));
                    // Between the two lists, somebody wants to clean up.
                    if store.is_stale() && !store.checking_first() {
                        assert_eq!(store.warnings, ["Docker has not answered yet."]);
                        store.review(&[Target::Worktree(worktree("done", ProbablyDone).path)], cx);
                        assert!(store.cleanup.is_none() && store.checking_first());
                    }
                });
            })
        });
        cx.run_until_parked();
        assert_eq!(drawn.borrow()[0], (true, vec!["done".to_owned()]));
        store.read_with(cx, |store, _| {
            assert!(!store.is_stale() && store.warnings.is_empty());
            assert_eq!(names(store), ["done", "data"]);
            assert_eq!(store.cleanup.as_ref().unwrap().plans.len(), 1, "now it is shown");
        });
        assert!(lock(&script.ran).is_empty());

        // A complete list stays until the next one is complete.
        drawn.borrow_mut().clear();
        *lock(&script.early) = lock(&late(early)).clone();
        store.update(cx, |store, cx| store.scan(Order::Keep, cx));
        cx.run_until_parked();
        let complete = (false, vec!["done".to_owned(), "data".to_owned()]);
        assert!(!drawn.borrow().is_empty() && drawn.borrow().iter().all(|it| *it == complete));

        // An early list with nothing in it says nothing.
        let (_, store) =
            open(Script { early: late(report(vec![])), ..Script::new([marked("error")]) }, cx);
        cx.run_until_parked();
        store.read_with(cx, |store, _| assert!(store.report.is_none() && !store.is_stale()));
    }

    #[gpui::test]
    fn the_first_list_fills_in_and_is_sorted_in_the_end(cx: &mut TestAppContext) {
        let (murky, busy) = (worktree("murky", Unknown), worktree("busy", InUse));
        // Then GitHub says that it was merged.
        let merged = worktree("busy", ProbablyDone);
        let part = |worktrees| Early { report: one(worktrees, vec![]), found_all: false };
        let steps = || {
            Mutex::new(vec![
                part(vec![]),
                part(vec![murky.clone()]),
                part(vec![murky.clone(), busy.clone()]),
            ])
        };
        let complete = || one(vec![murky.clone(), merged.clone()], vec![]);
        for touched in [false, true] {
            let script = Script { early: steps(), ..Script::new([complete()]) };
            let (script, store) = open(script, cx);
            let drawn = Rc::new(RefCell::new(Vec::<Vec<String>>::new()));
            let seen = drawn.clone();
            let _looking = cx.update(|cx| {
                cx.observe(&store, move |store, cx| {
                    store.update(cx, |store, _| {
                        if !store.scanning || store.report.is_none() {
                            return;
                        }
                        assert!(store.filling && store.is_stale());
                        seen.borrow_mut().push(names(store));
                        if touched {
                            let id = items(&store.visible()).next().unwrap().id.clone();
                            store.open.insert(id);
                        }
                    });
                })
            });
            store.read_with(cx, |store, _| assert!(store.filling && store.groups.is_none()));
            cx.run_until_parked();
            let mut drawn = drawn.borrow().clone();
            drawn.dedup();
            assert_eq!(drawn.last().unwrap(), &["murky", "busy"]);
            assert_eq!(drawn[0], ["murky"]);
            store.read_with(cx, |store, _| {
                assert!(!store.filling && !store.is_stale());
                // Nothing moves away from under a person who has opened a row.
                let order = if touched { ["murky", "busy"] } else { ["busy", "murky"] };
                assert_eq!(names(store), order);
            });

            // With a list from the last time, a part of the next one is not shown.
            let next = Script { early: steps(), ..Script::new([complete()]) };
            *lock(&next.kept) = lock(&script.kept).clone();
            let (_, next) = open(next, cx);
            next.read_with(cx, |store, _| assert!(!store.filling && store.is_stale()));
            let _looking = cx.update(|cx| {
                cx.observe(&next, |store, cx| assert_eq!(store.read(cx).counts().all, 2))
            });
            cx.run_until_parked();
            next.read_with(cx, |store, _| assert!(!store.is_stale()));
        }
    }

    #[test]
    fn an_early_list_keeps_what_docker_had_the_last_time() {
        let with_volume = |mut project: Project, name: &str| {
            project.docker.volumes = vec![volume(name, Unknown)];
            project
        };
        let tree = |name| vec![worktree(name, InUse)];
        let mut last = report(vec![
            with_volume(project("app", tree("old"), vec![]), "app-data"),
            with_volume(project("only", tree("gone"), vec![]), "only-data"),
            project("plain", tree("gone"), vec![]),
        ]);
        last.other.volumes = vec![volume("data", Unknown)];
        let without_github = one(tree("new"), vec![]);
        let fresh = with_last_docker(without_github.clone(), Some(&last));
        assert!(fresh.projects.len() == 1 && fresh.other.is_empty(), "Docker has answered");
        let early = Report { warnings: vec![WAITING_FOR_DOCKER.into()], ..without_github };
        assert_eq!(with_last_docker(early.clone(), None).projects.len(), 1);
        let filled = with_last_docker(early, Some(&last));
        let rows: Vec<_> = filled
            .projects
            .iter()
            .map(|it| (&*it.name, it.worktrees.len(), it.docker.volumes.len()))
            .collect();
        assert_eq!(rows, [("app", 1, 1), ("only", 0, 1)]);
        assert_eq!(filled.projects[0].worktrees[0].name, "new");
        assert_eq!(filled.other.volumes.len(), 1);
    }

    #[gpui::test]
    fn measures_each_thing_once(cx: &mut TestAppContext) {
        let gone = Worktree { folder_missing: true, ..worktree("gone", ProbablyDone) };
        let worktrees = vec![worktree("done", ProbablyDone), worktree("busy", InUse), gone];
        let mut first = one(worktrees.clone(), vec![process(1, ProbablyDone)]);
        first.other.volumes = vec![volume("data", Unknown), volume("odd", ProbablyDone)];
        let mut second = first.clone();
        second.other.volumes.push(volume("new", Unknown));
        let (script, store) = open(Script::new([first, second]), cx);
        cx.run_until_parked();
        let known = |store: &Store| store.sizes.len();
        // Not the one in use, the one without a folder or the process.
        assert_eq!(lock(&script.measured).len(), 3);
        store.read_with(cx, |store, _| {
            assert_eq!(known(store), 2);
            let frees = &store.prepare(&store.all_done_targets()).unwrap().plans;
            let mut all = Frees::default();
            frees.iter().for_each(|run| all.join(&run.frees));
            assert_eq!(all.disk.worktrees, Size { bytes: 5 << 20, at_least: false });
            assert_eq!(all.disk.volumes, Size { bytes: 0, at_least: true });
        });
        store.update(cx, |store, cx| store.scan(Order::Keep, cx));
        cx.run_until_parked();
        assert_eq!(lock(&script.measured)[3..], [volume_target("new")]);
        store.read_with(cx, |store, _| assert_eq!(known(store), 3));
    }

    #[gpui::test]
    fn slow_questions_leave_the_background_threads_free(cx: &mut TestAppContext) {
        let mut found = one(vec![], vec![]);
        found.other.volumes = vec![volume("data", Unknown)];
        let versions = Mutex::new([Ok("999.0.0".into())].into());
        let (script, store) = open(Script { versions, ..Script::new([found]) }, cx);
        let dispatcher = cx.dispatcher.clone();
        // Runs only what is on GPUI's background threads.
        let run_background = || while dispatcher.tick(true) {};
        run_background();
        assert_eq!(script.scan_count(), 1);
        assert_eq!(lock(&script.versions).len(), 1, "asked for the version");
        cx.run_until_parked();
        assert!(lock(&script.versions).is_empty());
        assert_eq!(lock(&script.measured).len(), 1);

        store.update(cx, |store, cx| {
            store.measured.clear();
            store.measure(cx);
        });
        run_background();
        assert_eq!(lock(&script.measured).len(), 1, "measured");
        cx.run_until_parked();
        assert_eq!(lock(&script.measured).len(), 2);
    }

    #[gpui::test]
    fn shows_the_last_results_until_the_scan_is_done(cx: &mut TestAppContext) {
        let before = one(vec![worktree("a", ProbablyDone), worktree("b", ProbablyDone)], vec![]);
        let after = one(vec![worktree("b", ProbablyDone), worktree("c", ProbablyDone)], vec![]);
        let (script, _store) = open(Script::new([before]), cx);
        cx.run_until_parked();
        let kept = lock(&script.kept).clone();
        let again = |reports: &[Report]| Script {
            kept: Mutex::new(kept.clone()),
            ..Script::new(reports.to_vec())
        };

        let (script, store) = open(again(&[after]), cx);
        store.update(cx, |store, cx| {
            assert!(store.scanning && store.is_stale());
            assert_eq!(names(store), ["a", "b"]);
            assert_eq!(store.sizes.len(), 2);
            store.review(&store.all_done_targets(), cx);
            assert!(store.cleanup.is_none() && store.checking_first(), "a fresh list comes first");
            store.run_cleanup(cx);
        });
        cx.run_until_parked();
        store.read_with(cx, |store, _| {
            assert!(!store.is_stale() && !store.checking_first());
            assert_eq!(names(store), ["b", "c"]);
            let cleanup = store.cleanup.as_ref().unwrap();
            let targets: Vec<_> = cleanup.plans.iter().map(|run| &run.plan.target).collect();
            assert_eq!(targets, [&Target::Worktree(worktree("b", ProbablyDone).path)]);
            assert!(cleanup.skipped.is_empty(), "nothing about what is gone already");
        });
        assert!(lock(&script.ran).is_empty());
        assert_eq!(lock(&script.measured).len(), 2, "sizes from the last time are only shown");

        let (script, store) = open(again(&[marked("error")]), cx);
        store.update(cx, |store, cx| store.review(&store.all_done_targets(), cx));
        cx.run_until_parked();
        store.read_with(cx, |store, _| {
            assert!(store.is_stale() && store.cleanup.is_none() && !store.checking_first());
            assert_eq!(names(store), ["a", "b"]);
        });
        assert_eq!(*lock(&script.kept), kept, "a failed scan replaces nothing");
    }

    #[gpui::test]
    fn offers_a_newer_version_and_waits_for_the_person(cx: &mut TestAppContext) {
        let answers = [Err("Offline".into()), Ok(update::THIS.into()), Ok("999.0.0".into())];
        let versions = Mutex::new(answers.into_iter().collect());
        let (script, store) = open(Script { versions, ..Script::new([one(vec![], vec![])]) }, cx);
        let wait = |time: Duration, cx: &mut TestAppContext| {
            cx.executor().advance_clock(time);
            cx.run_until_parked();
        };
        let left = |script: &Script| lock(&script.versions).len();
        cx.run_until_parked();
        assert_eq!(left(&script), 2);
        wait(LOOK_AGAIN + TICK, cx);
        assert_eq!(left(&script), 1, "asks again soon without an answer");
        wait(LOOK_AGAIN + TICK, cx);
        assert_eq!(left(&script), 1, "and only once a day with one");
        store.read_with(cx, |store, _| assert_eq!(store.update, None));
        wait(LOOK, cx);
        let offered = Update {
            version: "999.0.0".into(),
            command: Some("install".into()),
            running: false,
            error: None,
        };
        store.read_with(cx, |store, _| assert_eq!(store.update.as_ref(), Some(&offered)));
        assert!(lock(&script.updated).is_empty(), "installs nothing by itself");

        store.update(cx, |store, cx| {
            store.install_update(cx);
            store.install_update(cx);
            store.skip_update(cx);
            assert!(store.update.as_ref().unwrap().running);
        });
        cx.run_until_parked();
        assert_eq!(*lock(&script.updated), ["install"]);
        store.update(cx, |store, cx| {
            let failed = Update { error: Some("It is open.".into()), ..offered };
            assert_eq!(store.update, Some(failed));
            store.skip_update(cx);
            store.offer("999.0.0".into(), None, cx);
            assert_eq!(store.update, None, "not twice");
        });
    }

    #[gpui::test]
    fn checks_for_a_version_when_asked_to(cx: &mut TestAppContext) {
        let newer = || Ok("999.0.0".to_owned());
        let answers = [newer(), Ok(update::THIS.into()), Err("Offline".into()), newer()];
        let versions = Mutex::new(answers.into_iter().collect());
        let (script, store) = open(Script { versions, ..Script::new([one(vec![], vec![])]) }, cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| store.skip_update(cx));
        let check = |cx: &mut TestAppContext| {
            store.update(cx, |store, cx| {
                store.show_about(cx);
                assert_eq!(store.check, None, "nothing left from the last time");
                store.check_now(cx);
                store.check_now(cx);
                assert_eq!(store.check, Some(Check::Asking));
            });
            cx.run_until_parked();
            store.read_with(cx, |store, _| store.check.clone())
        };
        assert_eq!(check(cx), Some(Check::Latest));
        assert_eq!(check(cx), Some(Check::Failed("Offline".into())));
        assert_eq!(lock(&script.versions).len(), 1, "one question for each press");
        assert_eq!(check(cx), None);
        store.update(cx, |store, cx| {
            assert!(store.update.is_some(), "also after a no");
            assert!(!store.about, "makes way for the offer");
            store.update.as_mut().unwrap().running = true;
            store.check_now(cx);
            assert_eq!(store.check, None);
        });
    }

    #[gpui::test]
    fn another_appearance_scans_nothing(cx: &mut TestAppContext) {
        let (script, store) = open(Script::new([one(vec![], vec![])]), cx);
        cx.run_until_parked();
        let dark = Settings { appearance: Appearance::Dark, ..stored() };
        store.update(cx, |store, cx| store.save(dark.clone(), cx));
        cx.run_until_parked();
        assert_eq!(store.read_with(cx, |store, _| store.settings.clone()), Some(dark));
        assert_eq!(script.scan_count(), 1);
    }

    #[gpui::test]
    fn asks_nobody_for_a_version_when_that_is_off(cx: &mut TestAppContext) {
        let versions = Mutex::new([Ok("999.0.0".into())].into());
        let script = Script { versions, ..Script::new([one(vec![], vec![])]) };
        let off = Settings { updates: false, ..stored() };
        let (script, store) = open(script.loading([Ok(off.clone())]), cx);
        cx.executor().advance_clock(LOOK * 2);
        cx.run_until_parked();
        assert_eq!(lock(&script.versions).len(), 1);
        store.update(cx, |store, cx| store.save(stored(), cx));
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            assert!(store.update.is_some(), "asks as soon as it is on");
            store.save(off, cx);
            assert!(store.update.is_none());
        });
    }

    #[gpui::test]
    fn scans_with_the_saved_settings(cx: &mut TestAppContext) {
        let saved = Settings { process_age_hours: 6, github: true, ..stored() };
        let script = Script::new([one(vec![worktree("a", Unknown)], vec![])]).loading([Ok(saved)]);
        let (script, store) = open(script, cx);
        store.read_with(cx, |store, _| {
            assert!(store.scanning);
            assert!(store.groups.is_none());
        });
        cx.run_until_parked();
        store.read_with(cx, |store, _| {
            assert!(!store.scanning);
            assert_eq!(names(store), ["a"]);
            assert_eq!(store.listed_at(), crate::fixtures::now());
        });
        let scans = lock(&script.scans);
        assert_eq!(scans.len(), 1);
        assert_eq!(scans[0].roots, [PathBuf::from("/code")]);
        assert_eq!((scans[0].limits.process_age_hours, scans[0].github), (6, true));
    }

    #[gpui::test]
    fn one_more_scan_waits_for_the_running_one(cx: &mut TestAppContext) {
        let before = one(vec![worktree("a", Unknown), worktree("b", Unknown)], vec![]);
        let after = one(vec![worktree("a", Unknown), worktree("b", ProbablyDone)], vec![]);
        let (script, store) = open(Script::new([before, after]), cx);
        store.update(cx, |store, cx| {
            store.scan(Order::Sort, cx);
            store.scan(Order::Keep, cx);
        });
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 2);
        store.read_with(cx, |store, _| assert_eq!(names(store), ["b", "a"], "sorting wins"));
    }

    #[gpui::test]
    fn the_first_window_needs_no_scan_of_its_own(cx: &mut TestAppContext) {
        let before = one(vec![worktree("a", Unknown), worktree("b", Unknown)], vec![]);
        let after = one(vec![worktree("a", Unknown), worktree("b", ProbablyDone)], vec![]);
        let kept = Mutex::new(saved::pack(&before, &Sizes::new(), &[]));
        let (script, store) = open(Script { kept, ..Script::new([after]) }, cx);
        store.update(cx, |store, cx| {
            assert!(store.is_stale());
            store.look_again(cx);
        });
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 1);
        store.read_with(cx, |store, _| {
            assert!(!store.is_stale());
            assert_eq!(names(store), ["b", "a"], "sorted all the same");
        });

        // One that has been running for longer may have missed something.
        store.update(cx, |store, cx| {
            store.scan(Order::Keep, cx);
            store.last_scan = store.last_scan.and_then(|last| last.checked_sub(JUST_STARTED));
            store.look_again(cx);
        });
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 3);
        // Nothing is running.
        store.update(cx, |store, cx| store.look_again(cx));
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 4);
    }

    #[gpui::test]
    fn keeps_rows_in_place(cx: &mut TestAppContext) {
        let before = one(vec![worktree("a", Unknown), worktree("b", Unknown)], vec![]);
        let after = one(vec![worktree("a", Unknown), worktree("b", ProbablyDone)], vec![]);
        let (_, store) = open(Script::new([before, after]), cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| store.scan(Order::Keep, cx));
        cx.run_until_parked();
        store.read_with(cx, |store, _| {
            assert_eq!(names(store), ["a", "b"]);
            assert_eq!(store.counts().probably_done, 1);
        });
    }

    #[gpui::test]
    fn old_results_survive_a_failed_scan(cx: &mut TestAppContext) {
        let good = one(vec![worktree("a", Unknown)], vec![]);
        let reports = [good.clone(), marked("panic"), marked("error"), good];
        let (_, store) = open(Script::new(reports), cx);
        cx.run_until_parked();
        for error in
            [Some("The scan stopped before it finished: git went missing."), Some("No git"), None]
        {
            store.update(cx, |store, cx| store.scan(Order::Keep, cx));
            cx.run_until_parked();
            store.read_with(cx, |store, _| {
                assert_eq!(store.scan_error.as_deref(), error);
                assert_eq!(names(store), ["a"]);
                assert!(!store.scanning);
            });
        }
    }

    #[gpui::test]
    fn narrows_down(cx: &mut TestAppContext) {
        let mut done = worktree("b", ProbablyDone);
        done.agent = Agent::Codex;
        let found = one(vec![worktree("a", Unknown), done], vec![process(7, Unknown)]);
        let gone = report(vec![project("other", vec![worktree("c", Unknown)], vec![])]);
        let (_, store) = open(Script::new([found, gone]), cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            let project = store.choices().projects[0].0.clone();
            store.set_narrow(Narrow { sort: Some(Sort::Worktree), ..Narrow::default() }, cx);
            assert_eq!(names(store), ["b", "a"]);
            assert_eq!(store.counts().all, 2);
            assert_eq!(store.choices().sorts, [(Sort::Worktree, 2), (Sort::Process, 1)]);
            let agents = [(Agent::ClaudeCode, 1), (Agent::Codex, 1), (Agent::Unknown, 0)];
            assert_eq!(store.choices().agents, agents, "with only worktrees");
            let narrow = Narrow { agent: Some(Agent::Codex), project: Some(project), sort: None };
            store.set_narrow(narrow, cx);
            assert_eq!(names(store), ["b"]);
            store.scan(Order::Keep, cx);
        });
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            assert_eq!(store.narrow.project, None, "a project that is gone hides nothing");
            store.show_everything(cx);
            assert!(store.narrow.is_empty());
            assert_eq!(names(store), ["c"]);
        });
    }

    #[gpui::test]
    fn ticks_stay_until_the_row_is_gone(cx: &mut TestAppContext) {
        let before = one(vec![worktree("a", Unknown), worktree("b", ProbablyDone)], vec![]);
        let after = one(vec![worktree("a", Unknown)], vec![]);
        let (_, store) = open(Script::new([before, after]), cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            let ids: Vec<String> = items(&store.visible()).map(|item| item.id.clone()).collect();
            store.select(ids.iter().map(String::as_str), true, cx);
            store.set_filter(Filter::Only(ProbablyDone), cx);
            assert_eq!(store.selection().len(), 2);
            assert_eq!(store.selected_out_of_sight(), 1);
            store.scan(Order::Keep, cx);
        });
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            let left: Vec<_> = store.selection().iter().map(|(_, item)| &item.name).collect();
            assert_eq!(left, ["a"]);
            store.clear_selection(cx);
            assert!(store.selection().is_empty());
        });
    }

    #[gpui::test]
    fn says_what_a_cleanup_freed(cx: &mut TestAppContext) {
        let tree = worktree("a", ProbablyDone);
        let mut inside = process(77, ProbablyDone);
        inside.worktree_path = Some(tree.path.clone());
        inside.ports = vec![port(5173), port(5173)];
        let targets = [
            Target::Worktree(tree.path.clone()),
            Target::Process { pid: 77, started_at: inside.started_at },
        ];
        let (_, store) = open(Script::new([one(vec![tree], vec![inside])]), cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            store.review(&targets, cx);
            assert_eq!(store.cleanup.as_ref().unwrap().freed(), Frees::default());
            store.run_cleanup(cx);
        });
        cx.run_until_parked();
        store.read_with(cx, |store, _| {
            let freed = store.cleanup.as_ref().unwrap().freed();
            let expected = Frees {
                worktrees: 1,
                processes: 1,
                ports: vec![5173],
                memory: 200 << 20,
                disk: Room {
                    worktrees: Size { bytes: 5 << 20, at_least: false },
                    volumes: Size::default(),
                },
                ..Frees::default()
            };
            assert_eq!(freed, expected, "each thing once");
        });
    }

    #[gpui::test]
    fn remembers_what_is_folded_and_scans_nothing(cx: &mut TestAppContext) {
        for disk_full in [false, true] {
            let mut script = Script::new([one(vec![worktree("old", Unknown)], vec![])]);
            script.disk_full = disk_full;
            let (script, store) = open(script, cx);
            cx.run_until_parked();
            store.update(cx, |store, cx| {
                let group = store.visible()[0].clone();
                store.select([group.items[0].id.as_str()], true, cx);
                store.fold(group.key(), true, cx);
                assert!(store.is_folded(&group));
                assert_eq!(store.selected_out_of_sight(), 1);
                assert_eq!(store.selection().len(), 1, "it stays ticked");
                assert_eq!(store.settings_error.is_some(), disk_full);

                store.set_query("old".into(), cx);
                assert!(!store.is_folded(&group), "what was searched for is shown");
                assert_eq!(store.selected_out_of_sight(), 0);
                store.show_everything(cx);
                assert!(store.is_folded(&group));

                store.fold(group.key(), false, cx);
                assert!(!store.is_folded(&group));
                store.fold_all(true, cx);
                assert!(store.is_folded(&group));
                store.fold_all(false, cx);
                assert!(store.settings.as_ref().unwrap().folded.is_empty());
            });
            cx.run_until_parked();
            assert_eq!(script.scan_count(), 1);
        }
    }

    #[gpui::test]
    fn searches_and_filters(cx: &mut TestAppContext) {
        let found = one(vec![worktree("a", Unknown), worktree("b", ProbablyDone)], vec![]);
        let (_, store) = open(Script::new([found]), cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            store.set_filter(Filter::Only(ProbablyDone), cx);
            assert_eq!(names(store), ["b"]);
            assert_eq!(store.counts().all, 2, "the tabs count every status");
            store.set_query("nowhere".into(), cx);
            assert!(store.found.is_empty() && store.visible().is_empty());
            assert_eq!(store.counts(), Counts::default());
            store.show_everything(cx);
            assert_eq!(names(store), ["b", "a"]);
        });
    }

    #[gpui::test]
    fn settings_go_back_when_they_cannot_be_saved(cx: &mut TestAppContext) {
        let (script, store) = open(Script { disk_full: true, ..Script::default() }, cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            store.save(Settings { worktree_idle_hours: 24, ..stored() }, cx);
            store.save(Settings { process_age_hours: 6, ..stored() }, cx);
            assert_eq!(store.settings, Some(stored()));
            assert_eq!(store.settings_error.as_deref(), Some("Disk full"));
        });
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 1);
    }

    #[gpui::test]
    fn asks_again_after_a_damaged_file_and_still_says_so(cx: &mut TestAppContext) {
        let (_, store) = open(Script::default().loading([Err("Damaged".into())]), cx);
        store.read_with(cx, |store, _| {
            assert_eq!(store.settings, Some(stored()));
            assert_eq!(store.settings_error.as_deref(), Some("Damaged"));
        });
    }

    #[gpui::test]
    fn adds_a_folder_even_if_the_settings_could_not_be_read_at_first(cx: &mut TestAppContext) {
        let locked = || Err("Locked".to_owned());
        let script = Script::default().loading([locked(), locked(), locked(), locked()]);
        let (script, store) = open(script, cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            assert_eq!(store.scan_error.as_deref(), Some("Locked"));
            store.add_folder(cx);
        });
        cx.simulate_path_prompt_response(|_| Some(vec!["/more".into()]));
        cx.run_until_parked();
        store.read_with(cx, |store, _| {
            let roots = &store.settings.as_ref().unwrap().roots;
            assert_eq!(roots, &[PathBuf::from("/code"), PathBuf::from("/more")]);
            assert_eq!((&store.scan_error, &store.settings_error), (&None, &None));
        });
        assert_eq!(script.scan_count(), 1);

        // Cancelled, and chosen twice.
        for answer in [None, Some(vec!["/more".into()])] {
            store.update(cx, |store, cx| store.add_folder(cx));
            cx.simulate_path_prompt_response(|_| answer);
            cx.run_until_parked();
        }
        assert_eq!(script.scan_count(), 1);
    }

    fn merged(status: Status) -> Report {
        let pr =
            leftovers::model::PullRequest { merged_at: crate::fixtures::now(), ..pull_request(12) };
        let inside = |pid| Process {
            worktree_path: Some(worktree("a", status).path),
            ..process(pid, ProbablyDone)
        };
        one(
            vec![Worktree { merged_pr: Some(pr), ..worktree("a", status) }],
            vec![inside(1), inside(2)],
        )
    }

    #[gpui::test]
    fn looks_again_in_the_tray_and_tells_about_a_merge_once(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_app_identity("test", "Leftovers"));
        let github = Settings { github: true, ..stored() };
        let reports = [one(vec![worktree("a", Unknown)], vec![]), merged(ProbablyDone)];
        let (script, _store) = open(Script::new(reports).loading([Ok(github)]), cx);
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(14 * 60));
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 1);
        for (minutes, scans) in [(2, 2), (15, 3)] {
            cx.executor().advance_clock(Duration::from_secs(minutes * 60));
            cx.run_until_parked();
            assert_eq!(script.scan_count(), scans);
        }
        let shown = cx.shown_system_notifications();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title, "Pull request #12 was merged");
        assert_eq!(shown[0].body, "It left 1 worktree and 2 processes behind.");
        assert!(lock(&script.ran).is_empty(), "nothing is cleaned up by itself");
    }

    #[gpui::test]
    fn an_early_list_says_nothing_about_merges(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_app_identity("test", "Leftovers"));
        let before = one(vec![worktree("a", Unknown)], vec![]);
        let done = merged(ProbablyDone);
        // What the first scan shows early, what it ends with, and how many
        // notifications there are after the next one, which finds it merged.
        for (early, complete, expected) in [(&done, &before, 1), (&before, &done, 0)] {
            let already = cx.shown_system_notifications().len();
            let script = Script {
                early: late(early.clone()),
                ..Script::new([complete.clone(), done.clone()])
            };
            let github = Settings { github: true, ..stored() };
            let (script, _store) = open(script.loading([Ok(github)]), cx);
            cx.run_until_parked();
            assert!(lock(&script.early).is_empty());
            assert_eq!(cx.shown_system_notifications().len(), already);
            cx.executor().advance_clock(Duration::from_secs(16 * 60));
            cx.run_until_parked();
            assert_eq!(script.scan_count(), 2);
            assert_eq!(cx.shown_system_notifications().len(), already + expected);
        }
    }

    #[gpui::test]
    fn does_not_look_again_without_github_or_with_a_window(cx: &mut TestAppContext) {
        let (script, store) = open(Script::default(), cx);
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(3600));
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 1);
        store.update(cx, |store, cx| store.save(Settings { github: true, ..stored() }, cx));
        cx.run_until_parked();
        cx.add_empty_window();
        cx.executor().advance_clock(Duration::from_secs(3600));
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 2);
    }

    /// Worktree "a" with an abandoned process 1, a live one 77 that its plan
    /// stops, a live one 78 that it does not, and a container.
    fn messy() -> Report {
        let path = worktree("a", ProbablyDone).path;
        let inside =
            |pid, status| Process { worktree_path: Some(path.clone()), ..process(pid, status) };
        let mut report = one(
            vec![worktree("a", ProbablyDone), worktree("dirty", Unknown)],
            vec![
                inside(1, ProbablyDone),
                inside(77, InUse),
                inside(78, Unknown),
                process(2, ProbablyDone),
            ],
        );
        report.projects[0].docker.containers = vec![
            Container { worktree_path: Some(path), ..container("inside", ProbablyDone) },
            container("fails", ProbablyDone),
            container("panics", ProbablyDone),
        ];
        report.projects[0].docker.volumes = vec![volume("data", ProbablyDone)];
        report
    }

    fn targets(store: &Store) -> Vec<Target> {
        store.cleanup.iter().flat_map(|c| &c.plans).map(|run| run.plan.target.clone()).collect()
    }

    #[gpui::test]
    fn reviews_each_thing_once(cx: &mut TestAppContext) {
        let (script, store) = open(Script::new([messy()]), cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            let visible = store.visible();
            let all: Vec<Target> = items(&visible).map(|item| item.target.clone()).collect();
            store.review(&[all.clone(), all].concat(), cx);

            let process = |pid| {
                let started_at = process(pid, Unknown).started_at;
                Target::Process { pid, started_at }
            };
            assert_eq!(
                targets(store),
                [
                    process(2),
                    process(78),
                    Target::Container("fails-full-id".into()),
                    Target::Container("panics-full-id".into()),
                    Target::Worktree(worktree("a", InUse).path),
                    Target::Volume("data".into()),
                ]
            );
            let cleanup = store.cleanup.as_ref().unwrap();
            assert_eq!(
                cleanup.skipped,
                [("dirty".to_owned(), "It has uncommitted files.".to_owned())]
            );

            let dirty = items(&visible).find(|item| item.name == "dirty").unwrap();
            assert!(!store.cleanable(dirty));
            assert_eq!(store.all_done_targets().len(), 7);

            store.review(&[], cx);
            assert!(store.cleanup.is_none());
        });
        assert!(lock(&script.ran).is_empty(), "reviewing runs nothing");
    }

    #[gpui::test]
    fn what_is_cleaned_up_leaves_before_the_next_scan(cx: &mut TestAppContext) {
        // The second scan began before the cleanup and still saw everything.
        // The one after the cleanup fails.
        let (script, store) = open(Script::new([messy(), messy(), marked("error")]), cx);
        cx.run_until_parked();
        let kept = ["dirty", "fails", "panics"];
        store.update(cx, |store, cx| {
            let targets = store.all_done_targets();
            store.select(items(&store.visible()).map(|item| item.id.as_str()), true, cx);
            store.scan(Order::Keep, cx);
            store.review(&targets, cx);
            store.run_cleanup(cx);
        });
        while store.read_with(cx, |store, _| store.busy_cleaning()) {
            assert!(cx.executor().tick());
        }
        store.read_with(cx, |store, _| {
            let names = names(store);
            assert!(kept.iter().all(|kept| names.iter().any(|name| name == kept)), "{names:?}");
            assert!(!names.iter().any(|name| ["a", "inside", "data"].contains(&&**name)));
            assert_eq!(store.selected.len(), names.len(), "only what is left stays ticked");
            assert_eq!(store.all_done_targets().len(), 2);
        });
        cx.run_until_parked();
        assert_eq!(script.scan_count(), 3);

        // Nor does it come back at the next start, until a scan finds it there.
        let next = Script::new([messy()]);
        *lock(&next.kept) = lock(&script.kept).clone();
        let (_, next) = open(next, cx);
        let gone = |store: &Store| !names(store).iter().any(|name| name == "a");
        assert!(next.read_with(cx, |store, _| store.is_stale() && gone(store)));
        cx.run_until_parked();
        assert!(!next.read_with(cx, |store, _| gone(store)));
    }

    #[gpui::test]
    fn runs_every_plan_even_if_one_fails(cx: &mut TestAppContext) {
        let (script, store) = open(Script::new([messy()]), cx);
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            store.review(&store.all_done_targets(), cx);
            store.run_cleanup(cx);
            assert!(store.busy_cleaning());
            // None of these may disturb it.
            store.run_cleanup(cx);
            store.close_cleanup(cx);
            store.review(&[], cx);
            assert!(store.busy_cleaning());
        });
        cx.run_until_parked();
        store.update(cx, |store, cx| {
            assert!(!store.busy_cleaning());
            let runs = &store.cleanup.as_ref().unwrap().plans;
            let results: Vec<_> = runs.iter().map(|run| (run.done, run.result.clone())).collect();
            assert_eq!(
                results,
                [
                    (1, Some(Ok(()))),
                    (1, Some(Err("It is back.".into()))),
                    (1, Some(Err("Something went wrong: oh no.".into()))),
                    (2, Some(Ok(()))),
                    (2, Some(Ok(()))),
                ]
            );
            assert!(store.cleanup.as_ref().unwrap().current.is_empty());
            // The two containers go at the same time, so either can be first.
            let (mut ran, wanted) = (lock(&script.ran).clone(), targets(store));
            if ran[1] == wanted[2] {
                ran.swap(1, 2);
            }
            assert_eq!(ran, wanted);
            assert_eq!(script.scan_count(), 2, "looks again afterwards");

            // Running needs a fresh look at the commands.
            store.run_cleanup(cx);
            assert!(!store.busy_cleaning());
            store.close_cleanup(cx);
            assert!(store.cleanup.is_none());
        });
    }

    #[test]
    fn this_machine_does_what_it_is_asked() {
        let dir = tempfile::tempdir().unwrap();
        let file = SettingsFile::in_folder(dir.path().join("config"));
        let machine = ThisMachine { settings: Ok(file), saved: None };
        let saved = Settings { github: true, ..Settings::default() };
        assert_eq!(machine.save_settings(saved.clone()), Ok(saved.clone()));
        assert_eq!(machine.load_settings(), Ok(saved.clone()));

        std::fs::write(dir.path().join("file"), "x").unwrap();
        let folder = Target::Worktree(dir.path().into());
        let found = Mutex::new(Vec::new());
        machine.measure(std::slice::from_ref(&folder), &AtomicBool::new(false), &|some| {
            found.lock().unwrap().extend(some);
        });
        assert_eq!(found.into_inner().unwrap()[0].0, folder);

        // A plan that was made up has nothing behind it.
        let step = Step { program: "leftovers-no-such-program".into(), args: Vec::new() };
        let plan = Plan::example(folder, "Example".into(), vec![step], None);
        assert!(machine.run(&plan, &mut |_| panic!("nothing may run")).is_err());

        // Nowhere to keep it, which only makes the next start slower.
        machine.keep_results(b"x");
        assert!(machine.last_results().is_none());
        assert_eq!(machine.update_command(), None, "a test is not an installed app");

        let homeless =
            ThisMachine { settings: Err("There is no home folder.".into()), saved: None };
        assert!(homeless.load_settings().is_err() && homeless.save_settings(saved).is_err());
    }

    #[test]
    fn room_inside_docker_is_told_apart() {
        let size = |bytes| Size { bytes, at_least: false };
        let room = Room { worktrees: size(5 << 20), volumes: size(3 << 20) };
        assert_eq!(room.parts(false), [(size(8 << 20), "of disk space")]);
        let apart = [(size(5 << 20), "of disk space"), (size(3 << 20), "inside Docker")];
        assert_eq!(room.parts(true), apart);
        let little = Room { worktrees: size(1000), volumes: size(0) };
        assert!(little.parts(true).is_empty());
    }
}
