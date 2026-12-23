//! Notices when a pull request is merged while the app sits in the tray, and
//! words the one notification about what it left behind.

use std::{
    collections::{BTreeMap, HashSet},
    path::Path,
};

use leftovers::model::{PullRequest, Report, Status, Worktree};

use crate::format::{join_words, plural};

/// Clocks here and at GitHub may differ a little.
const SLACK_MS: i64 = 3_600_000;

#[derive(Debug, PartialEq, Eq)]
pub struct News {
    pub tag: String,
    pub title: String,
    pub body: String,
}

/// Remembers what is not news any more.
#[derive(Default)]
pub struct MergedPullRequests {
    /// When GitHub was first asked. Anything merged earlier is old news.
    since: Option<i64>,
    /// Addresses of the pull requests that need no notification.
    known: HashSet<String>,
}

impl MergedPullRequests {
    /// Looks at a fresh report. News only while nobody is looking at the
    /// window, and only once for each pull request.
    pub fn update(&mut self, report: &Report, asked_github: bool, in_tray: bool) -> Option<News> {
        if !asked_github {
            self.since = None;
            return None;
        }
        let first = self.since.is_none();
        let since = *self.since.get_or_insert(report.scanned_at);

        let mut covered: BTreeMap<&str, (&PullRequest, Vec<&Worktree>)> = BTreeMap::new();
        for worktree in report.projects.iter().flat_map(|project| &project.worktrees) {
            if let Some(pr) = &worktree.merged_pr
                && !self.known.contains(&pr.url)
            {
                covered.entry(&pr.url).or_insert((pr, Vec::new())).1.push(worktree);
            }
        }

        let mut merged = Vec::new();
        let mut left = Vec::new();
        for (url, (pr, worktrees)) in covered {
            let old = first || !in_tray || pr.merged_at < since - SLACK_MS;
            let done = || worktrees.iter().filter(|w| w.status == Status::ProbablyDone);
            if old {
                self.known.insert(url.to_owned());
            } else if done().next().is_some() {
                self.known.insert(url.to_owned());
                merged.push(pr);
                left.extend(done().map(|worktree| worktree.path.as_path()));
            }
            // Otherwise it is still in use, so nothing was left behind yet.
        }
        let title = match merged.as_slice() {
            [] => return None,
            [one] => format!("Pull request #{} was merged", one.number),
            many => format!("{} pull requests were merged", many.len()),
        };
        let subject = if merged.len() == 1 { "It" } else { "They" };
        Some(News {
            tag: merged[0].url.clone(),
            title,
            body: format!("{subject} left {} behind.", describe(report, &left)),
        })
    }
}

/// "1 worktree, 2 processes and 1 container".
fn describe(report: &Report, worktrees: &[&Path]) -> String {
    let inside = |path: &Option<std::path::PathBuf>, status: Status| {
        status != Status::InUse && path.as_deref().is_some_and(|path| worktrees.contains(&path))
    };
    let processes = report.projects.iter().flat_map(|project| &project.processes);
    let processes = processes.filter(|p| inside(&p.worktree_path, p.status)).count();
    let containers = report.projects.iter().flat_map(|project| &project.docker.containers);
    let containers = containers.filter(|c| inside(&c.worktree_path, c.status)).count();
    let words: Vec<String> = [
        (worktrees.len(), "worktree", "worktrees"),
        (processes, "process", "processes"),
        (containers, "container", "containers"),
    ]
    .into_iter()
    .filter(|(count, ..)| *count > 0)
    .map(|(count, one, many)| plural(count, one, many))
    .collect();
    join_words(&words)
}

#[cfg(test)]
mod tests {
    use Status::{InUse, ProbablyDone, Unknown};
    use leftovers::model::Process;

    use super::*;
    use crate::fixtures::*;

    fn merged(name: &str, number: u64, merged_at: i64, status: Status) -> Worktree {
        Worktree {
            merged_pr: Some(PullRequest { merged_at, ..pull_request(number) }),
            ..worktree(name, status)
        }
    }

    fn of(worktrees: Vec<Worktree>) -> Report {
        let inside = |pid, status| Process {
            worktree_path: Some(worktree("a", status).path),
            ..process(pid, status)
        };
        let processes = vec![inside(1, ProbablyDone), inside(2, Unknown), process(3, Unknown)];
        report(vec![project("app", worktrees, processes)])
    }

    #[test]
    fn tells_once_what_a_merged_pull_request_left() {
        let mut watch = MergedPullRequests::default();
        let before = of(vec![worktree("a", Unknown)]);
        let after = of(vec![merged("a", 12, now(), ProbablyDone)]);
        assert_eq!(watch.update(&before, true, true), None);
        let news = watch.update(&after, true, true).unwrap();
        assert_eq!(news.title, "Pull request #12 was merged");
        assert_eq!(news.body, "It left 1 worktree and 2 processes behind.");
        // Also not after GitHub could not be reached for a while.
        assert_eq!(watch.update(&before, true, true), None);
        assert_eq!(watch.update(&after, true, true), None);
    }

    #[test]
    fn one_notification_for_several() {
        let mut watch = MergedPullRequests::default();
        watch.update(&of(vec![]), true, true);
        let after = of(vec![
            merged("b", 12, now(), ProbablyDone),
            merged("c", 13, now(), ProbablyDone),
            merged("d", 13, now(), ProbablyDone),
        ]);
        let news = watch.update(&after, true, true).unwrap();
        assert_eq!(news.title, "2 pull requests were merged");
        assert_eq!(news.body, "They left 3 worktrees behind.");
    }

    #[test]
    fn old_news_is_no_news() {
        let after = of(vec![merged("a", 12, now(), ProbablyDone)]);
        // Already there at the first look, or when GitHub was just turned on.
        let mut watch = MergedPullRequests::default();
        assert_eq!(watch.update(&of(vec![]), false, true), None);
        assert_eq!(watch.update(&after, true, true), None);
        assert_eq!(watch.update(&after, true, true), None);
        // Seen in the window.
        let mut watch = MergedPullRequests::default();
        watch.update(&of(vec![]), true, true);
        assert_eq!(watch.update(&after, true, false), None);
        assert_eq!(watch.update(&after, true, true), None);
        // Merged long before, but GitHub did not answer the first time.
        let mut watch = MergedPullRequests::default();
        watch.update(&of(vec![]), true, true);
        let old = of(vec![merged("a", 12, now() - DAY, ProbablyDone)]);
        assert_eq!(watch.update(&old, true, true), None);
    }

    #[test]
    fn waits_until_nobody_works_in_it() {
        let mut watch = MergedPullRequests::default();
        watch.update(&of(vec![]), true, true);
        assert_eq!(watch.update(&of(vec![merged("a", 12, now(), InUse)]), true, true), None);
        assert!(
            watch.update(&of(vec![merged("a", 12, now(), ProbablyDone)]), true, true).is_some()
        );
    }
}
