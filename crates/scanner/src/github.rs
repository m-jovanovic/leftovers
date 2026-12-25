//! Asks GitHub which pull requests were merged, through the person's own `gh`.
//! Only runs when they turned it on.

use std::{
    path::Path,
    process::Command,
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::Deserialize;

use crate::{
    command::{self, Failure, Output, find_program},
    git::{Git, is_commit_id},
    model::PullRequest,
};

const TIME_LIMIT: Duration = Duration::from_secs(20);

const TOO_SLOW: &str = "it took too long to answer";

/// Not `gh pr list`: older versions of it cannot tell the base commit, and it
/// sorts by when a pull request was opened. One page is enough for what was
/// merged lately.
const QUERY: &str = "query($owner: String!, $name: String!) { \
     repository(owner: $owner, name: $name) { pullRequests(\
     states: MERGED, first: 100, orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { \
     number title url mergedAt headRefName headRefOid baseRefName baseRefOid } } } }";

/// A merged pull request and the last commit of its branch.
#[derive(Debug, Clone)]
pub struct Merged {
    pub pull_request: PullRequest,
    pub branch: String,
    pub head: String,
    /// The branch it was merged into, and where that was before.
    pub base_branch: String,
    pub base: String,
}

/// What the requests of one scan find out together about the connection, so
/// that a lost one costs the time limit once, not once for each repository.
#[derive(Debug, Default)]
pub struct Connection(Mutex<Line>);

#[derive(Debug, Default)]
struct Line {
    /// When GitHub last answered.
    heard: Option<Instant>,
    /// How long requests have waited in vain since then, one after another.
    /// Time in which nobody asked says nothing, so it does not count.
    silent: Duration,
}

impl Connection {
    /// Gives a request the time that is left of `limit`, or does not start it
    /// when none is.
    fn ask<T>(
        &self,
        slug: &Slug,
        limit: Duration,
        ask: impl FnOnce(Duration) -> Result<T, String>,
    ) -> Result<T, String> {
        let (before, started) = {
            let line = self.0.lock().unwrap();
            (line.silent, Instant::now())
        };
        let left = limit.saturating_sub(before);
        if left.is_zero() {
            return Err(TOO_SLOW.into());
        }
        let answer = ask(left);

        let mut line = self.0.lock().unwrap();
        match &answer {
            // Not a sign of life: whether another error came from GitHub or
            // from `gh` is not known.
            Err(why) if *why != cannot_see(slug) => {
                let silent = match line.heard {
                    Some(heard) if heard >= started => heard.elapsed(),
                    _ => before + started.elapsed(),
                };
                line.silent = line.silent.max(silent);
            }
            _ => *line = Line { heard: Some(Instant::now()), silent: Duration::ZERO },
        }
        answer
    }
}

/// Recently merged pull requests of the repository at `repo`. Empty when its
/// remote is not on GitHub.
pub fn merged(repo: &Path, connection: &Connection) -> Result<Vec<Merged>, String> {
    let git = Git::open(repo).map_err(|error| cannot_ask(&error))?;
    // From a fork, pull requests go to the original or stay in the fork.
    let mut slugs: Vec<Slug> = ["origin", "upstream"]
        .into_iter()
        .filter_map(|remote| Slug::parse(&git.remote_url(remote)?))
        .collect();
    slugs.dedup();
    if slugs.is_empty() {
        return Ok(Vec::new());
    }
    let gh = find_program("gh").ok_or_else(|| cannot_ask("gh is not installed"))?;
    let answers: Vec<_> = slugs.iter().map(|slug| ask(&gh, slug, connection)).collect();
    // One of them can be private. The other still tells the truth.
    if answers.iter().all(Result::is_err) {
        return answers.into_iter().next().unwrap_or_else(|| Ok(Vec::new()));
    }
    Ok(answers.into_iter().flatten().flatten().collect())
}

fn cannot_ask(why: &str) -> String {
    format!("Could not ask GitHub about merged pull requests: {why}")
}

fn ask(gh: &Path, slug: &Slug, connection: &Connection) -> Result<Vec<Merged>, String> {
    let answer = connection.ask(slug, TIME_LIMIT, |limit| {
        let output = command::run(question(gh, slug), limit).map_err(no_answer)?;
        answer(&output, slug)
    });
    answer.map_err(|why| cannot_ask(&why))
}

fn no_answer(failure: Failure) -> String {
    match failure {
        Failure::TookTooLong(_) => TOO_SLOW.into(),
        other => other.about("gh"),
    }
}

fn cannot_see(slug: &Slug) -> String {
    format!("this account cannot see {}/{}", slug.owner, slug.name)
}

fn question(gh: &Path, slug: &Slug) -> Command {
    let mut command = Command::new(gh);
    command
        // The host and repository are spelled out, so nothing is guessed from
        // a folder or the environment.
        .args(["api", "graphql", "--hostname", "github.com"])
        .args(["-f", &format!("query={QUERY}")])
        .args(["-f", &format!("owner={}", slug.owner)])
        .args(["-f", &format!("name={}", slug.name)])
        .current_dir(std::env::temp_dir())
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_NO_EXTENSION_UPDATE_NOTIFIER", "1")
        .env("GH_TELEMETRY", "false")
        .env("DO_NOT_TRACK", "1")
        .env("NO_COLOR", "1");
    // These add requests, colours or more to the answer.
    for name in ["GH_DEBUG", "DEBUG", "GH_FORCE_TTY", "CLICOLOR_FORCE"] {
        command.env_remove(name);
    }
    command
}

/// Never repeats what `gh` printed: it could hold something private.
fn answer(output: &Output, slug: &Slug) -> Result<Vec<Merged>, String> {
    if output.status.success() {
        return parse(&output.stdout);
    }
    Err(explain(output.status.code(), &String::from_utf8_lossy(&output.stderr), slug))
}

fn explain(code: Option<i32>, stderr: &str, slug: &Slug) -> String {
    let has = |signs: &[&str]| signs.iter().any(|sign| stderr.contains(sign));
    // Has its own exit code, except when the sign-in has expired.
    if code == Some(4) || has(&["gh auth login", "HTTP 401", "Bad credentials"]) {
        return "gh is not signed in. Run \"gh auth login\"".into();
    }
    if has(&["error connecting to", "no such host", "dial tcp", "connection refused"]) {
        return "GitHub could not be reached".into();
    }
    if has(&["rate limit"]) {
        return "GitHub was asked too often. Try again later".into();
    }
    if has(&["Could not resolve to a Repository", "HTTP 404", "SAML"]) {
        return cannot_see(slug);
    }
    format!("gh failed for {}/{}", slug.owner, slug.name)
}

/// A repository on github.com.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Slug {
    owner: String,
    name: String,
}

impl Slug {
    /// Reads every form of address that git takes.
    fn parse(url: &str) -> Option<Self> {
        let (host, path) = match url.split_once("://") {
            Some((scheme, rest)) => {
                let known = ["https", "http", "ssh", "git", "git+ssh", "ssh+git"];
                known.iter().find(|name| scheme.eq_ignore_ascii_case(name))?;
                rest.split_once('/')?
            }
            // "git@github.com:owner/name"
            None => url.split_once(':')?,
        };
        let host = host.rsplit('@').next()?;
        let host = host.split(':').next()?.to_ascii_lowercase();
        if !["github.com", "www.github.com", "ssh.github.com"].contains(&host.as_str()) {
            return None;
        }
        let mut parts = path.trim_matches('/').split('/');
        let (owner, name) = (parts.next()?, parts.next()?);
        let name = name.strip_suffix(".git").unwrap_or(name);
        let plain = |text: &str| {
            !text.is_empty()
                && text.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
        };
        (parts.next().is_none() && plain(owner) && plain(name))
            .then(|| Self { owner: owner.into(), name: name.into() })
    }
}

#[derive(Deserialize)]
struct Answer {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    repository: Repository,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    pull_requests: PullRequests,
}

#[derive(Deserialize)]
struct PullRequests {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    number: u64,
    title: String,
    url: String,
    merged_at: Option<String>,
    head_ref_name: String,
    head_ref_oid: String,
    base_ref_name: String,
    base_ref_oid: String,
}

fn parse(json: &[u8]) -> Result<Vec<Merged>, String> {
    let answer: Answer =
        serde_json::from_slice(json).map_err(|_| "the answer could not be read".to_owned())?;
    let nodes = answer.data.repository.pull_requests.nodes;
    Ok(nodes.into_iter().filter_map(Node::into_merged).collect())
}

impl Node {
    /// `None` for anything that is not what GitHub should say: the ids are
    /// given to git, and the address can be opened from the window.
    fn into_merged(self) -> Option<Merged> {
        let sound = is_commit_id(&self.head_ref_oid)
            && is_commit_id(&self.base_ref_oid)
            && self.url.starts_with("https://github.com/");
        sound.then_some(Merged {
            pull_request: PullRequest {
                number: self.number,
                title: self.title,
                url: self.url,
                merged_at: milliseconds(&self.merged_at?)?,
            },
            branch: self.head_ref_name,
            head: self.head_ref_oid.to_ascii_lowercase(),
            base_branch: self.base_ref_name,
            base: self.base_ref_oid.to_ascii_lowercase(),
        })
    }
}

/// "2026-07-01T09:30:00Z", the only form GitHub uses, since the Unix epoch.
fn milliseconds(time: &str) -> Option<i64> {
    let (date, clock) = time.strip_suffix('Z')?.split_once('T')?;
    let numbers = |text: &str, separator: char| -> Option<[i64; 3]> {
        let parts: Option<Vec<i64>> =
            text.split(separator).map(|part| part.parse::<u16>().ok().map(i64::from)).collect();
        parts?.try_into().ok()
    };
    let [year, month, day] = numbers(date, '-')?;
    let [hour, minute, second] = numbers(clock.split('.').next()?, ':')?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // Years that start in March, so that a leap day comes last.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day - 1;
    const DAYS_TO_1970: i64 = 719_468;
    Some((((days - DAYS_TO_1970) * 24 + hour) * 60 + minute) * 60_000 + second * 1000)
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;

    use super::*;
    use crate::in_parallel;

    fn slug() -> Slug {
        Slug { owner: "me".into(), name: "app".into() }
    }

    #[test]
    fn finds_the_repository_in_every_form_of_address() {
        for url in [
            "https://github.com/me/app.git",
            "https://github.com/me/app",
            "https://github.com/me/app/",
            "https://someone:secret@GitHub.com/me/app.git",
            "git@github.com:me/app.git",
            "github.com:me/app",
            "org-12345@github.com:me/app.git",
            "ssh://git@github.com/me/app.git",
            "ssh://git@github.com:22/me/app.git",
            "ssh://git@ssh.github.com:443/me/app.git",
            "git://github.com/me/app.git",
        ] {
            assert_eq!(Slug::parse(url), Some(slug()), "{url}");
        }
        let dotted = Slug::parse("git@github.com:my-org/app.github.io.git").unwrap();
        assert_eq!((&*dotted.owner, &*dotted.name), ("my-org", "app.github.io"));
        for url in [
            "",
            "/home/me/app.git",
            "../app",
            r"C:\code\app",
            "https://gitlab.com/me/app.git",
            "https://github.com.example.com/me/app",
            "https://example.com/github.com/me/app",
            "git@github.com:app.git",
            "https://github.com/me/app/tree/main",
            "https://github.com/me/a b",
            "https://github.com/me/.git",
            "file://github.com/me/app",
        ] {
            assert_eq!(Slug::parse(url), None, "{url}");
        }
    }

    #[test]
    fn asks_without_prompts_and_names_the_repository() {
        let command = question(Path::new("gh"), &slug());
        let args: Vec<_> = command.get_args().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(args[..4], ["api", "graphql", "--hostname", "github.com"]);
        assert!(args.contains(&"owner=me") && args.contains(&"name=app"));
        assert!(!QUERY.contains(['"', '\n']));
        let set = |name: &str| command.get_envs().find(|(key, _)| *key == name).unwrap().1;
        assert_eq!(set("GH_PROMPT_DISABLED").unwrap(), "1");
        assert_eq!(set("GH_NO_UPDATE_NOTIFIER").unwrap(), "1");
        assert_eq!(set("GH_DEBUG"), None);
    }

    #[test]
    fn explains_failures_without_repeating_them() {
        let say = |code, stderr| explain(Some(code), stderr, &slug());
        let signed_out = "gh is not signed in. Run \"gh auth login\"";
        assert_eq!(say(4, "To get started with GitHub CLI, run: gh auth login"), signed_out);
        assert_eq!(say(1, "gh: Bad credentials (HTTP 401)"), signed_out);
        assert_eq!(
            say(1, "error connecting to api.github.com\ncheck your internet connection"),
            "GitHub could not be reached"
        );
        assert_eq!(
            say(1, "gh: Could not resolve to a Repository with the name 'me/app'."),
            "this account cannot see me/app"
        );
        assert_eq!(say(1, "Authorization: token gho_secret"), "gh failed for me/app");
        assert_eq!(no_answer(Failure::TookTooLong(TIME_LIMIT)), "it took too long to answer");
        assert_eq!(no_answer(Failure::NotInstalled), "gh is not installed");
    }

    const LIMIT: Duration = Duration::from_millis(1500);

    /// Asks `count` times, a few at a time, as a scan does. Gives back the
    /// answers, how many requests were started and how long all of it took.
    fn ask_many(
        count: usize,
        ask: impl Fn(usize, Duration) -> Result<(), String> + Sync,
    ) -> (Vec<Result<(), String>>, usize, Duration) {
        let connection = Connection::default();
        let asked = Mutex::new(0);
        let started = Instant::now();
        let answers = in_parallel(&(0..count).collect::<Vec<_>>(), |at| {
            connection.ask(&slug(), LIMIT, |limit| {
                *asked.lock().unwrap() += 1;
                ask(*at, limit)
            })
        });
        (answers, asked.into_inner().unwrap(), started.elapsed())
    }

    fn hang(limit: Duration) -> Result<(), String> {
        sleep(limit);
        Err(TOO_SLOW.into())
    }

    #[test]
    fn a_lost_connection_costs_one_time_limit() {
        let (answers, asked, took) = ask_many(100, |_, limit| hang(limit));
        assert!(answers.iter().all(|answer| *answer == Err(TOO_SLOW.into())));
        assert!(asked < 50 && took < LIMIT * 2, "{asked} in {took:?}");

        // Some answers arrive at different times, then nothing.
        let (answers, asked, took) = ask_many(100, |at, limit| match at {
            0..30 => {
                sleep(Duration::from_millis(at as u64 * 5));
                Ok(())
            }
            _ => hang(limit),
        });
        assert!(answers[..30].iter().all(Result::is_ok));
        assert!(asked < 90 && took < LIMIT * 2, "{asked} in {took:?}");
    }

    #[test]
    fn one_slow_answer_does_not_stop_the_others() {
        let (answers, asked, _) = ask_many(200, |at, limit| match at {
            0 => hang(limit),
            _ => {
                sleep(LIMIT / 20);
                Ok(())
            }
        });
        assert_eq!((asked, &answers[0]), (200, &Err(TOO_SLOW.into())));
        assert!(answers[1..].iter().all(Result::is_ok));
    }

    #[test]
    fn only_time_spent_waiting_in_vain_counts_as_silence() {
        let connection = Connection::default();
        // How long each of these requests was given.
        let ask = |wait: Duration, answer: Result<(), String>| {
            let mut given = Duration::ZERO;
            let _ = connection.ask(&slug(), LIMIT, |limit| {
                given = limit;
                sleep(wait);
                answer
            });
            given
        };
        let fails = || Err("gh failed for me/app".to_owned());
        ask(Duration::ZERO, fails());
        // Nobody asks while the scan does something else.
        sleep(LIMIT);
        for answer in [Ok(()), Err(cannot_see(&slug()))] {
            assert!(ask(LIMIT / 2, fails()) > LIMIT / 2);
            assert!(ask(Duration::ZERO, answer) <= LIMIT / 2);
            // Both of these came from GitHub.
            assert_eq!(ask(Duration::ZERO, Ok(())), LIMIT);
        }
    }

    #[test]
    fn reads_the_answer() {
        let (head, base) = ("a".repeat(40), "b".repeat(40));
        let node = |url: &str, head: &str, merged: &str| {
            format!(
                r#"{{"number":12,"title":"Fix login","url":"{url}","mergedAt":{merged},
                "headRefName":"fix","headRefOid":"{head}","baseRefName":"main","baseRefOid":"{base}"}}"#
            )
        };
        let good = "https://github.com/me/app/pull/12";
        let time = r#""2026-07-01T09:30:05Z""#;
        let nodes = [
            node(good, &head, time),
            node(good, "--output=x", time),
            node("javascript:alert(1)", &head, time),
            node(good, &head, "null"),
        ];
        let json = format!(
            r#"{{"data":{{"repository":{{"pullRequests":{{"nodes":[{}]}}}}}}}}"#,
            nodes.join(",")
        );
        let found = parse(json.as_bytes()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pull_request.number, 12);
        assert_eq!(found[0].pull_request.merged_at, 1_782_898_205_000);
        assert_eq!((&found[0].branch, &found[0].head), (&"fix".into(), &head));
        assert_eq!((&found[0].base_branch, &found[0].base), (&"main".into(), &base));
        assert!(parse(b"{\"data\":{\"repository\":null}}").is_err());
        assert!(parse(b"not json").is_err());
    }

    #[test]
    fn reads_times() {
        assert_eq!(milliseconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(milliseconds("2000-02-29T12:00:00Z"), Some(951_825_600_000));
        assert_eq!(milliseconds("2024-12-31T23:59:59Z"), Some(1_735_689_599_000));
        for bad in ["", "2026-07-01", "2026-13-01T00:00:00Z", "2026-07-01T09:30:00+02:00"] {
            assert_eq!(milliseconds(bad), None, "{bad}");
        }
    }
}
