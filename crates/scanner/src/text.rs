//! The report as text for a terminal, 80 columns wide.

use std::path::PathBuf;

use leftovers::{
    discover::display_path,
    model::{Agent, Port, Process, Report, Status, Worktree},
};

const WIDTH: usize = 80;
/// Fits the longest status word.
const STATUS: usize = 13;
/// Leaves room for the status before it and the agent after it.
const LABEL: usize = 46;
const INDENT: usize = 4;
const GAP: usize = 2;

struct Row<'a> {
    status: Status,
    label: String,
    agent: Agent,
    reason: &'a str,
}

/// `searched` are the folders to name when there is nothing to show.
pub fn render(report: &Report, searched: &[PathBuf], color: bool) -> String {
    let paint = |code: &str, text: &str| {
        if color { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_string() }
    };
    if report.projects.is_empty() {
        return nothing_found(searched);
    }

    let projects: Vec<(_, Vec<Row>, Vec<Row>)> = report
        .projects
        .iter()
        .map(|project| {
            (
                project,
                project.worktrees.iter().map(worktree_row).collect(),
                project.processes.iter().map(process_row).collect(),
            )
        })
        .collect();
    let rows =
        || projects.iter().flat_map(|(_, worktrees, processes)| worktrees.iter().chain(processes));
    let label_width = rows().map(|row| row.label.chars().count()).max().unwrap_or(0);

    let mut out = String::new();
    for (project, worktrees, processes) in &projects {
        let path = clean(&display_path(&project.path));
        out += &format!("{}  {}\n", paint("1", &clean(&project.name)), paint("2", &path));
        for (heading, rows) in [("Worktrees", worktrees), ("Processes", processes)] {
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

    let with = |status| rows().filter(|row| row.status == status).count();
    let totals = format!(
        "{}, {}, {}: {} in use, {} probably done, {} unknown",
        count(projects.len(), "project", "projects"),
        count(
            projects.iter().map(|(_, worktrees, _)| worktrees.len()).sum(),
            "worktree",
            "worktrees"
        ),
        count(
            projects.iter().map(|(_, _, processes)| processes.len()).sum(),
            "process",
            "processes"
        ),
        with(Status::InUse),
        with(Status::ProbablyDone),
        with(Status::Unknown),
    );
    out += &wrap(&totals, WIDTH).join("\n");
    out.push('\n');
    out
}

fn nothing_found(searched: &[PathBuf]) -> String {
    let mut out = String::from("Nothing left behind that Leftovers can see.\n\nLooked in:\n");
    for folder in searched {
        out += &format!("  {}\n", clean(&display_path(folder)));
    }
    out + "  the folders of running processes\n\n\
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
    let label = labelled(&process.name, &ports(&process.ports));
    Row { status: process.status, label, agent: process.agent, reason: &process.reason }
}

fn ports(ports: &[Port]) -> String {
    let mut numbers: Vec<u16> = ports.iter().map(|port| port.port).collect();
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
    let suffix = truncate(suffix, LABEL / 2 + GAP * 5);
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
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.chars().count() + 1 + word.chars().count() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use leftovers::model::{Limits, Project};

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
