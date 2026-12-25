//! From a scan report to the rows on screen: one flat list of items per
//! project, sorted, filtered and searched.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use leftovers::{
    cleanup::Target,
    model::{Agent, Container, Docker, Process, Project, Report, Status, Volume, Worktree},
};

use crate::format::plural;

#[derive(Debug, Clone)]
pub struct Group {
    /// `None` for Docker items that lead to no known project.
    pub path: Option<PathBuf>,
    pub name: String,
    pub items: Vec<Item>,
}

impl Group {
    /// What it is remembered by.
    pub fn key(&self) -> String {
        self.path.as_ref().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default()
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    /// Stable between scans, so a row keeps its place and stays open.
    pub id: String,
    pub name: String,
    pub status: Status,
    pub reason: String,
    pub agent: Agent,
    /// Last change for a worktree, start time for a process, last start or stop
    /// for a container, creation for a volume.
    pub at: Option<i64>,
    /// `None` for volumes, and for containers that name no folder.
    pub path: Option<PathBuf>,
    pub ports: Vec<u16>,
    /// What to hand to `leftovers::cleanup::plan`.
    pub target: Target,
    pub kind: Kind,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Worktree(Worktree),
    Process {
        process: Process,
        /// Name of the linked worktree it runs in, if any.
        inside: Option<String>,
    },
    Container(Container),
    Volume(Volume),
}

impl Kind {
    pub fn sort(&self) -> Sort {
        match self {
            Self::Worktree(_) => Sort::Worktree,
            Self::Process { .. } => Sort::Process,
            Self::Container(_) => Sort::Container,
            Self::Volume(_) => Sort::Volume,
        }
    }
}

/// What kind of thing it is, without the thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sort {
    Worktree,
    Process,
    Container,
    Volume,
}

impl Sort {
    pub const ALL: [Self; 4] = [Self::Worktree, Self::Process, Self::Container, Self::Volume];

    pub fn one(self) -> &'static str {
        match self {
            Self::Worktree => "worktree",
            Self::Process => "process",
            Self::Container => "container",
            Self::Volume => "volume",
        }
    }

    pub fn many(self) -> &'static str {
        match self {
            Self::Worktree => "worktrees",
            Self::Process => "processes",
            Self::Container => "containers",
            Self::Volume => "volumes",
        }
    }
}

/// "2 worktrees" and "1 process", without those there are none of.
pub fn counted(counts: impl IntoIterator<Item = (usize, Sort)>) -> Vec<String> {
    let some = counts.into_iter().filter(|(count, _)| *count > 0);
    some.map(|(count, sort)| plural(count, sort.one(), sort.many())).collect()
}

/// What to show, besides the status and the search. `None` shows every one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Narrow {
    pub sort: Option<Sort>,
    pub agent: Option<Agent>,
    /// A group's path. `Some(None)` is Docker without a known project.
    pub project: Option<Option<PathBuf>>,
}

impl Narrow {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn keeps(&self, item: &Item, group: &Group) -> bool {
        self.sort.is_none_or(|sort| item.kind.sort() == sort)
            && self.agent.is_none_or(|agent| item.agent == agent)
            && self.project.as_ref().is_none_or(|project| group.path == *project)
    }
}

/// What there is to choose from in `Narrow`, and how many items each choice
/// would show with the search and the other two choices as they are.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Choices {
    pub sorts: Vec<(Sort, usize)>,
    pub agents: Vec<(Agent, usize)>,
    /// Path, name and count, in the order of the list.
    pub projects: Vec<(Option<PathBuf>, String, usize)>,
}

/// `all` decides which choices there are, `found` how many each one shows.
/// Goes through each of them once, however many projects there are.
pub fn choices(all: &[Group], found: &[Group], narrow: &Narrow) -> Choices {
    let (mut sorts, mut agents, mut projects) = (HashMap::new(), HashMap::new(), HashMap::new());
    for item in all.iter().flat_map(|group| &group.items) {
        sorts.insert(item.kind.sort(), 0);
        agents.insert(item.agent, 0);
    }
    let any_sort = Narrow { sort: None, ..narrow.clone() };
    let any_agent = Narrow { agent: None, ..narrow.clone() };
    let any_project = Narrow { project: None, ..narrow.clone() };
    for group in found {
        let mut here = 0;
        for item in &group.items {
            if any_sort.keeps(item, group) {
                sorts.entry(item.kind.sort()).and_modify(|count| *count += 1);
            }
            if any_agent.keeps(item, group) {
                agents.entry(item.agent).and_modify(|count| *count += 1);
            }
            here += usize::from(any_project.keeps(item, group));
        }
        *projects.entry(&group.path).or_default() += here;
    }
    Choices {
        sorts: Sort::ALL.into_iter().filter_map(|sort| Some((sort, *sorts.get(&sort)?))).collect(),
        agents: [Agent::ClaudeCode, Agent::Codex, Agent::Cursor, Agent::Unknown]
            .into_iter()
            .filter_map(|agent| Some((agent, *agents.get(&agent)?)))
            .collect(),
        projects: all
            .iter()
            .map(|group| {
                let count = projects.get(&group.path).copied().unwrap_or(0);
                (group.path.clone(), group.name.clone(), count)
            })
            .collect(),
    }
}

pub fn narrow_down(groups: &[Group], narrow: &Narrow) -> Vec<Group> {
    keep_matching(groups, |item, group| narrow.keeps(item, group))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    Only(Status),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub all: usize,
    pub probably_done: usize,
    pub unknown: usize,
    pub in_use: usize,
}

pub fn status_label(status: Status) -> &'static str {
    match status {
        Status::ProbablyDone => "Probably done",
        Status::Unknown => "Unknown",
        Status::InUse => "In use",
    }
}

/// Empty when no agent is known.
pub fn agent_label(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Cursor => "Cursor",
        Agent::Unknown => "",
    }
}

const OTHER_DOCKER: &str = "Docker, no known project";

/// The branch, or the folder's name when HEAD is detached.
pub fn worktree_title(worktree: &Worktree) -> &str {
    worktree.branch.as_deref().unwrap_or(&worktree.name)
}

/// Projects with the most probably-done items first; the same inside each
/// project, oldest first. Docker items without a project always come last.
pub fn group_report(report: &Report) -> Vec<Group> {
    let mut groups: Vec<Group> = report
        .projects
        .iter()
        .map(|project| group(Some(project.path.clone()), &project.name, project_items(project)))
        .collect();
    groups.sort_by_cached_key(|group| {
        let counts = count_by_status(std::slice::from_ref(group));
        (
            Reverse(counts.probably_done),
            Reverse(counts.unknown),
            group.name.to_lowercase(),
            group.path.clone(),
        )
    });
    groups.push(group(None, OTHER_DOCKER, docker_items(&report.other).collect()));
    groups.retain(|group| !group.items.is_empty());
    groups
}

fn group(path: Option<PathBuf>, name: &str, mut items: Vec<Item>) -> Group {
    items.sort_by_cached_key(|item| {
        (
            status_rank(item.status),
            item.kind.sort(),
            item.at.unwrap_or(i64::MAX),
            item.name.to_lowercase(),
            item.id.clone(),
        )
    });
    Group { path, name: name.to_owned(), items }
}

fn status_rank(status: Status) -> u8 {
    match status {
        Status::ProbablyDone => 0,
        Status::Unknown => 1,
        Status::InUse => 2,
    }
}

fn project_items(project: &Project) -> Vec<Item> {
    let titles: HashMap<&Path, &str> = project
        .worktrees
        .iter()
        .map(|worktree| (worktree.path.as_path(), worktree_title(worktree)))
        .collect();
    let inside = |process: &Process| {
        let path = process.worktree_path.as_deref()?;
        titles.get(path).map(|title| (*title).to_owned())
    };
    let worktrees = project.worktrees.iter().map(worktree_item);
    let processes = project.processes.iter().map(|process| process_item(process, inside(process)));
    worktrees.chain(processes).chain(docker_items(&project.docker)).collect()
}

fn docker_items(docker: &Docker) -> impl Iterator<Item = Item> {
    docker.containers.iter().map(container_item).chain(docker.volumes.iter().map(volume_item))
}

fn worktree_item(worktree: &Worktree) -> Item {
    Item {
        id: format!("worktree:{}", worktree.path.display()),
        name: worktree_title(worktree).to_owned(),
        status: worktree.status,
        reason: worktree.reason.clone(),
        agent: worktree.agent,
        at: worktree.last_activity_at,
        path: Some(worktree.path.clone()),
        ports: Vec::new(),
        target: Target::Worktree(worktree.path.clone()),
        kind: Kind::Worktree(worktree.clone()),
    }
}

fn process_item(process: &Process, inside: Option<String>) -> Item {
    let started = process.started_at.map(|at| at.to_string()).unwrap_or_default();
    Item {
        id: format!("process:{}:{started}", process.pid),
        name: process.name.clone(),
        status: process.status,
        reason: process.reason.clone(),
        agent: process.agent,
        at: process.started_at,
        path: Some(process.cwd.clone()),
        ports: process.ports.iter().map(|port| port.port).collect(),
        target: Target::Process { pid: process.pid, started_at: process.started_at },
        kind: Kind::Process { process: process.clone(), inside },
    }
}

fn container_item(container: &Container) -> Item {
    Item {
        id: format!("container:{}", container.id),
        name: container.name.clone(),
        status: container.status,
        reason: container.reason.clone(),
        agent: container.agent,
        at: container.changed_at.or(container.created_at),
        path: container.folder.clone(),
        ports: container.ports.clone(),
        target: Target::Container(container.id.clone()),
        kind: Kind::Container(container.clone()),
    }
}

fn volume_item(volume: &Volume) -> Item {
    Item {
        id: format!("volume:{}", volume.name),
        name: volume_title(volume),
        status: volume.status,
        reason: volume.reason.clone(),
        agent: volume.agent,
        at: volume.created_at,
        path: None,
        ports: Vec::new(),
        target: Target::Volume(volume.name.clone()),
        kind: Kind::Volume(volume.clone()),
    }
}

/// Docker names an anonymous volume with 64 random characters. The first 12
/// are enough to tell them apart, as in Docker's own lists.
fn volume_title(volume: &Volume) -> String {
    if volume.anonymous { volume.name.chars().take(12).collect() } else { volume.name.clone() }
}

/// Lays fresh results over the ones on screen: what was there keeps its order,
/// and anything new slots in after the neighbour it would normally follow.
pub fn keep_places(fresh: Vec<Group>, previous: &[Group]) -> Vec<Group> {
    let before: HashMap<_, _> = previous.iter().map(|group| (&group.path, group)).collect();
    let mut groups = keep_order(fresh, previous, |group| group.path.clone());
    for group in &mut groups {
        if let Some(before) = before.get(&group.path) {
            let items = std::mem::take(&mut group.items);
            group.items = keep_order(items, &before.items, |item| item.id.clone());
        }
    }
    // Stable, so this only moves the items without a project to the end.
    groups.sort_by_key(|group| group.path.is_none());
    groups
}

fn keep_order<T, K: Clone + Eq + std::hash::Hash>(
    fresh: Vec<T>,
    previous: &[T],
    key: impl Fn(&T) -> K,
) -> Vec<T> {
    let keys: Vec<K> = fresh.iter().map(&key).collect();
    let mut by_key: HashMap<K, T> = keys.iter().cloned().zip(fresh).collect();
    let mut order: Vec<K> = previous.iter().map(&key).filter(|k| by_key.contains_key(k)).collect();
    let mut placed: HashSet<K> = order.iter().cloned().collect();
    let mut last: Option<&K> = None;
    for k in &keys {
        if placed.insert(k.clone()) {
            let after = last.and_then(|last| order.iter().position(|other| other == last));
            order.insert(after.map_or(0, |index| index + 1), k.clone());
        }
        last = Some(k);
    }
    order.iter().filter_map(|k| by_key.remove(k)).collect()
}

/// One lowercase line for each thing a search can find the item by.
fn search_text(item: &Item, group: &Group) -> String {
    let mut lines: Vec<String> = vec![
        item.name.clone(),
        item.reason.clone(),
        agent_label(item.agent).into(),
        group.name.clone(),
        status_label(item.status).into(),
    ];
    lines.extend([&item.path, &group.path].into_iter().flatten().map(|p| p.display().to_string()));
    lines.extend(item.ports.iter().map(|port| format!(":{port}")));
    match &item.kind {
        Kind::Worktree(worktree) => {
            lines.push(worktree.name.clone());
            lines.extend(worktree.head.clone());
            lines.extend(worktree.lock_reason.clone());
            if let Some(pr) = &worktree.merged_pr {
                lines.push(format!("#{}", pr.number));
                lines.push(pr.title.clone());
            }
        }
        Kind::Process { process, inside } => {
            lines.push(process.command.clone());
            lines.push(process.pid.to_string());
            lines.extend(process.started_by.clone());
            lines.extend(inside.clone());
        }
        Kind::Container(container) => {
            lines.push(container.id.clone());
            lines.push(container.image.clone());
            lines.extend(container.compose_project.clone());
            lines.extend(container.volumes.iter().cloned());
        }
        Kind::Volume(volume) => {
            lines.push(volume.name.clone());
            lines.extend(volume.compose_project.clone());
            lines.extend(volume.used_by.iter().cloned());
        }
    }
    lines.join("\n").to_lowercase()
}

/// Every word has to appear somewhere in the item.
pub fn search(groups: &[Group], query: &str) -> Vec<Group> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return groups.to_vec();
    }
    keep_matching(groups, |item, group| {
        let text = search_text(item, group);
        words.iter().all(|word| text.contains(word))
    })
}

pub fn filter_by_status(groups: &[Group], status: Status) -> Vec<Group> {
    keep_matching(groups, |item, _| item.status == status)
}

fn keep_matching(groups: &[Group], test: impl Fn(&Item, &Group) -> bool) -> Vec<Group> {
    groups
        .iter()
        .map(|group| Group {
            path: group.path.clone(),
            name: group.name.clone(),
            items: group.items.iter().filter(|item| test(item, group)).cloned().collect(),
        })
        .filter(|group| !group.items.is_empty())
        .collect()
}

pub fn count_by_status(groups: &[Group]) -> Counts {
    let mut counts = Counts::default();
    for item in groups.iter().flat_map(|group| &group.items) {
        counts.all += 1;
        match item.status {
            Status::ProbablyDone => counts.probably_done += 1,
            Status::Unknown => counts.unknown += 1,
            Status::InUse => counts.in_use += 1,
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use Status::{InUse, ProbablyDone, Unknown};

    use super::*;
    use crate::fixtures::*;
    use leftovers::model::Port;

    fn names(groups: &[Group]) -> Vec<Vec<&str>> {
        groups
            .iter()
            .map(|group| {
                let items = group.items.iter().map(|item| item.name.as_str());
                std::iter::once(group.name.as_str()).chain(items).collect()
            })
            .collect()
    }

    fn sample() -> Report {
        let done =
            |name, last_activity_at| Worktree { last_activity_at, ..worktree(name, ProbablyDone) };
        let next = Process {
            name: "next dev".into(),
            worktree_path: Some(worktree("live", InUse).path),
            ports: vec![Port { pid: 7002, ..port(3000) }],
            ..process(7001, ProbablyDone)
        };
        report(vec![
            project("quiet", vec![worktree("a", InUse)], vec![]),
            project("empty", vec![], vec![]),
            project(
                "busy",
                vec![
                    worktree("live", InUse),
                    done("newer", Some(now() - 5 * DAY)),
                    done("older", Some(now() - 9 * DAY)),
                    done("undated", None),
                    worktree("murky", Unknown),
                ],
                vec![next],
            ),
            project("murky-only", vec![worktree("z", Unknown)], vec![]),
        ])
    }

    fn with_docker() -> Report {
        let mut report = sample();
        let anonymous =
            Volume { anonymous: true, ..volume(&"0123456789abcdef".repeat(4), ProbablyDone) };
        report.projects[2].docker = Docker {
            containers: vec![
                container("busy-db", ProbablyDone),
                Container { ports: vec![5432], ..container("busy-cache", InUse) },
            ],
            volumes: vec![anonymous, volume("busy_data", Unknown)],
        };
        report.other.containers = vec![container("stray", ProbablyDone)];
        report
    }

    #[test]
    fn probably_done_comes_first_then_oldest_and_empty_projects_are_dropped() {
        assert_eq!(
            names(&group_report(&sample())),
            [
                vec!["busy", "older", "newer", "undated", "next dev", "murky", "live"],
                vec!["murky-only", "z"],
                vec!["quiet", "a"],
            ]
        );
    }

    #[test]
    fn docker_follows_processes_and_strays_come_last() {
        let groups = group_report(&with_docker());
        assert_eq!(
            names(&groups)[0],
            [
                "busy",
                "older",
                "newer",
                "undated",
                "next dev",
                "busy-db",
                "0123456789ab",
                "murky",
                "busy_data",
                "live",
                "busy-cache",
            ]
        );
        let last = groups.last().unwrap();
        assert_eq!((last.path.as_ref(), last.name.as_str()), (None, "Docker, no known project"));
        assert_eq!(last.items[0].id, "container:stray-full-id");
        assert_eq!(last.items[0].target, Target::Container("stray-full-id".into()));
    }

    #[test]
    fn a_detached_worktree_is_named_after_its_folder() {
        let detached = Worktree { branch: None, ..worktree("wt-3", Unknown) };
        let groups = group_report(&report(vec![project("p", vec![detached], vec![])]));
        assert_eq!(groups[0].items[0].name, "wt-3");
    }

    #[test]
    fn a_process_knows_its_worktree() {
        let groups = group_report(&sample());
        let inside = groups[0].items.iter().find_map(|item| match &item.kind {
            Kind::Process { inside, .. } => inside.as_deref(),
            _ => None,
        });
        assert_eq!(inside, Some("live"));
    }

    #[test]
    fn a_row_whose_status_changed_does_not_move() {
        let before = group_report(&sample());
        let mut next = sample();
        next.projects[2].worktrees[0].status = ProbablyDone;
        next.projects[0].worktrees[0].status = ProbablyDone;
        let kept = keep_places(group_report(&next), &before);
        assert_eq!(names(&kept), names(&before));
        assert_eq!(kept[2].items[0].status, ProbablyDone);
    }

    #[test]
    fn new_rows_slot_in_and_gone_ones_go() {
        let before = group_report(&sample());
        let mut next = sample();
        next.projects[2].worktrees[1] =
            Worktree { last_activity_at: Some(now() - DAY), ..worktree("murky-2", Unknown) };
        assert_eq!(
            names(&keep_places(group_report(&next), &before))[0],
            ["busy", "older", "undated", "next dev", "murky", "murky-2", "live"]
        );
    }

    #[test]
    fn strays_stay_last_after_a_rescan() {
        let mut before = group_report(&sample());
        before.reverse();
        let kept = keep_places(group_report(&with_docker()), &before);
        let order: Vec<&str> = kept.iter().map(|group| group.name.as_str()).collect();
        assert_eq!(order, ["quiet", "murky-only", "busy", OTHER_DOCKER]);
    }

    #[test]
    fn finds_every_word() {
        let mut report = with_docker();
        report.projects[2].worktrees[2].merged_pr = Some(pull_request(12));
        let groups = group_report(&report);
        for (query, expected) in [
            ("OLDER", &["older"][..]),
            (":3000", &["next dev"]),
            ("7001", &["next dev"]),
            ("next live", &["next dev"]),
            ("quiet claude", &["a"]),
            (":5432", &["busy-cache"]),
            ("postgres stray", &["stray"]),
            ("shop-stack :5432", &["busy-cache"]),
            ("#12", &["older"]),
            ("cart totals", &["older"]),
            ("cdef0123", &["0123456789ab"]),
            ("nowhere", &[]),
        ] {
            let found = search(&groups, query);
            let found: Vec<&str> = found
                .iter()
                .flat_map(|group| group.items.iter().map(|item| item.name.as_str()))
                .collect();
            assert_eq!(found, expected, "{query}");
        }
        assert_eq!(names(&search(&groups, "  ")), names(&groups));
    }

    #[test]
    fn counts_and_filters_by_status() {
        let groups = group_report(&sample());
        assert_eq!(
            count_by_status(&groups),
            Counts { all: 8, probably_done: 4, unknown: 2, in_use: 2 }
        );
        assert_eq!(names(&filter_by_status(&groups, InUse)), [["busy", "live"], ["quiet", "a"]]);
    }

    /// What `choices` has to give, with a pass over the list for every choice.
    fn slow_choices(all: &[Group], found: &[Group], narrow: &Narrow) -> Choices {
        let count = |narrow: Narrow| {
            let kept =
                |group: &Group| group.items.iter().filter(|i| narrow.keeps(i, group)).count();
            found.iter().map(kept).sum()
        };
        let exists = |test: &dyn Fn(&Item) -> bool| all.iter().any(|g| g.items.iter().any(test));
        let mut choices = Choices::default();
        for sort in Sort::ALL {
            if exists(&|item| item.kind.sort() == sort) {
                let count = count(Narrow { sort: Some(sort), ..narrow.clone() });
                choices.sorts.push((sort, count));
            }
        }
        for agent in AGENTS {
            if exists(&|item| item.agent == agent) {
                let count = count(Narrow { agent: Some(agent), ..narrow.clone() });
                choices.agents.push((agent, count));
            }
        }
        for group in all {
            let count = count(Narrow { project: Some(group.path.clone()), ..narrow.clone() });
            choices.projects.push((group.path.clone(), group.name.clone(), count));
        }
        choices
    }

    const AGENTS: [Agent; 4] = [Agent::ClaudeCode, Agent::Codex, Agent::Cursor, Agent::Unknown];

    /// A made-up list, the same one every time for the same seed.
    fn made_up(mut seed: u64) -> Vec<Group> {
        let (sorts, agents) = (1 + seed % 4, 1 + seed / 4 % 4);
        let mut pick = |below: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % below
        };
        let mut projects = Vec::new();
        for at in 0..pick(9) {
            let mut project = project(&format!("p{at}"), vec![], vec![]);
            for n in 0..pick(12) {
                let status = [ProbablyDone, Unknown, InUse][pick(3) as usize];
                let agent = AGENTS[pick(agents) as usize];
                let name = &format!("{at}-{n}");
                let docker = &mut project.docker;
                match pick(sorts) {
                    0 => project.worktrees.push(Worktree { agent, ..worktree(name, status) }),
                    1 => project.processes.push(Process { agent, ..process(n as u32, status) }),
                    2 => docker.containers.push(Container { agent, ..container(name, status) }),
                    _ => docker.volumes.push(Volume { agent, ..volume(name, status) }),
                }
            }
            projects.push(project);
        }
        let other = projects.pop().map(|project| project.docker).unwrap_or_default();
        group_report(&Report { other, ..report(projects) })
    }

    #[test]
    fn choices_are_the_same_as_counted_one_by_one() {
        for seed in 0..48 {
            let all = made_up(seed);
            let mut projects = vec![None, Some(None), Some(Some("/not/there".into()))];
            projects.extend(all.iter().map(|group| Some(group.path.clone())));
            for query in ["", "1", "p2", "claude", "postgres", "in use", "nowhere"] {
                let found = search(&all, query);
                for sort in Sort::ALL.map(Some).into_iter().chain([None]) {
                    for agent in AGENTS.map(Some).into_iter().chain([None]) {
                        for project in &projects {
                            let narrow = Narrow { sort, agent, project: project.clone() };
                            assert_eq!(
                                choices(&all, &found, &narrow),
                                slow_choices(&all, &found, &narrow),
                                "list {seed}, {query:?}, {narrow:?}"
                            );
                        }
                    }
                }
            }
        }
    }
}
