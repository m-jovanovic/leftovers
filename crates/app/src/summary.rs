//! The sentence at the top of the window: what can go, and is it safe?

use std::collections::HashSet;

use leftovers::model::{Container, Process, Status, Volume, Worktree};

use crate::{
    format::{amount, bytes, join_words, plural},
    items::{Group, Kind, Sort, count_by_status},
    store::{Room, Sizes},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// The headline up to the words "probably done", which are set as a label.
    pub lead: String,
    /// What there is to see under it: what clearing them gives back, then what
    /// they are.
    pub shown: Vec<String>,
    /// All that is known, one sentence for each kind of thing.
    pub detail: Vec<String>,
}

pub fn summarise(groups: &[Group], sizes: &Sizes) -> Summary {
    let counts = count_by_status(groups);
    if counts.probably_done == 0 {
        let detail: Vec<_> = describe_rest(counts.in_use, counts.unknown).into_iter().collect();
        return Summary { lead: "Nothing is".into(), shown: detail.clone(), detail };
    }

    let mut worktrees = Vec::new();
    let mut processes = Vec::new();
    let mut containers = Vec::new();
    let mut volumes = Vec::new();
    let mut room = Room::default();
    for item in groups.iter().flat_map(|group| &group.items) {
        if item.status == Status::ProbablyDone {
            room.add(item, sizes);
            match &item.kind {
                Kind::Worktree(worktree) => worktrees.push(worktree),
                Kind::Process { process, .. } => processes.push(process),
                Kind::Container(container) => containers.push(container),
                Kind::Volume(volume) => volumes.push(volume),
            }
        }
    }
    let detail: Vec<String> = [
        describe_worktrees(&worktrees),
        describe_processes(&processes),
        describe_containers(&containers),
        describe_volumes(&volumes),
    ]
    .into_iter()
    .flatten()
    .collect();
    let kinds: Vec<String> = [
        (worktrees.len(), Sort::Worktree),
        (processes.len(), Sort::Process),
        (containers.len(), Sort::Container),
        (volumes.len(), Sort::Volume),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, sort)| plural(count, sort.one(), sort.many()))
    .collect();
    let shown = match describe_gain(counts.probably_done, room, &processes, &containers) {
        Some(gain) => vec![gain, format!("{}.", join_words(&kinds))],
        // Then what they are is all there is to say.
        None if detail.len() == 1 => detail.clone(),
        None => vec![format!("{}.", join_words(&kinds))],
    };
    Summary {
        lead: match counts.probably_done {
            1 => "1 leftover is".into(),
            many => format!("{many} leftovers are"),
        },
        shown,
        detail,
    }
}

/// What is free again once all of them are gone. Memory is only that of the
/// processes, and disk space only what was measured so far.
fn describe_gain(
    count: usize,
    room: Room,
    processes: &[&Process],
    containers: &[&Container],
) -> Option<String> {
    let of_processes = processes.iter().flat_map(|process| &process.ports).map(|port| port.port);
    let running = containers.iter().filter(|container| container.running);
    let ports: HashSet<u16> =
        of_processes.chain(running.flat_map(|container| container.ports.iter().copied())).collect();
    let memory: u64 = processes.iter().map(|process| process.memory_bytes).sum();
    let mut gain: Vec<String> = room
        .parts(cfg!(windows))
        .into_iter()
        .map(|(size, place)| format!("{} {place}", amount(size)))
        .collect();
    if !ports.is_empty() {
        gain.push(plural(ports.len(), "port", "ports"));
    }
    if memory > 0 {
        gain.push(format!("{} of memory", bytes(memory)));
    }
    let them = if count == 1 { "it" } else { "them" };
    (!gain.is_empty()).then(|| format!("Clearing {them} frees {}.", join_words(&gain)))
}

// Only claim what the numbers show for every one of them.

fn describe_worktrees(worktrees: &[&Worktree]) -> Option<String> {
    if worktrees.is_empty() {
        return None;
    }
    // Commits in a merged pull request were pushed, even if the remote branch
    // is gone by now.
    let safe = worktrees.iter().all(|worktree| {
        worktree.changed_files == Some(0)
            && worktree.untracked_files == Some(0)
            && (worktree.unpushed_commits == Some(0) || worktree.merged_pr.is_some())
    });
    let count = plural(worktrees.len(), "worktree", "worktrees");
    let safe = if safe { " with everything committed and pushed" } else { "" };
    let merged = match worktrees.iter().filter(|worktree| worktree.merged_pr.is_some()).count() {
        0 => String::new(),
        _ if worktrees.len() == 1 => ", from a merged pull request".into(),
        1 => ", 1 of them from a merged pull request".into(),
        all if all == worktrees.len() => ", all from merged pull requests".into(),
        some => format!(", {some} of them from merged pull requests"),
    };
    Some(format!("{count}{safe}{merged}."))
}

fn describe_processes(processes: &[&Process]) -> Option<String> {
    if processes.is_empty() {
        return None;
    }
    let ports = || processes.iter().flat_map(|process| &process.ports);
    let numbers: HashSet<u16> = ports().map(|port| port.port).collect();
    let idle = ports().all(|port| port.connections == 0);
    let memory: u64 = processes.iter().map(|process| process.memory_bytes).sum();

    let mut holding = Vec::new();
    if !numbers.is_empty() {
        holding.push(plural(numbers.len(), "port", "ports"));
    }
    holding.push(format!("{} of memory", bytes(memory)));
    Some(format!(
        "{}{}, holding {}.",
        plural(processes.len(), "process", "processes"),
        if idle { " with nothing connected" } else { "" },
        join_words(&holding)
    ))
}

/// Says nothing about memory: the scan does not know what a container uses.
fn describe_containers(containers: &[&Container]) -> Option<String> {
    let running: Vec<_> = containers.iter().filter(|container| container.running).collect();
    let ports: HashSet<u16> =
        running.iter().flat_map(|container| container.ports.iter().copied()).collect();
    let what = match (containers.len(), running.len()) {
        (0, _) => return None,
        (all, 0) => plural(all, "stopped container", "stopped containers"),
        (all, on) if on == all => plural(all, "running container", "running containers"),
        (all, on) => format!("{all} containers, {on} of them still running"),
    };
    let holding = match ports.len() {
        0 => String::new(),
        count => format!(", holding {}", plural(count, "port", "ports")),
    };
    Some(format!("{what}{holding}."))
}

fn describe_volumes(volumes: &[&Volume]) -> Option<String> {
    if volumes.is_empty() {
        return None;
    }
    let count = plural(volumes.len(), "volume", "volumes");
    let unused = volumes.iter().all(|volume| volume.used_by.is_empty());
    Some(format!("{count}{}.", if unused { " that no container uses" } else { "" }))
}

fn describe_rest(in_use: usize, unknown: usize) -> Option<String> {
    let be = |count| if count == 1 { "is" } else { "are" };
    let mut parts = Vec::new();
    if in_use > 0 {
        parts.push(format!("{} {} in use", plural(in_use, "item", "items"), be(in_use)));
    }
    if unknown > 0 {
        let count = if in_use > 0 { unknown.to_string() } else { plural(unknown, "item", "items") };
        parts.push(format!("{count} {} unknown", be(unknown)));
    }
    (!parts.is_empty()).then(|| format!("{}.", join_words(&parts)))
}

#[cfg(test)]
mod tests {
    use Status::{InUse, ProbablyDone, Unknown};
    use leftovers::disk::Size;

    use super::*;
    use crate::{fixtures::*, items::group_report};

    fn of(worktrees: Vec<Worktree>, processes: Vec<Process>) -> Summary {
        summarise(&group_report(&report(vec![project("p", worktrees, processes)])), &Sizes::new())
    }

    fn of_docker(containers: Vec<Container>, volumes: Vec<Volume>) -> Vec<String> {
        let mut report = report(vec![]);
        report.other.containers = containers;
        report.other.volumes = volumes;
        summarise(&group_report(&report), &Sizes::new()).detail
    }

    fn holding(pid: u32, ports: &[u16]) -> Process {
        Process { ports: ports.iter().map(|n| port(*n)).collect(), ..process(pid, ProbablyDone) }
    }

    fn merged(name: &str, number: u64) -> Worktree {
        Worktree {
            merged_pr: Some(pull_request(number)),
            unpushed_commits: Some(3),
            ..worktree(name, ProbablyDone)
        }
    }

    #[test]
    fn speaks_of_one() {
        let summary = of(vec![worktree("a", ProbablyDone)], vec![]);
        assert_eq!(summary.lead, "1 leftover is");
        assert_eq!(summary.detail, ["1 worktree with everything committed and pushed."]);
        assert_eq!(
            of(vec![], vec![holding(1, &[5173])]).detail,
            ["1 process with nothing connected, holding 1 port and 200 MB of memory."]
        );
    }

    #[test]
    fn says_what_clearing_gives_back() {
        let shown = |worktrees, processes| of(worktrees, processes).shown;
        assert_eq!(
            shown(
                vec![worktree("a", ProbablyDone), worktree("b", Unknown)],
                // The same port twice is one port.
                vec![holding(1, &[1, 2]), holding(2, &[2])]
            ),
            ["Clearing them frees 2 ports and 400 MB of memory.", "1 worktree and 2 processes.",]
        );
        assert_eq!(
            shown(vec![], vec![holding(1, &[])]),
            ["Clearing it frees 200 MB of memory.", "1 process."]
        );
        // Not measured yet, so nothing is promised.
        assert_eq!(
            shown(vec![worktree("a", ProbablyDone)], vec![]),
            ["1 worktree with everything committed and pushed."]
        );
        // A stopped container holds no port.
        let mut report = report(vec![]);
        report.other.containers =
            vec![Container { running: false, ports: vec![1], ..container("a", ProbablyDone) }];
        report.other.volumes = vec![volume("v", ProbablyDone)];
        assert_eq!(
            summarise(&group_report(&report), &Sizes::new()).shown,
            ["1 container and 1 volume."]
        );
    }

    #[test]
    fn counts_the_disk_space_that_was_measured() {
        let mut report = report(vec![project(
            "p",
            vec![worktree("a", ProbablyDone), worktree("b", ProbablyDone), worktree("c", Unknown)],
            vec![],
        )]);
        report.other.volumes = vec![volume("v", ProbablyDone), volume("w", Unknown)];
        let groups = group_report(&report);
        let gain = |known: &[(&str, u64)]| {
            let items = groups.iter().flat_map(|group| &group.items);
            let size = |name: &str| known.iter().find(|(known, _)| *known == name);
            let sizes = items
                .filter_map(|item| {
                    let bytes = size(&item.name)?.1 << 30;
                    Some((item.target.clone(), Size { bytes, at_least: false }))
                })
                .collect();
            summarise(&groups, &sizes).shown[0].clone()
        };
        assert_eq!(gain(&[]), "2 worktrees and 1 volume.");
        assert_eq!(gain(&[("c", 9)]), "2 worktrees and 1 volume.");
        let (some, all) = (&[("a", 2)][..], &[("a", 2), ("b", 3), ("v", 4), ("w", 9)][..]);
        if cfg!(windows) {
            assert_eq!(gain(some), "Clearing them frees at least 2.0 GB of disk space.");
            assert_eq!(
                gain(all),
                "Clearing them frees 5.0 GB of disk space and 4.0 GB inside Docker."
            );
        } else {
            assert_eq!(gain(some), "Clearing them frees at least 2.0 GB of disk space.");
            assert_eq!(gain(all), "Clearing them frees 9.0 GB of disk space.");
        }
    }

    #[test]
    fn speaks_of_many() {
        let summary = of(
            vec![worktree("a", ProbablyDone), worktree("b", ProbablyDone), worktree("c", Unknown)],
            vec![holding(1, &[1, 2]), holding(2, &[])],
        );
        assert_eq!(summary.lead, "4 leftovers are");
        assert_eq!(
            summary.detail,
            [
                "2 worktrees with everything committed and pushed.",
                "2 processes with nothing connected, holding 2 ports and 400 MB of memory.",
            ]
        );
    }

    #[test]
    fn never_claims_more_than_the_scan_proved() {
        let unproven = Worktree { unpushed_commits: None, ..worktree("b", ProbablyDone) };
        assert_eq!(
            of(vec![worktree("a", ProbablyDone), unproven], vec![]).detail,
            ["2 worktrees."]
        );
        let dirty = Worktree { changed_files: Some(1), ..merged("c", 1) };
        assert_eq!(of(vec![dirty], vec![]).detail, ["1 worktree, from a merged pull request."]);
    }

    #[test]
    fn tells_merged_pull_requests_apart() {
        let plain = || worktree("z", ProbablyDone);
        let start = "with everything committed and pushed";
        for (worktrees, expected) in [
            (vec![merged("a", 1)], format!("1 worktree {start}, from a merged pull request.")),
            (
                vec![merged("a", 1), plain()],
                format!("2 worktrees {start}, 1 of them from a merged pull request."),
            ),
            (
                vec![merged("a", 1), merged("b", 2), plain()],
                format!("3 worktrees {start}, 2 of them from merged pull requests."),
            ),
            (
                vec![merged("a", 1), merged("b", 2)],
                format!("2 worktrees {start}, all from merged pull requests."),
            ),
        ] {
            assert_eq!(of(worktrees, vec![]).detail, [expected]);
        }
    }

    #[test]
    fn speaks_of_docker() {
        let stopped = |name| Container { ports: vec![80], ..container(name, ProbablyDone) };
        let running = |name, port| Container {
            running: true,
            ports: vec![port],
            ..container(name, ProbablyDone)
        };
        assert_eq!(
            of_docker(vec![stopped("a"), stopped("b")], vec![volume("v", ProbablyDone)]),
            ["2 stopped containers.", "1 volume that no container uses."]
        );
        assert_eq!(
            of_docker(vec![running("a", 5432)], vec![]),
            ["1 running container, holding 1 port."]
        );
        assert_eq!(
            of_docker(vec![stopped("a"), running("b", 5432), running("c", 6379)], vec![]),
            ["3 containers, 2 of them still running, holding 2 ports."]
        );
        let used = Volume { used_by: vec!["a".into()], ..volume("v", ProbablyDone) };
        assert_eq!(of_docker(vec![], vec![used, volume("w", ProbablyDone)]), ["2 volumes."]);
    }

    #[test]
    fn says_so_when_nothing_is_done() {
        let summary = of(vec![worktree("a", InUse)], vec![]);
        assert_eq!(summary.lead, "Nothing is");
        assert_eq!(summary.detail, ["1 item is in use."]);
        assert_eq!(
            of(vec![worktree("a", InUse), worktree("b", InUse), worktree("c", Unknown)], vec![])
                .detail,
            ["2 items are in use and 1 is unknown."]
        );
        assert_eq!(of(vec![worktree("a", Unknown)], vec![]).detail, ["1 item is unknown."]);
        assert!(of(vec![], vec![]).detail.is_empty());
    }
}
