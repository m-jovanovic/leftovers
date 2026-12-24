//! Reads the process list and the sockets. All system differences live here.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    io::ErrorKind,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
};

use listeners::{Listener, Protocol, SocketState};
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

use super::{RawProcess, Snapshot};
use crate::{
    model::{Agent, Port},
    paths,
};

pub fn snapshot() -> Snapshot {
    let mut warnings = Vec::new();
    let mut sockets = read_sockets(&mut warnings);

    let mut system = match System::new() {
        Ok(system) => system,
        Err(error) => {
            warnings.push(format!("Could not list the running processes: {error}"));
            return Snapshot { warnings, ..Snapshot::default() };
        }
    };
    let wanted = ProcessRefreshKind::nothing()
        // Otherwise Linux lists every thread as a process.
        .without_tasks()
        .with_memory()
        .with_cmd(UpdateKind::Always)
        .with_cwd(UpdateKind::Always)
        .with_environ(UpdateKind::Always)
        .with_exe(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, wanted);
    if system.processes().is_empty() {
        warnings.push("Could not list the running processes".to_owned());
    }

    let own_pid = std::process::id();
    let mut folders: HashMap<PathBuf, (PathBuf, bool)> = HashMap::new();
    let mut processes: Vec<RawProcess> = system
        .processes()
        .values()
        .filter(|process| {
            process.pid().as_u32() != own_pid
                && process.thread_kind().is_none()
                && !matches!(process.status(), ProcessStatus::Zombie | ProcessStatus::Dead)
        })
        .map(|process| {
            let pid = process.pid().as_u32();
            let folder = process.cwd().filter(|cwd| !cwd.as_os_str().is_empty()).map(|cwd| {
                folders.entry(cwd.to_owned()).or_insert_with(|| resolve_cwd(cwd)).clone()
            });
            let mut ports = sockets.ports.remove(&pid).unwrap_or_default();
            ports.sort_by_key(|port| port.port);
            let (args, moved) = match process.cmd() {
                cmd if cfg!(target_os = "macos") => cmd.split_at(args_before_environment(cmd)),
                cmd => (cmd, &[][..]),
            };
            let environment = || process.environ().iter().chain(moved);
            RawProcess {
                pid,
                parent_pid: process.parent().map(|parent| parent.as_u32()),
                name: process.name().to_string_lossy().into_owned(),
                exe: process.exe().filter(|exe| !exe.as_os_str().is_empty()).map(Path::to_owned),
                args: args.iter().map(|arg| arg.to_string_lossy().into_owned()).collect(),
                // Only processes with a folder can become rows.
                sockets_known: sockets.known && folder.is_some() && system::shows_sockets(process),
                service: system::is_service(process.pid().as_u32(), environment()),
                agent_mark: agent_mark(environment()),
                cwd_missing: folder.as_ref().is_some_and(|(_, missing)| *missing),
                cwd: folder.map(|(path, _)| path),
                started_at: start_time(process.start_time()),
                memory_bytes: process.memory(),
                ports,
            }
        })
        .collect();
    processes.sort_by_key(|process| process.pid);

    let mut scanner_ancestors = Vec::new();
    let mut current = sysinfo::Pid::from_u32(own_pid);
    while let Some(process) = system.process(current)
        && let Some(parent) = process.parent()
        && !scanner_ancestors.contains(&parent.as_u32())
        // A newer process got the pid of the one that has exited.
        && system.process(parent).is_some_and(|other| other.start_time() <= process.start_time())
    {
        scanner_ancestors.push(parent.as_u32());
        current = parent;
    }

    Snapshot {
        processes,
        warnings,
        parents_outlive_exit: cfg!(windows),
        counts_connections: sockets.counted,
        scanner_ancestors,
    }
}

/// Seconds to milliseconds. `None` when the system gave nothing usable: zero,
/// or on Linux the time since boot if the time of boot is unreadable.
fn start_time(seconds: u64) -> Option<i64> {
    const YEAR_2001: u64 = 1_000_000_000;
    (seconds > YEAR_2001).then(|| i64::try_from(seconds).ok()?.checked_mul(1000)).flatten()
}

/// The normalized folder, and whether it has been deleted.
fn resolve_cwd(cwd: &Path) -> (PathBuf, bool) {
    // Linux marks a deleted folder; a new one may have taken its place since.
    if let Some(deleted) = system::without_deleted_mark(cwd) {
        return (paths::normalize(&deleted), true);
    }
    (paths::normalize(cwd), !system::MARKS_DELETED_FOLDERS && is_gone(cwd))
}

/// True only when the folder is certainly gone. A folder we may not look into
/// or a drive that is not connected proves nothing.
fn is_gone(path: &Path) -> bool {
    let missing = |path: &Path| {
        path.symlink_metadata().is_err_and(|error| error.kind() == ErrorKind::NotFound)
    };
    let mut above: Vec<&Path> = path.ancestors().collect();
    above.reverse();
    // macOS mounts other drives at `/Volumes/<name>`.
    let drive = if path.starts_with("/Volumes") { above.get(2) } else { above.first() };
    missing(path) && drive.is_some_and(|drive| drive.symlink_metadata().is_ok())
}

/// Agents mark the environment of the commands they run. Only the names are
/// looked at, and nothing of the environment is kept.
fn agent_mark<'a>(environment: impl Iterator<Item = &'a OsString>) -> Option<Agent> {
    let mut found = None;
    for entry in environment {
        let entry = entry.to_string_lossy();
        let agent = match entry.split('=').next().unwrap_or_default() {
            "CLAUDECODE" => Agent::ClaudeCode,
            "CODEX_SANDBOX" | "CODEX_SANDBOX_NETWORK_DISABLED" | "CODEX_THREAD_ID" => Agent::Codex,
            "CURSOR_AGENT" => Agent::Cursor,
            _ => continue,
        };
        if found.is_some_and(|other| other != agent) {
            // One agent ran another; which one started this is unclear.
            return None;
        }
        found = Some(agent);
    }
    found
}

/// launchd names the job in its environment. Apps get `application.<name>`
/// and terminals pass on `0`. `None` when the environment is hidden, as it is
/// for programs that come with macOS, such as `/bin/bash`.
#[cfg_attr(all(target_os = "linux", not(test)), expect(dead_code))]
fn is_launchd_job<'a>(environment: impl Iterator<Item = &'a OsString>) -> Option<bool> {
    let mut readable = false;
    for entry in environment {
        let entry = entry.to_string_lossy();
        if let Some(name) = entry.strip_prefix("XPC_SERVICE_NAME=") {
            return Some(!name.is_empty() && name != "0" && !name.starts_with("application."));
        }
        readable |= entry.starts_with("PATH=");
    }
    readable.then_some(false)
}

/// How many of these are really arguments. On macOS the environment follows
/// them in memory, and `sysinfo` counts only words that are not empty. A
/// program that blanks its arguments to write a title there, as npm does,
/// then seems to have its first variables, secrets and all, as arguments.
/// Dropping a real `CC=gcc` at the end is the lesser evil.
fn args_before_environment(args: &[OsString]) -> usize {
    let is_variable = |index: usize, arg: &OsString| {
        let arg = arg.to_string_lossy();
        let Some((name, _)) = arg.split_once('=') else { return false };
        // The first is only one when the whole title is empty.
        let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        !name.is_empty()
            && !name.starts_with(['-', '/', '.'])
            && !name.contains(char::is_whitespace)
            && !name.contains("://")
            && (index > 0 || plain)
    };
    let variables =
        args.iter().enumerate().rev().take_while(|(index, arg)| is_variable(*index, arg)).count();
    args.len() - variables
}

#[derive(Default)]
struct Sockets {
    /// Listening TCP ports by process.
    ports: HashMap<u32, Vec<Port>>,
    known: bool,
    counted: bool,
}

fn read_sockets(warnings: &mut Vec<String>) -> Sockets {
    let all: HashSet<Listener> = match listeners::get_all() {
        Ok(all) => all,
        Err(error) => {
            warnings.push(format!("Could not read open ports: {error}"));
            return Sockets::default();
        }
    };
    let tcp = |wanted: SocketState| {
        all.iter().filter(move |socket| socket.protocol == Protocol::TCP && socket.state == wanted)
    };
    let listening: Vec<(u32, SocketAddr)> =
        tcp(SocketState::Listen).map(|socket| (socket.process.pid, socket.socket)).collect();
    if cfg!(windows) && listening.is_empty() {
        // Windows itself always listens; `listeners` hides the failure.
        warnings.push("Could not read open ports".to_owned());
        return Sockets::default();
    }

    // `listeners` knows no remote addresses, so connections to the same local
    // address look like one. Linux has a list to count them in.
    let counted = system::established();
    let known = match &counted {
        Some(Err(error)) => {
            warnings.push(format!("Could not read open connections: {error}"));
            false
        }
        _ => true,
    };
    let counts_connections = matches!(counted, Some(Ok(_)));
    let established = match counted {
        Some(counted) => counted.unwrap_or_default(),
        None => {
            let distinct: HashSet<SocketAddr> =
                tcp(SocketState::Established).map(|socket| socket.socket).collect();
            distinct.into_iter().collect()
        }
    };
    Sockets { ports: ports(&listening, &established), known, counted: counts_connections }
}

/// Joins listening sockets with the connections made to them.
fn ports(listening: &[(u32, SocketAddr)], established: &[SocketAddr]) -> HashMap<u32, Vec<Port>> {
    let addresses: HashSet<SocketAddr> = listening.iter().map(|(_, address)| *address).collect();
    let mut connections: HashMap<SocketAddr, u32> = HashMap::new();
    for connection in established {
        let ip = connection.ip().to_canonical();
        // Two programs can share a port number on different addresses. The
        // most specific one gets the connection.
        let fit = |listener: &SocketAddr| match listener.ip().to_canonical() {
            own if own == ip => Some(3),
            IpAddr::V4(own) if own.is_unspecified() && ip.is_ipv4() => Some(2),
            IpAddr::V6(own) if own.is_unspecified() => Some(1),
            _ => None,
        };
        let best = addresses
            .iter()
            .filter(|listener| listener.port() == connection.port())
            .filter_map(|listener| Some((fit(listener)?, listener)))
            .max_by_key(|(fit, _)| *fit);
        if let Some((_, listener)) = best {
            *connections.entry(*listener).or_default() += 1;
        }
    }

    let mut by_process: HashMap<u32, Vec<Port>> = HashMap::new();
    let mut seen = HashSet::new();
    for (pid, address) in listening.iter().filter(|entry| seen.insert(**entry)) {
        let exposed = !address.ip().to_canonical().is_loopback();
        let connections = connections.get(address).copied().unwrap_or(0);
        let ports = by_process.entry(*pid).or_default();
        match ports.iter_mut().find(|port| port.port == address.port()) {
            Some(port) => {
                port.exposed |= exposed;
                port.connections += connections;
            }
            None => ports.push(Port { port: address.port(), pid: *pid, exposed, connections }),
        }
    }
    by_process
}

#[cfg(target_os = "linux")]
mod system {
    use std::{
        ffi::{OsStr, OsString},
        fs,
        net::{Ipv4Addr, Ipv6Addr, SocketAddr},
        os::unix::ffi::OsStrExt,
        path::{Path, PathBuf},
    };

    pub const MARKS_DELETED_FOLDERS: bool = true;

    pub fn without_deleted_mark(cwd: &Path) -> Option<PathBuf> {
        let path = cwd.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
        // A folder may really be called that.
        (!cwd.exists()).then(|| PathBuf::from(OsStr::from_bytes(path)))
    }

    /// Other users' files are closed to us, and a process in a network of its
    /// own, as in a container, has sockets that are not in our list.
    pub fn shows_sockets(process: &sysinfo::Process) -> bool {
        let network = |pid: &str| fs::read_link(format!("/proc/{pid}/ns/net")).ok();
        process.open_files().is_some()
            && network(&process.pid().to_string()).is_some_and(|own| Some(own) == network("self"))
    }

    pub fn is_service<'a>(pid: u32, _: impl Iterator<Item = &'a OsString>) -> Option<bool> {
        let groups = fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
        Some(groups.lines().any(is_service_group))
    }

    /// `0::/system.slice/app.service`. A login session is
    /// `/user.slice/user-1000.slice/session-2.scope`, and a container has a
    /// scope or folder named after its runtime.
    pub(super) fn is_service_group(line: &str) -> bool {
        let mut parts = line.splitn(3, ':').skip(1);
        let (Some(controllers), Some(path)) = (parts.next(), parts.next()) else { return false };
        if !controllers.is_empty() && controllers != "name=systemd" {
            return false;
        }
        let last = path.rsplit('/').next().unwrap_or_default();
        last.ends_with(".service") && !last.starts_with("user@")
            || ["docker-", "libpod-", "cri-containerd-", "crio-"]
                .iter()
                .any(|p| last.starts_with(p))
            || ["/docker/", "/kubepods", "/lxc/"].iter().any(|part| path.contains(part))
    }

    /// The local address of every open connection, or why that failed.
    pub fn established() -> Option<Result<Vec<SocketAddr>, std::io::Error>> {
        let read = || {
            let mut found = parse_table(&fs::read_to_string("/proc/net/tcp")?);
            // Missing when IPv6 is turned off.
            match fs::read_to_string("/proc/net/tcp6") {
                Ok(table) => found.extend(parse_table(&table)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
            Ok(found)
        };
        Some(read())
    }

    pub(super) fn parse_table(table: &str) -> Vec<SocketAddr> {
        const ESTABLISHED: &str = "01";
        table
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace().skip(1);
                let local = fields.next()?;
                (fields.nth(1)? == ESTABLISHED).then(|| parse_address(local))?
            })
            .collect()
    }

    /// `0100007F:1F90`: words in the machine's byte order, then the port.
    fn parse_address(text: &str) -> Option<SocketAddr> {
        let (ip, port) = text.split_once(':')?;
        let port = u16::from_str_radix(port, 16).ok()?;
        let word =
            |at: usize| Some(u32::from_str_radix(ip.get(at..at + 8)?, 16).ok()?.to_ne_bytes());
        match ip.len() {
            8 => Some((Ipv4Addr::from(word(0)?), port).into()),
            32 => {
                let mut bytes = [0; 16];
                for (i, chunk) in bytes.chunks_mut(4).enumerate() {
                    chunk.copy_from_slice(&word(i * 8)?);
                }
                Some((Ipv6Addr::from(bytes), port).into())
            }
            _ => None,
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod system {
    use std::{
        ffi::OsString,
        net::SocketAddr,
        path::{Path, PathBuf},
    };

    pub const MARKS_DELETED_FOLDERS: bool = false;

    pub fn without_deleted_mark(_cwd: &Path) -> Option<PathBuf> {
        None
    }

    /// macOS lists open files only for our own processes, and answers "none"
    /// for others. Windows has one list for all sockets.
    pub fn shows_sockets(process: &sysinfo::Process) -> bool {
        cfg!(windows) || process.open_files().is_some_and(|count| count > 0)
    }

    pub fn is_service<'a>(
        _pid: u32,
        environment: impl Iterator<Item = &'a OsString>,
    ) -> Option<bool> {
        // On Windows a service has a living parent that says so.
        if cfg!(windows) { Some(false) } else { super::is_launchd_job(environment) }
    }

    pub fn established() -> Option<Result<Vec<SocketAddr>, std::io::Error>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    fn port(port: u16, pid: u32, exposed: bool, connections: u32) -> Port {
        Port { port, pid, exposed, connections }
    }

    #[test]
    fn a_port_on_both_protocols_is_one_row() {
        let found = ports(
            &[(7, address("127.0.0.1:3000")), (7, address("[::1]:3000")), (7, address("[::]:80"))],
            &[address("127.0.0.1:3000"), address("[::1]:3000"), address("127.0.0.1:51000")],
        );
        assert_eq!(found[&7], [port(3000, 7, false, 2), port(80, 7, true, 0)]);
    }

    #[test]
    fn a_connection_goes_to_the_program_it_reached() {
        // Two dev servers on "localhost:5173", one for each protocol.
        let found = ports(
            &[(1, address("127.0.0.1:5173")), (2, address("[::]:5173"))],
            &[address("[::1]:5173"), address("[::ffff:127.0.0.1]:5173"), address("[::1]:5173")],
        );
        assert_eq!(found[&1], [port(5173, 1, false, 1)]);
        assert_eq!(found[&2], [port(5173, 2, true, 2)]);
    }

    #[test]
    fn a_mapped_loopback_address_is_not_exposed() {
        let found =
            ports(&[(1, address("[::ffff:127.0.0.1]:80")), (2, address("10.0.0.5:81"))], &[]);
        assert!(!found[&1][0].exposed);
        assert!(found[&2][0].exposed);
    }

    #[test]
    fn the_start_time_must_make_sense() {
        assert_eq!(start_time(1_780_000_000), Some(1_780_000_000_000));
        assert_eq!(start_time(0), None);
        assert_eq!(start_time(5_000), None);
        assert_eq!(start_time(u64::MAX), None);
    }

    #[test]
    fn only_a_certain_answer_counts_as_gone() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_gone(dir.path()));
        assert!(is_gone(&dir.path().join("gone")));
        assert!(!is_gone(Path::new("no-root/gone")));
        assert!(!is_gone(Path::new("/Volumes/not-connected/app")));
    }

    #[test]
    fn finds_the_mark_of_one_agent() {
        let mark = |entries: &[&str]| {
            agent_mark(entries.iter().map(OsString::from).collect::<Vec<_>>().iter())
        };
        assert_eq!(mark(&["PATH=/bin", "CLAUDECODE=1"]), Some(Agent::ClaudeCode));
        assert_eq!(mark(&["CLAUDECODE=1", "CODEX_SANDBOX=seatbelt"]), None);
        assert_eq!(mark(&["NOTE=CLAUDECODE=1"]), None);
        assert_eq!(mark(&["CURSOR_AGENT=1"]), Some(Agent::Cursor));
        assert_eq!(mark(&["CODEX_THREAD_ID=1"]), Some(Agent::Codex));
    }

    #[test]
    fn a_hidden_environment_may_be_that_of_a_service() {
        let job = |entries: &[&str]| {
            is_launchd_job(entries.iter().map(OsString::from).collect::<Vec<_>>().iter())
        };
        assert_eq!(job(&["PATH=/bin", "XPC_SERVICE_NAME=homebrew.mxcl.redis"]), Some(true));
        assert_eq!(job(&["PATH=/bin", "XPC_SERVICE_NAME=0"]), Some(false));
        let app = "XPC_SERVICE_NAME=application.com.googlecode.iterm2.1.2";
        assert_eq!(job(&[app, "PATH=/bin"]), Some(false));
        // Over SSH there is no name.
        assert_eq!(job(&["PATH=/bin"]), Some(false));
        assert_eq!(job(&[]), None);
        assert_eq!(job(&["ptr_munge=", "main_stack="]), None);
    }

    #[test]
    fn the_environment_is_not_taken_for_arguments() {
        // What `sysinfo` makes of a macOS process that has written a title.
        let kept = |args: &[&str]| {
            args_before_environment(&args.iter().map(OsString::from).collect::<Vec<_>>())
        };
        assert_eq!(kept(&["npm run dev", "SHELL=/bin/zsh", "DATABASE=me hunter2"]), 1);
        assert_eq!(kept(&["claude", "npm_config_//registry.npmjs.org/:_authToken=abc"]), 1);
        assert_eq!(kept(&["SHELL=/bin/zsh", "HOME=/Users/me"]), 0);
        // Real arguments.
        assert_eq!(kept(&["cross-env", "NODE_ENV=dev", "vite"]), 3);
        assert_eq!(kept(&["api", "--urls=http://localhost:80"]), 2);
        assert_eq!(kept(&["open", "http://localhost/?a=b"]), 2);
        assert_eq!(kept(&["psql", "select a = b"]), 2);
        assert_eq!(kept(&["node", "server.js"]), 2);
        assert_eq!(kept(&[]), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn reads_the_connection_table() {
        let table = "  sl  local_address rem_address   st tx_queue rx_queue\n\
             0: 0100007F:1435 00000000:0000 0A 00000000:00000000\n\
             1: 0100007F:1435 0100007F:C350 01 00000000:00000000\n\
             2: 0000000000000000FFFF00000100007F:1435 0:0 01 00000000:00000000\n\
             3: 00000000000000000000000001000000:1435 0:0 01 00000000:00000000\n\
             4: broken\n\
             5: 7F:1435 0:0 01 00000000:00000000\n";
        let expected =
            ["127.0.0.1:5173", "[::ffff:127.0.0.1]:5173", "[::1]:5173"].map(address).to_vec();
        assert_eq!(system::parse_table(table), expected);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tells_services_from_sessions() {
        for (line, service) in [
            ("0::/system.slice/my-app.service", true),
            ("0::/user.slice/user-1000.slice/user@1000.service/app.slice/my-app.service", true),
            ("1:name=systemd:/system.slice/my-app.service", true),
            ("0::/system.slice/docker-0123abcd.scope", true),
            ("0::/user.slice/user-1000.slice/session-2.scope", false),
            ("0::/user.slice/user-1000.slice/user@1000.service/app.slice/vte-spawn-1.scope", false),
            ("0::/user.slice/user-1000.slice/user@1000.service", false),
            ("8:pids:/system.slice/my-app.service", false),
            ("0::/", false),
        ] {
            assert_eq!(system::is_service_group(line), service, "{line}");
        }
    }
}
