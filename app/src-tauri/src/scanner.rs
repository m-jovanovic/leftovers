//! Runs the `leftovers` command-line tool that ships next to the app and hands
//! its JSON on untouched.

use std::{
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use crate::settings::Settings;

const SCHEMA_VERSION: u64 = 1;
const TIME_LIMIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(20);

pub struct Scanner {
    program: PathBuf,
    time_limit: Duration,
    /// Held for a whole scan, so there is only ever one. Keeps the last result
    /// for the requests that were waiting for it.
    last: Mutex<Option<Finished>>,
    /// The running scan, so that quitting can stop it.
    child: Mutex<Option<Child>>,
    quitting: AtomicBool,
}

struct Finished {
    at: Instant,
    settings: Settings,
    result: Result<Value, String>,
}

impl Scanner {
    /// The scanner sits in the same folder as the app, on every system.
    pub fn beside_app() -> std::io::Result<Self> {
        let app = std::env::current_exe()?;
        let name = format!("leftovers{}", std::env::consts::EXE_SUFFIX);
        Ok(Self::new(app.with_file_name(name), TIME_LIMIT))
    }

    pub fn new(program: PathBuf, time_limit: Duration) -> Self {
        Self {
            program,
            time_limit,
            last: Mutex::new(None),
            child: Mutex::new(None),
            quitting: AtomicBool::new(false),
        }
    }

    /// Blocks until the scan is done. A request that arrives during a scan with
    /// the same settings gets that scan's result.
    pub fn scan(&self, settings: &Settings) -> Result<Value, String> {
        let asked = Instant::now();
        let mut last = lock(&self.last);
        if let Some(finished) = &*last
            && finished.at >= asked
            && finished.settings == *settings
        {
            return finished.result.clone();
        }
        let result = self.run(settings);
        *last = Some(Finished {
            at: Instant::now(),
            settings: settings.clone(),
            result: result.clone(),
        });
        result
    }

    /// Stops the running scan, if any, and starts no more. Only for when the
    /// app quits.
    pub fn stop(&self) {
        let mut slot = lock(&self.child);
        self.quitting.store(true, Ordering::Relaxed);
        if let Some(child) = &mut *slot {
            kill_tree(child);
        }
    }

    fn run(&self, settings: &Settings) -> Result<Value, String> {
        let deadline = Instant::now() + self.time_limit;
        // Held while the scanner starts, so that `stop` cannot miss it.
        let mut slot = lock(&self.child);
        if self.quitting.load(Ordering::Relaxed) {
            return Err("The scan was stopped.".into());
        }
        let mut child = self.command(settings).spawn().map_err(|error| {
            format!("Could not start the scanner at {}: {error}.", self.program.display())
        })?;
        let stdout = read_in_background(child.stdout.take());
        let stderr = read_in_background(child.stderr.take());
        *slot = Some(child);
        drop(slot);

        let status = loop {
            // Released between looks, so that `stop` gets its turn.
            let mut slot = lock(&self.child);
            let child = slot.as_mut().ok_or("The scan was stopped.")?;
            match child.try_wait() {
                Ok(Some(status)) => {
                    *slot = None;
                    break status;
                }
                Ok(None) if Instant::now() < deadline => {}
                outcome => {
                    kill_tree(child);
                    let _ = child.wait();
                    *slot = None;
                    return Err(match outcome {
                        Err(error) => format!("Lost track of the scanner: {error}."),
                        Ok(_) => self.too_slow(),
                    });
                }
            }
            drop(slot);
            thread::sleep(POLL);
        };

        // A program the scanner started may still hold the pipes open, so this
        // wait has a limit too.
        let output = |pipe: Receiver<Vec<u8>>| {
            let left = deadline.saturating_duration_since(Instant::now()).max(POLL);
            pipe.recv_timeout(left).map_err(|_| self.too_slow())
        };
        if !status.success() {
            let message = output(stderr).unwrap_or_default();
            let message = String::from_utf8_lossy(&message);
            return Err(match message.trim() {
                "" => format!("The scanner failed ({status})."),
                message => format!("The scanner failed: {message}"),
            });
        }
        parse(&output(stdout)?)
    }

    fn command(&self, settings: &Settings) -> Command {
        let mut command = Command::new(&self.program);
        command.arg("--json");
        for root in &settings.roots {
            command.arg("--root").arg(root);
        }
        command
            .args(["--worktree-idle-hours", &settings.worktree_idle_hours.to_string()])
            .args(["--process-age-hours", &settings.process_age_hours.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(path) = search_path() {
            command.env("PATH", path);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // A group of its own, for `kill_tree`.
            command.process_group(0);
        }
        #[cfg(windows)]
        hide_console(&mut command);
        command
    }

    fn too_slow(&self) -> String {
        format!(
            "The scan took longer than {} seconds, so it was stopped. Try fewer or smaller folders.",
            self.time_limit.as_secs()
        )
    }
}

/// Also ends the git commands that the scanner started, which would otherwise
/// stay behind. The scanner must not have been waited for yet: that keeps its
/// process id from being given to another program.
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: only sends a signal. `command` made the child lead its own group.
    unsafe {
        libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let mut taskkill = Command::new("taskkill");
        taskkill.args(["/F", "/T", "/PID", &child.id().to_string()]);
        hide_console(&mut taskkill);
        let _ = taskkill.stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
}

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

fn parse(output: &[u8]) -> Result<Value, String> {
    let report: Value = serde_json::from_slice(output)
        .map_err(|error| format!("The scanner's answer could not be read: {error}."))?;
    match report.get("schemaVersion").and_then(Value::as_u64) {
        Some(SCHEMA_VERSION) => Ok(report),
        Some(version) => Err(format!(
            "The scanner and the app are from different versions (format {version}, expected {SCHEMA_VERSION}). Reinstall Leftovers."
        )),
        None => Err("The scanner's answer has no format version. Reinstall Leftovers.".into()),
    }
}

/// Reading both pipes at once keeps the scanner from blocking on a full one.
fn read_in_background(pipe: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (sender, receiver) = channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = sender.send(bytes);
    });
    receiver
}

/// Apps opened from Finder get a bare PATH, where `git` is Apple's stand-in or
/// missing. Put the usual install folders in front. `None` leaves PATH alone.
///
/// Other shell variables, such as CODEX_HOME, are not recovered: that would
/// mean running the user's shell.
fn search_path() -> Option<OsString> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let mut folders: Vec<PathBuf> =
        ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin", "/run/current-system/sw/bin"]
            .map(PathBuf::from)
            .into();
    if let Some(home) = std::env::home_dir() {
        folders.push(home.join(".nix-profile/bin"));
    }
    folders.retain(|folder| folder.is_dir());
    extend_path(&folders, std::env::var_os("PATH"))
}

/// Folders already on the PATH keep their place.
fn extend_path(extra: &[PathBuf], current: Option<OsString>) -> Option<OsString> {
    let current: Vec<PathBuf> =
        current.iter().flat_map(|path| std::env::split_paths(path)).collect();
    let missing = extra.iter().filter(|folder| !current.contains(folder));
    std::env::join_paths(missing.chain(&current).map(|folder| -> &Path { folder })).ok()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// The stub in examples/stub-scanner.rs, which `cargo test` builds. It does
    /// what the first root says.
    fn stub() -> PathBuf {
        // How deep Cargo puts test programs differs between its versions.
        let tests = std::env::current_exe().unwrap();
        let name = format!("examples/stub-scanner{}", std::env::consts::EXE_SUFFIX);
        let found = tests.ancestors().map(|folder| folder.join(&name)).find(|stub| stub.is_file());
        found.expect("cargo test builds the stub")
    }

    fn scanner(seconds: u64) -> Scanner {
        Scanner::new(stub(), Duration::from_secs(seconds))
    }

    fn doing(roots: &[&str]) -> Settings {
        Settings { roots: roots.iter().map(PathBuf::from).collect(), ..Settings::default() }
    }

    #[test]
    fn passes_the_settings_and_returns_the_json_untouched() {
        let report = scanner(30).scan(&doing(&["echo", "/a folder/ü"])).unwrap();
        assert_eq!(
            report,
            serde_json::json!({
                "schemaVersion": 1,
                "somethingNew": null,
                "args": [
                    "--json", "--root", "echo", "--root", "/a folder/ü",
                    "--worktree-idle-hours", "72", "--process-age-hours", "24",
                ],
            })
        );
    }

    #[test]
    fn reads_more_than_the_pipes_hold() {
        let report = scanner(30).scan(&doing(&["flood"])).unwrap();
        assert_eq!(report["filler"].as_str().unwrap().len(), 1_000_000);
    }

    #[test]
    fn stops_a_scan_that_takes_too_long() {
        let started = Instant::now();
        let scanner = scanner(1);
        let error = scanner.scan(&doing(&["hang"])).unwrap_err();
        assert!(error.contains("longer than 1 seconds"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(20));
        assert!(scanner.child.lock().unwrap().is_none());
    }

    #[test]
    fn explains_what_went_wrong() {
        for (behaviour, expected) in [
            ("garbage", "could not be read"),
            ("silent", "could not be read"),
            ("future", "different versions (format 2, expected 1)"),
            ("unversioned", "no format version"),
            ("fail", "The scanner failed: no such luck"),
        ] {
            let error = scanner(30).scan(&doing(&[behaviour])).unwrap_err();
            assert!(error.contains(expected), "{behaviour}: {error}");
        }

        let missing = Scanner::new(stub().with_file_name("not-here"), TIME_LIMIT);
        let error = missing.scan(&Settings::default()).unwrap_err();
        assert!(error.contains("Could not start the scanner"), "{error}");
    }

    #[test]
    fn requests_during_a_scan_share_its_result() {
        let scanner = Arc::new(scanner(30));
        let requests: Vec<_> = (0..4)
            .map(|_| {
                let scanner = Arc::clone(&scanner);
                thread::spawn(move || scanner.scan(&doing(&["slow"])).unwrap())
            })
            .collect();
        let pids: Vec<_> =
            requests.into_iter().map(|request| request.join().unwrap()["pid"].clone()).collect();
        assert!(pids.iter().all(|pid| *pid == pids[0]), "{pids:?}");

        let later = scanner.scan(&doing(&["slow"])).unwrap();
        assert_ne!(later["pid"], pids[0], "a new request gets a new scan");
    }

    #[test]
    fn stopping_ends_the_running_scan() {
        let scanner = Arc::new(scanner(30));
        let request = {
            let scanner = Arc::clone(&scanner);
            thread::spawn(move || scanner.scan(&doing(&["hang"])))
        };
        while scanner.child.lock().unwrap().is_none() {
            assert!(!request.is_finished(), "{:?}", request.join());
            thread::sleep(POLL);
        }
        scanner.stop();
        assert!(request.join().unwrap().is_err());
    }

    #[test]
    fn stopping_also_ends_what_the_scanner_started() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("alive");
        let size = || std::fs::metadata(&file).map_or(0, |file| file.len());

        let scanner = Arc::new(scanner(30));
        let request = {
            let scanner = Arc::clone(&scanner);
            let settings = doing(&["family", file.to_str().unwrap()]);
            thread::spawn(move || scanner.scan(&settings))
        };
        while size() == 0 {
            assert!(!request.is_finished(), "{:?}", request.join());
            thread::sleep(POLL);
        }
        scanner.stop();
        thread::sleep(Duration::from_millis(300));
        let after = size();
        thread::sleep(Duration::from_millis(500));
        assert_eq!(size(), after, "a program the scanner started is still running");
        assert!(request.join().unwrap().is_err());
        assert!(scanner.scan(&doing(&["echo"])).is_err(), "no scan starts after quitting");
    }

    #[test]
    fn puts_missing_folders_in_front_of_the_path() {
        let current = std::env::join_paths(["/usr/bin", "/b"]).unwrap();
        let extended = extend_path(&["/a".into(), "/b".into()], Some(current)).unwrap();
        let folders: Vec<_> = std::env::split_paths(&extended).collect();
        assert_eq!(folders, ["/a", "/usr/bin", "/b"].map(PathBuf::from));
    }
}
