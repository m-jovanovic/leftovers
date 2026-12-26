//! Asks the `docker` command, with subcommands that only read. Never starts
//! an engine and never talks to one on another machine.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};

use serde_json::Value;

use super::{Snapshot, inspect};
use crate::{
    command::{self, Failure, Output, find_program},
    in_parallel,
};

/// The command waits forever for an engine that is stuck.
const TIME_LIMIT: Duration = Duration::from_secs(10);

/// Adding up what is in the volumes takes long on a slow disk.
const MEASURE_LIMIT: Duration = Duration::from_secs(5 * 60);

/// Windows allows about 32,000 characters in a command.
const MAX_ARGUMENTS: usize = 16_000;

/// `inspect` asks the engine about one name after the other. So many names go
/// to several commands at the same time.
const MAX_NAMES: usize = 50;

/// Why there is nothing to show. `None` when that is normal: Docker is not
/// installed, or not running.
type Stop = Option<String>;

/// All containers, and all volumes or only the ones with these names.
pub fn read(only: Option<&[String]>) -> Result<Snapshot, Stop> {
    let engine = Engine::connect()?;
    // Volumes first: one made in between is then not listed at all, instead
    // of without the container that uses it.
    let volumes = match only {
        Some(names) => names.to_vec(),
        None => engine.list(&["volume", "ls", "-q"])?,
    };
    let containers = engine.list(&["ps", "-aq", "--no-trunc"])?;

    let mut found = Snapshot { host: engine.host.clone(), ..Snapshot::default() };
    let (containers, volumes) = thread::scope(|scope| {
        let containers =
            scope.spawn(|| engine.inspect("container", &containers, inspect::container));
        let volumes = engine.inspect("volume", &volumes, inspect::volume);
        (containers.join().unwrap(), volumes)
    });
    let (containers, all) = containers?;
    found.containers = containers;
    found.containers_missed = !all;
    let (volumes, all_volumes) = volumes?;
    found.volumes = volumes;
    if !all || !all_volumes {
        found.warnings.push("Some Docker containers or volumes could not be read.".into());
    }
    Ok(found)
}

/// How many bytes each volume takes, by name. Slow: Docker adds up their files.
/// Those that Docker says nothing about are left out.
pub fn volume_sizes() -> HashMap<String, u64> {
    let args = ["system", "df", "--verbose", "--format", "{{json .Volumes}}"];
    let answer = Engine::connect().and_then(|engine| engine.ask_for(&args, MEASURE_LIMIT));
    match answer {
        Ok(answer) if answer.status.success() => inspect::volume_sizes(&answer.stdout),
        // Podman and old versions of Docker cannot say.
        _ => HashMap::new(),
    }
}

struct Engine {
    program: PathBuf,
    /// Options that keep every question with the engine that was checked.
    options: Vec<String>,
    /// The engine that was checked. `None` for Podman, which needs none.
    host: Option<String>,
}

/// The host is given; these would only confuse a local socket.
const REDIRECTING: [&str; 4] = ["DOCKER_HOST", "DOCKER_CONTEXT", "DOCKER_TLS", "DOCKER_TLS_VERIFY"];

/// Keeps a command with the engine that was looked at, also when another
/// context is chosen in the meantime. `DOCKER_HOST` goes before any context.
pub fn stay_with(command: &mut Command, host: &str) {
    for name in REDIRECTING {
        command.env_remove(name);
    }
    command.env("DOCKER_HOST", host);
}

impl Engine {
    fn connect() -> Result<Self, Stop> {
        let program = find_program("docker").ok_or(None)?;
        let variable = |name| std::env::var(name).ok().filter(|value| !value.is_empty());
        let host = variable("DOCKER_HOST");
        if let Some(host) = &host {
            check_host(host)?;
        }
        let mut engine = Self { program, options: Vec::new(), host: None };

        // Podman can stand in for Docker. It needs no engine on Linux and
        // always uses a remote one elsewhere.
        let version = engine.ask(&["--version"])?;
        if !version.status.success() {
            return Err(None);
        }
        if String::from_utf8_lossy(&version.stdout).to_lowercase().contains("podman") {
            let elsewhere = ["CONTAINER_HOST", "CONTAINER_CONNECTION"];
            if !cfg!(target_os = "linux") || elsewhere.into_iter().any(|n| variable(n).is_some()) {
                return Err(Some(REMOTE.into()));
            }
            engine.options = vec!["--remote=false".into()];
            return Ok(engine);
        }

        let host = match host {
            Some(host) => host,
            None => {
                let format = "{{.Endpoints.docker.Host}}";
                let answer = engine.ask(&["context", "inspect", "--format", format])?;
                if !answer.status.success() {
                    return Err(explain(&answer.stderr));
                }
                String::from_utf8_lossy(&answer.stdout).trim().to_owned()
            }
        };
        check_host(&host)?;
        if would_start(&host) {
            return Err(None);
        }
        engine.options = vec!["--host".into(), host.clone()];
        engine.host = Some(host);
        Ok(engine)
    }

    fn ask(&self, args: &[&str]) -> Result<Output, Stop> {
        self.ask_for(args, TIME_LIMIT)
    }

    fn ask_for(&self, args: &[&str], limit: Duration) -> Result<Output, Stop> {
        let mut command = Command::new(&self.program);
        command.args(&self.options).args(args).env("DOCKER_CLI_HINTS", "false").env("LC_ALL", "C");
        if !self.options.is_empty() {
            for name in REDIRECTING {
                command.env_remove(name);
            }
        }
        command::run(command, limit).map_err(no_answer)
    }

    /// Ids or names, one per line.
    fn list(&self, args: &[&str]) -> Result<Vec<String>, Stop> {
        let answer = self.ask(args)?;
        if !answer.status.success() {
            return Err(explain(&answer.stderr));
        }
        let lines = String::from_utf8_lossy(&answer.stdout).into_owned();
        // Nothing that could be taken for an option.
        let is_name = |line: &&str| line.starts_with(|c: char| c.is_ascii_alphanumeric());
        Ok(lines.lines().map(str::trim).filter(is_name).map(str::to_owned).collect())
    }

    /// The details of each, and whether that is all of them. Those that were
    /// removed since they were listed do not count.
    fn inspect<T: Send>(
        &self,
        kind: &str,
        names: &[String],
        read: impl Fn(Value) -> Option<T> + Sync,
    ) -> Result<(Vec<T>, bool), Stop> {
        let answers = in_parallel(&batches(names, MAX_ARGUMENTS, MAX_NAMES), |some| {
            let mut args = vec![kind, "inspect"];
            args.extend(some.iter().map(String::as_str));
            // With one missing, it still prints the others.
            let answer = self.ask(&args)?;
            let details: Vec<Value> = serde_json::from_slice(&answer.stdout).unwrap_or_default();
            let found: Vec<T> = details.into_iter().filter_map(&read).collect();
            let errors = String::from_utf8_lossy(&answer.stderr).to_lowercase();
            let gone = errors.lines().filter(|line| line.contains("no such")).count();
            Ok::<_, Stop>((found, gone))
        });
        let (mut found, mut gone) = (Vec::new(), 0);
        for answer in answers {
            let (some, missing) = answer?;
            found.extend(some);
            gone += missing;
        }
        let all = found.len() + gone >= names.len();
        Ok((found, all))
    }
}

fn batches(names: &[String], limit: usize, most: usize) -> Vec<&[String]> {
    let mut batches = Vec::new();
    let (mut start, mut length) = (0, 0);
    for (index, name) in names.iter().enumerate() {
        if (length + name.len() + 1 > limit || index - start == most) && index > start {
            batches.push(&names[start..index]);
            (start, length) = (index, 0);
        }
        length += name.len() + 1;
    }
    if start < names.len() {
        batches.push(&names[start..]);
    }
    batches
}

const REMOTE: &str =
    "Docker is set to use another machine, so its containers and volumes are not shown.";

/// Only an engine on this machine will do, and only if it is there.
fn check_host(host: &str) -> Result<(), Stop> {
    if let Some(socket) = host.strip_prefix("unix://") {
        return if Path::new(socket).exists() { Ok(()) } else { Err(None) };
    }
    // A named pipe can be on another machine too.
    if host.replace('\\', "/").starts_with("npipe:////./") {
        return Ok(());
    }
    Err(Some(REMOTE.into()))
}

/// Whether the first question would start Docker: systemd can hold its socket
/// open while it is stopped.
fn would_start(host: &str) -> bool {
    if !cfg!(target_os = "linux")
        || !matches!(host, "unix:///var/run/docker.sock" | "unix:///run/docker.sock")
    {
        return false;
    }
    let Some(systemctl) = find_program("systemctl") else { return false };
    let mut command = Command::new(systemctl);
    command.args(["is-active", "docker.service", "docker.socket"]);
    command::run(command, TIME_LIMIT)
        .is_ok_and(|answer| waits_for_a_question(&String::from_utf8_lossy(&answer.stdout)))
}

/// Reads one state for the service and one for its socket.
fn waits_for_a_question(states: &str) -> bool {
    let mut states = states.lines().map(str::trim);
    matches!(states.next(), Some("inactive" | "failed")) && states.next() == Some("active")
}

fn no_answer(failure: Failure) -> Stop {
    match failure {
        Failure::NotInstalled => None,
        Failure::TookTooLong(limit) => Some(format!(
            "Docker did not answer within {} seconds, so its containers and volumes are not shown.",
            limit.as_secs()
        )),
        other => Some(format!("{}.", other.about("Docker"))),
    }
}

fn explain(stderr: &[u8]) -> Stop {
    let text = String::from_utf8_lossy(stderr);
    let lower = text.to_lowercase();
    if lower.contains("permission denied") || lower.contains("access is denied") {
        return Some(
            "No permission to use Docker, so its containers and volumes are not shown.".into(),
        );
    }
    let not_running = [
        "cannot connect to the docker daemon",
        "failed to connect to the docker api",
        "is the docker daemon running",
        "error during connect",
        "connection refused",
        "docker desktop is",
    ];
    if not_running.iter().any(|sign| lower.contains(sign)) {
        return None;
    }
    Some(match text.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(line) => format!("Docker could not be read. It says \"{line}\""),
        None => "Docker could not be read. It does not say why.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_talks_to_this_machine() {
        let remote = Err(Some(REMOTE.to_owned()));
        for host in [
            "tcp://localhost:2375",
            "ssh://me@server",
            "http://x",
            "npipe:////server/pipe/docker_engine",
            "",
        ] {
            assert_eq!(check_host(host), remote, "{host}");
        }
        assert_eq!(check_host("npipe:////./pipe/dockerDesktopLinuxEngine"), Ok(()));
        assert_eq!(check_host("unix:///no/such/docker.sock"), Err(None));
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(check_host(&format!("unix://{}", dir.path().display())), Ok(()));
    }

    #[test]
    fn a_command_stays_with_the_engine_that_was_checked() {
        let mut command = Command::new("docker");
        command.env("DOCKER_CONTEXT", "server").env("DOCKER_HOST", "ssh://me@server");
        stay_with(&mut command, "unix:///var/run/docker.sock");
        let set = |name: &str| command.get_envs().find(|(key, _)| *key == name).unwrap().1;
        assert_eq!(set("DOCKER_HOST").unwrap(), "unix:///var/run/docker.sock");
        assert_eq!(set("DOCKER_CONTEXT"), None);
        assert_eq!(set("DOCKER_TLS_VERIFY"), None);
    }

    #[test]
    fn a_stopped_engine_is_not_worth_a_warning() {
        for text in [
            "Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker \
             daemon running?",
            "failed to connect to the docker API at unix:///var/run/docker.sock; check if the \
             path is correct and if the daemon is running: dial unix /var/run/docker.sock: \
             connect: no such file or directory",
            "error during connect: Get \"http://%2F%2F.%2Fpipe%2FdockerDesktopLinuxEngine/v1.47/\
             containers/json\": open //./pipe/dockerDesktopLinuxEngine: The system cannot find \
             the file specified.",
        ] {
            assert_eq!(explain(text.as_bytes()), None, "{text}");
        }
        let denied = "permission denied while trying to connect to the docker API at \
                      unix:///var/run/docker.sock";
        assert!(explain(denied.as_bytes()).unwrap().starts_with("No permission"));
        assert!(explain(b"\ncontext not found\n").unwrap().ends_with("\"context not found\""));
        assert!(explain(b"").is_some());
    }

    #[test]
    fn says_when_docker_does_not_answer() {
        assert_eq!(no_answer(Failure::NotInstalled), None);
        let slow = no_answer(Failure::TookTooLong(TIME_LIMIT)).unwrap();
        assert!(slow.starts_with("Docker did not answer within 10 seconds"), "{slow}");
        let unreadable = no_answer(Failure::Unreadable);
        assert_eq!(unreadable.unwrap(), "Docker's answer could not be read.");
    }

    #[test]
    fn leaves_an_engine_asleep() {
        assert!(waits_for_a_question("inactive\nactive\n"));
        assert!(waits_for_a_question("failed\nactive\n"));
        for states in ["active\nactive\n", "inactive\ninactive\n", "activating\nactive\n", ""] {
            assert!(!waits_for_a_question(states), "{states}");
        }
    }

    #[test]
    fn long_lists_are_split() {
        let names: Vec<String> = (0..5).map(|n| n.to_string().repeat(9)).collect();
        let sizes = |limit, most| {
            batches(&names, limit, most).iter().map(|some| some.len()).collect::<Vec<_>>()
        };
        assert_eq!(sizes(20, 9), [2, 2, 1]);
        assert_eq!(sizes(1000, 9), [5]);
        assert_eq!(sizes(1000, 2), [2, 2, 1]);
        assert_eq!(sizes(1, 9), [1, 1, 1, 1, 1]);
        assert!(batches(&[], 20, 9).is_empty());
    }
}
