//! The report as text for a terminal, 80 columns wide.

use std::path::PathBuf;

use leftovers::{
    discover::display_path,
    model::{Agent, Container, Docker, Process, Report, Status, Volume, Worktree},
};

const WIDTH: usize = 80;
/// Fits the longest status word.
const STATUS: usize = 13;
/// Leaves room for the status before it and the agent after it.
const LABEL: usize = 46;
/// The most of a label that ports and the like may take from the name.
const SUFFIX: usize = 33;
const INDENT: usize = 4;
const GAP: usize = 2;

struct Row<'a> {
    status: Status,
    label: String,
    agent: Agent,
    reason: &'a str,
}

/// A project, or what belongs to none.
struct Group<'a> {
    name: String,
    path: Option<String>,
    lists: [(&'static str, Vec<Row<'a>>); 4],
}

/// `searched` are the folders to name when there is nothing to show.
pub fn render(report: &Report, searched: &[PathBuf], color: bool) -> String {
    let paint = |code: &str, text: &str| {
        if color { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_string() }
    };
    let groups = groups(report);
    if groups.is_empty() {
        return nothing_found(searched);
    }
    let rows = || groups.iter().flat_map(|group| &group.lists).flat_map(|(_, rows)| rows);
    let label_width = rows().map(|row| row.label.chars().count()).max().unwrap_or(0);

    let mut out = String::new();
    for group in &groups {
        out += &paint("1", &group.name);
        if let Some(path) = &group.path {
            out += &format!("  {}", paint("2", path));
        }
        out.push('\n');
        for (heading, rows) in &group.lists {
            if rows.is_empty() {
                continue;
            }
            out += &format!("  {heading}\n");
            for row in rows {
                let status = format!("{:<STATUS$}", status_word(row.status));
                let status = paint(status_color(row.status), &status);
                let line = format!(
                    "{:INDENT$}{status}{:GAP$}{:<label_width$}{:GAP$}{}",
                    "",
                    "",
                    row.label,
                    "",
                    agent_name(row.agent)
                );
                out += line.trim_end();
                out.push('\n');
                let indent = INDENT + STATUS + GAP;
                for line in wrap(&clean(row.reason), WIDTH - indent) {
                    out += &format!("{:indent$}{}\n", "", paint("2", &line));
                }
            }
        }
        out.push('\n');
    }

    let listed = |list: usize| groups.iter().map(|group| group.lists[list].1.len()).sum();
    let mut totals = vec![
        count(report.projects.len(), "project", "projects"),
        count(listed(0), "worktree", "worktrees"),
        count(listed(1), "process", "processes"),
    ];
    // Many people do not use Docker.
    if listed(2) + listed(3) > 0 {
        totals.push(count(listed(2), "container", "containers"));
        totals.push(count(listed(3), "volume", "volumes"));
    }
    let with = |status| rows().filter(|row| row.status == status).count();
    let totals = format!(
        "{}: {} in use, {} probably done, {} unknown",
        totals.join(", "),
        with(Status::InUse),
        with(Status::ProbablyDone),
        with(Status::Unknown),
    );
    out += &wrap(&totals, WIDTH).join("\n");
    out.push('\n');
    out
}

fn groups(report: &Report) -> Vec<Group<'_>> {
    let projects = report.projects.iter().map(|project| {
        let path = clean(&display_path(&project.path));
        let lists = lists(&project.worktrees, &project.processes, &project.docker);
        Group { name: clean(&project.name), path: Some(path), lists }
    });
    let other = (!report.other.is_empty()).then(|| Group {
        name: "Docker, no known project".into(),
        path: None,
        lists: lists(&[], &[], &report.other),
    });
    projects.chain(other).collect()
}

fn lists<'a>(
    worktrees: &'a [Worktree],
    processes: &'a [Process],
    docker: &'a Docker,
) -> [(&'static str, Vec<Row<'a>>); 4] {
    [
        ("Worktrees", worktrees.iter().map(worktree_row).collect()),
        ("Processes", processes.iter().map(process_row).collect()),
        ("Containers", docker.containers.iter().map(container_row).collect()),
        ("Volumes", docker.volumes.iter().map(volume_row).collect()),
    ]
}

fn nothing_found(searched: &[PathBuf]) -> String {
    let mut out = String::from("Nothing left behind that Leftovers can see.\n\nLooked in:\n");
    for folder in searched {
        out += &format!("  {}\n", clean(&display_path(folder)));
    }
    out + "  the folders of running processes and of containers\n\n\
           Use --root <PATH> to search a folder that is not listed.\n"
}

fn worktree_row(worktree: &Worktree) -> Row<'_> {
    let label = match (&worktree.branch, &worktree.head) {
        (Some(branch), _) => truncate(&clean(branch), LABEL),
        (None, Some(head)) => labelled(&worktree.name, &format!(" (at {})", clean(head))),
        (None, None) => truncate(&clean(&worktree.name), LABEL),
    };
    Row { status: worktree.status, label, agent: worktree.agent, reason: &worktree.reason }
}

fn process_row(process: &Process) -> Row<'_> {
    let label = labelled(&process.name, &ports(process.ports.iter().map(|port| port.port)));
    Row { status: process.status, label, agent: process.agent, reason: &process.reason }
}

fn container_row(container: &Container) -> Row<'_> {
    let ports = ports(container.ports.iter().copied());
    // Without its registry and digest.
    let image = container.image.split('@').next().unwrap_or_default();
    let image = clean(image.rsplit('/').next().unwrap_or_default());
    let both = format!(" ({image}){ports}");
    let show_image = !image.is_empty() && !image.starts_with("sha256:");
    let suffix = if show_image && both.chars().count() <= SUFFIX { both } else { ports };
    let label = labelled(&container.name, &suffix);
    Row { status: container.status, label, agent: container.agent, reason: &container.reason }
}

fn volume_row(volume: &Volume) -> Row<'_> {
    let random = volume.anonymous && volume.name.len() == 64 && volume.name.is_ascii();
    let label = match random {
        // As short as Docker shows its ids.
        true => clean(&volume.name[..12]) + " (no name)",
        false => truncate(&clean(&volume.name), LABEL),
    };
    Row { status: volume.status, label, agent: volume.agent, reason: &volume.reason }
}

fn ports(numbers: impl Iterator<Item = u16>) -> String {
    let mut numbers: Vec<u16> = numbers.collect();
    numbers.sort_unstable();
    numbers.dedup();
    match numbers[..] {
        [] => String::new(),
        [one] => format!("  port {one}"),
        [one, two] => format!("  ports {one}, {two}"),
        [one, two, ref rest @ ..] => format!("  ports {one}, {two} and {} more", rest.len()),
    }
}

/// Shortens the name rather than what follows it.
fn labelled(name: &str, suffix: &str) -> String {
    let suffix = truncate(suffix, SUFFIX);
    truncate(&clean(name), LABEL - suffix.chars().count()) + &suffix
}

fn status_word(status: Status) -> &'static str {
    match status {
        Status::InUse => "in use",
        Status::ProbablyDone => "probably done",
        Status::Unknown => "unknown",
    }
}

fn status_color(status: Status) -> &'static str {
    match status {
        Status::InUse => "32",
        Status::ProbablyDone => "33",
        Status::Unknown => "2",
    }
}

fn agent_name(agent: Agent) -> &'static str {
    match agent {
        Agent::ClaudeCode => "Claude Code",
        Agent::Codex => "Codex",
        Agent::Cursor => "Cursor",
        Agent::Unknown => "",
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Drops characters that could steer the terminal or reorder the text. Branch
/// and file names come from anyone who can push to a repository.
pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !steers(*c)).collect()
}

/// The report as one line of JSON, with such characters written as `\u009b`.
/// JSON itself only asks for that below U+0020.
pub fn json(report: &Report) -> serde_json::Result<String> {
    let json = serde_json::to_string(report)?;
    let mut out = String::with_capacity(json.len() + 1);
    for c in json.chars() {
        if steers(c) {
            out += &format!("\\u{:04x}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out.push('\n');
    Ok(out)
}

fn steers(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn truncate(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    text.chars().take(width.saturating_sub(3)).collect::<String>() + "..."
}

fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace().map(|word| truncate(word, width)) {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(&word);
            }
            _ => lines.push(word),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use leftovers::model::{Limits, Port, Project};

    use super::*;

    fn report(projects: Vec<Project>) -> Report {
        Report {
            schema_version: 1,
            scanned_at: 0,
            duration_ms: 0,
            limits: Limits::default(),
            projects,
            other: Default::default(),
            warnings: Vec::new(),
        }
    }

    fn worktree(branch: Option<&str>, agent: Agent, status: Status, reason: &str) -> Worktree {
        Worktree {
            path: "/code/app/x".into(),
            name: "x".into(),
            branch: branch.map(Into::into),
            head: Some("1a2b3c4".into()),
            agent,
            status,
            reason: reason.into(),
            last_activity_at: None,
            changed_files: None,
            untracked_files: None,
            unpushed_commits: None,
            locked: false,
            lock_reason: None,
            folder_missing: false,
            merged_pr: None,
        }
    }

    fn process(name: &str, ports: &[u16]) -> Process {
        Process {
            pid: 42,
            name: name.into(),
            command: name.into(),
            cwd: "/code/app".into(),
            worktree_path: None,
            agent: Agent::Unknown,
            status: Status::Unknown,
            reason: "Nothing is connected, running for 2 hours".into(),
            started_at: None,
            started_by: None,
            ports: ports
                .iter()
                .map(|&port| Port { port, pid: 42, exposed: false, connections: 0 })
                .collect(),
            children: Vec::new(),
            memory_bytes: 0,
            folder_missing: false,
        }
    }

    fn container(name: &str, image: &str, ports: &[u16], reason: &str) -> Container {
        Container {
            id: "ab".repeat(32),
            name: name.into(),
            image: image.into(),
            status: Status::ProbablyDone,
            reason: reason.into(),
            agent: Agent::Unknown,
            running: false,
            removes_itself: false,
            created_at: None,
            changed_at: None,
            folder: None,
            folder_missing: false,
            worktree_path: None,
            compose_project: None,
            ports: ports.to_vec(),
            volumes: Vec::new(),
        }
    }

    fn volume(name: &str, anonymous: bool, reason: &str) -> Volume {
        Volume {
            name: name.into(),
            status: Status::Unknown,
            reason: reason.into(),
            agent: Agent::Unknown,
            created_at: None,
            anonymous,
            compose_project: None,
            used_by: Vec::new(),
        }
    }

    fn sample() -> Report {
        let done = "Clean and pushed, idle 9 days";
        report(vec![Project {
            path: "/code/app".into(),
            name: "app".into(),
            worktrees: vec![
                worktree(Some("fix-login"), Agent::ClaudeCode, Status::ProbablyDone, done),
                worktree(None, Agent::Codex, Status::InUse, "Changed 5 minutes ago"),
            ],
            processes: vec![process("vite", &[5173, 5173])],
            docker: Default::default(),
        }])
    }

    #[test]
    fn groups_and_aligns_items() {
        let path = PathBuf::from("/code/app").display().to_string();
        let expected = format!(
            "\
app  {path}
  Worktrees
    probably done  fix-login        Claude Code
                   Clean and pushed, idle 9 days
    in use         x (at 1a2b3c4)   Codex
                   Changed 5 minutes ago
  Processes
    unknown        vite  port 5173
                   Nothing is connected, running for 2 hours

1 project, 2 worktrees, 1 process: 1 in use, 1 probably done, 1 unknown
"
        );
        assert_eq!(render(&sample(), &[], false), expected);
    }

    fn with_docker() -> Report {
        let mut report = sample();
        report.projects[0].worktrees.clear();
        let done = "Stopped 5 days ago, Compose can recreate it";
        let db = container("app-db-1", "docker.io/library/postgres:16@sha256:ab", &[5432], done);
        report.projects[0].docker.containers.push(db);
        report.other.volumes = vec![
            volume(&"0f".repeat(32), true, "Unused and unnamed, made 9 days ago"),
            volume("data", false, "No container uses it, but it may hold data"),
        ];
        report
    }

    #[test]
    fn docker_without_a_project_comes_last() {
        let path = PathBuf::from("/code/app").display().to_string();
        let expected = format!(
            "\
app  {path}
  Processes
    unknown        vite  port 5173
                   Nothing is connected, running for 2 hours
  Containers
    probably done  app-db-1 (postgres:16)  port 5432
                   Stopped 5 days ago, Compose can recreate it

Docker, no known project
  Volumes
    unknown        0f0f0f0f0f0f (no name)
                   Unused and unnamed, made 9 days ago
    unknown        data
                   No container uses it, but it may hold data

1 project, 0 worktrees, 1 process, 1 container, 2 volumes: 0 in use, 1 probably
done, 3 unknown
"
        );
        assert_eq!(render(&with_docker(), &[], false), expected);

        let mut alone = with_docker();
        alone.projects.clear();
        assert!(render(&alone, &[], false).starts_with("Docker, no known project\n"));
    }

    #[test]
    fn odd_items_still_have_a_label() {
        let cursor = Worktree {
            head: None,
            ..worktree(None, Agent::Cursor, Status::Unknown, "No commits yet")
        };
        assert_eq!(worktree_row(&cursor).label, "x");
        assert_eq!(agent_name(cursor.agent), "Cursor");
        assert!(process_row(&process("vite", &[80, 81])).label.ends_with("ports 80, 81"));
    }

    #[test]
    fn color_only_adds_escape_codes() {
        let mut plain = render(&sample(), &[], true);
        assert!(plain.contains("\x1b[33mprobably done\x1b[0m"));
        for code in ["0", "1", "2", "32", "33"] {
            plain = plain.replace(&format!("\x1b[{code}m"), "");
        }
        assert_eq!(plain, render(&sample(), &[], false));
    }

    #[test]
    fn stays_within_80_columns() {
        let long = "word ".repeat(60);
        let mut report = sample();
        report.projects[0].worktrees.push(worktree(
            Some(&"very-long-branch-".repeat(9)),
            Agent::ClaudeCode,
            Status::ProbablyDone,
            &long,
        ));
        report.projects[0]
            .processes
            .push(process(&"server".repeat(20), &[65531, 65532, 65533, 65534]));
        let used = format!("Used by {}, running", "c".repeat(200));
        report.other.volumes.push(volume(&"v".repeat(200), false, &used));
        let long = "x".repeat(99);
        for (name, image) in [(&*long, "redis:7"), ("redis", &*long)] {
            let ports = [65531, 65532, 65533, 65534];
            report.other.containers.push(container(name, image, &ports, "Never started"));
        }
        let text = render(&report, &[], false);
        assert!(text.lines().all(|line| line.chars().count() <= WIDTH), "{text}");
        assert!(text.contains("...  ports 65531, 65532 and 2 more"), "{text}");
    }

    #[test]
    fn hostile_names_cannot_reach_the_terminal() {
        let mut report = sample();
        let project = &mut report.projects[0];
        project.name = "a\x1b]0;title\x07pp".into();
        project.path = "/code/\x1b[2Japp".into();
        project.worktrees[0].branch = Some("fix\x1b[31m\r\n\u{9b}1m\u{202e}\u{61c}login".into());
        project.worktrees[0].reason = "Locked: \x1b[8mhidden".into();
        project.worktrees[1].name = "\x1b[5mx".into();
        project.worktrees[1].head = Some("\x1b[5m1".into());
        project.processes[0].name = "vi\x08te\x7f".into();
        let odd = "\x1b[2Jx\u{202e}";
        report.other.containers.push(container(odd, odd, &[], odd));
        report.other.volumes = vec![volume(odd, true, odd), volume(&odd.repeat(8), true, odd)];
        let text = render(&report, &[], false);
        assert!(text.chars().all(|c| c == '\n' || !clean(&c.to_string()).is_empty()), "{text:?}");
        assert!(text.contains("fix[31m1mlogin"));

        let text = json(&report).unwrap();
        assert!(text.trim_end().chars().all(|c| !steers(c)), "{text:?}");
        let read: serde_json::Value = serde_json::from_str(&text).unwrap();
        let branch = report.projects[0].worktrees[0].branch.as_deref();
        assert_eq!(read["projects"][0]["worktrees"][0]["branch"].as_str(), branch);
    }

    #[test]
    fn an_empty_report_says_what_was_searched() {
        let text = render(&report(Vec::new()), &["/code".into()], false);
        assert!(text.starts_with("Nothing left behind"));
        assert!(text.contains(&format!("  {}\n", PathBuf::from("/code").display())));
        assert!(text.contains("running processes"));
    }
}
