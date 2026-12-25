//! Finds other programs and runs them with a time limit.

use std::{
    ffi::OsStr,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

/// For commands that must not be stopped halfway. In practice, forever.
pub(crate) const NO_LIMIT: Duration = Duration::from_secs(365 * 24 * 60 * 60);

#[derive(Debug)]
pub(crate) struct Output {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Why there is no output. A program that ran and failed is not a `Failure`.
#[derive(Debug)]
pub(crate) enum Failure {
    NotInstalled,
    NotStarted(std::io::Error),
    Unreadable,
    /// It was stopped after this long.
    TookTooLong(Duration),
}

impl Failure {
    /// As a short sentence about `program`, the name people know it by.
    pub fn about(&self, program: &str) -> String {
        match self {
            Self::NotInstalled => format!("{program} is not installed"),
            Self::NotStarted(error) => format!("{program} could not be started: {error}"),
            Self::Unreadable => format!("{program}'s answer could not be read"),
            Self::TookTooLong(limit) => {
                format!("{program} took longer than {} seconds", limit.as_secs())
            }
        }
    }
}

/// How long something has not answered, over all questions to it.
#[derive(Debug, Default)]
pub(crate) struct Silence {
    /// When it last answered.
    heard: Option<Instant>,
    /// How long questions have waited in vain since then, one after another.
    /// Time in which nobody asked says nothing, so it does not count.
    lasted: Duration,
}

impl Silence {
    pub fn lasted(&self) -> Duration {
        self.lasted
    }

    pub fn answered(&mut self) {
        *self = Self { heard: Some(Instant::now()), lasted: Duration::ZERO };
    }

    /// For a question from `started`, when the silence had lasted for `before`.
    pub fn no_answer(&mut self, before: Duration, started: Instant) {
        let lasted = match self.heard {
            Some(heard) if heard >= started => heard.elapsed(),
            _ => before + started.elapsed(),
        };
        self.lasted = self.lasted.max(lasted);
    }
}

/// Runs a program to its end without input and without a console window.
pub(crate) fn run(mut command: Command, limit: Duration) -> Result<Output, Failure> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let deadline = Instant::now() + limit;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| match error.kind() {
            ErrorKind::NotFound => Failure::NotInstalled,
            _ => Failure::NotStarted(error),
        })?;

    match wait(&mut child, deadline) {
        Some((status, Ok(stdout), Ok(stderr))) => Ok(Output { status, stdout, stderr }),
        Some(_) => Err(Failure::Unreadable),
        None => {
            let _ = child.kill();
            let _ = child.wait();
            Err(Failure::TookTooLong(limit))
        }
    }
}

type Bytes = std::io::Result<Vec<u8>>;

/// Both pipes are emptied while the program runs, so it never waits for us.
/// The threads are not joined: something it started may hold a pipe open.
fn wait(child: &mut Child, deadline: Instant) -> Option<(ExitStatus, Bytes, Bytes)> {
    let left = || deadline.saturating_duration_since(Instant::now());
    let stdout = read_all(child.stdout.take());
    let stderr = read_all(child.stderr.take());
    let stdout = stdout.recv_timeout(left()).ok()?;
    let stderr = stderr.recv_timeout(left()).ok()?;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some((status, stdout, stderr)),
            Ok(None) if !left().is_zero() => thread::sleep(Duration::from_millis(1)),
            _ => return None,
        }
    }
}

fn read_all(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Bytes> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = pipe.map_or(Ok(0), |mut pipe| pipe.read_to_end(&mut bytes));
        let _ = sender.send(result.map(|_| bytes));
    });
    receiver
}

/// Full path of a program such as `git`, `gh` or `docker`. Also looks where
/// they are usually installed: apps opened from the Dock or a menu do not get
/// the PATH that a terminal has.
pub fn find_program(name: &str) -> Option<PathBuf> {
    find_in(name, std::env::var_os("PATH").as_deref(), &usual_folders())
}

fn find_in(name: &str, path: Option<&OsStr>, usual: &[PathBuf]) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let listed: Vec<PathBuf> =
        path.map(|path| std::env::split_paths(path).collect()).unwrap_or_default();
    listed
        .iter()
        .chain(usual)
        // A relative entry could lead into whatever folder this runs in.
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&file))
        .find(|file| can_run(file))
}

#[cfg(unix)]
fn can_run(file: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    file.metadata().is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn can_run(file: &Path) -> bool {
    file.is_file()
}

#[cfg(unix)]
fn usual_folders() -> Vec<PathBuf> {
    let system = [
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/home/linuxbrew/.linuxbrew/bin",
        "/usr/bin",
        "/bin",
        "/snap/bin",
    ];
    let own = [".docker/bin", ".orbstack/bin", ".local/bin"];
    let docker = "/Applications/Docker.app/Contents/Resources/bin";
    system
        .into_iter()
        .map(PathBuf::from)
        .chain(
            crate::paths::home().into_iter().flat_map(|home| own.map(|folder| home.join(folder))),
        )
        .chain([PathBuf::from(docker)])
        .collect()
}

#[cfg(not(unix))]
fn usual_folders() -> Vec<PathBuf> {
    let below = |variable: &str, folders: &[&str]| -> Vec<PathBuf> {
        let base = std::env::var_os(variable).map(PathBuf::from);
        base.iter().flat_map(|base| folders.iter().map(|folder| base.join(folder))).collect()
    };
    let shared = [r"Docker\Docker\resources\bin", r"Git\cmd", "GitHub CLI"];
    let own = [r"Programs\Git\cmd", r"Programs\DockerDesktop\resources\bin"];
    [below("ProgramFiles", &shared), below("LOCALAPPDATA", &own)].concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_secs(60);

    /// A shell command run through git, which brings its own shell on Windows.
    fn shell(script: &str) -> Command {
        let mut command = Command::new("git");
        command.arg("-c").arg(format!("alias.leftovers-test=!{script}")).arg("leftovers-test");
        command
    }

    #[test]
    fn stops_waiting_at_the_time_limit() {
        let started = Instant::now();
        let failure = run(shell("sleep 6"), Duration::from_millis(300)).unwrap_err();
        assert!(failure.about("git").contains("git took longer"), "{failure:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn reads_large_output_on_both_pipes() {
        let script = "head -c 2000000 /dev/zero >&2; head -c 2000000 /dev/zero; :";
        let output = run(shell(script), LIMIT).unwrap();
        assert_eq!((output.stdout.len(), output.stderr.len()), (2_000_000, 2_000_000));
    }

    #[test]
    fn a_missing_program_is_not_installed() {
        let failure = run(Command::new("leftovers-no-such-program"), LIMIT).unwrap_err();
        assert_eq!(failure.about("gh"), "gh is not installed");
        // A folder is there, but nothing that runs.
        let folder = std::env::temp_dir();
        let failure = run(Command::new(folder), LIMIT).unwrap_err().about("gh");
        assert!(failure.starts_with("gh could not be started: "), "{failure}");
    }

    #[test]
    fn finds_programs_on_the_path_first() {
        let dir = tempfile::tempdir().unwrap();
        let place = |folder: &str, runs: bool| {
            let folder = dir.path().join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join(format!("tool{}", std::env::consts::EXE_SUFFIX));
            std::fs::write(&file, "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = if runs { 0o755 } else { 0o644 };
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            }
            let _ = runs;
            (folder, file)
        };
        let (first, in_path) = place("first", true);
        let (usual, in_usual) = place("usual", true);
        let usual = [usual];
        let path = std::env::join_paths([dir.path().join("none"), first]).unwrap();
        assert_eq!(find_in("tool", Some(&path), &usual), Some(in_path));
        assert_eq!(find_in("tool", None, &usual), Some(in_usual.clone()));
        assert_eq!(find_in("tool", Some(OsStr::new(".")), &[]), None);
        assert_eq!(find_in("other", Some(&path), &usual), None);
        if cfg!(unix) {
            let (plain, _) = place("plain", false);
            assert_eq!(find_in("tool", Some(plain.as_os_str()), &usual), Some(in_usual));
        }
    }

    #[test]
    fn finds_git() {
        assert!(find_program("git").unwrap().is_absolute());
        assert_eq!(find_program("leftovers-no-such-program"), None);
    }
}
