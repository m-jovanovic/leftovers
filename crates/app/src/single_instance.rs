//! One app per user. Starting it again shows the window of the one that runs.
//!
//! Everything this relies on ends with the process, so a crash never keeps the
//! next launch out.

use std::{
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use crate::APP_ID;

/// How long to wait for an app that is just starting or just quitting.
const PATIENCE: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(50);

pub use system::Instance;

/// Makes this the running app, or shows the one that runs already and returns
/// `None`. `folder` is what the two have in common. `show` is called on another
/// thread for each later launch and says whether it could pass that on.
pub fn claim(
    folder: &Path,
    show: impl Fn() -> bool + Send + 'static,
) -> io::Result<Option<Instance>> {
    let started = Instant::now();
    let mut show = Some(show);
    loop {
        if let Some(instance) = system::try_claim(folder, &mut show)? {
            return Ok(Some(instance));
        }
        // An app that runs but does not answer still keeps this one out.
        if system::show_other(folder) || started.elapsed() > PATIENCE {
            return Ok(None);
        }
        thread::sleep(PAUSE);
    }
}

/// Private to the user and the same for every launch.
pub fn folder() -> io::Result<PathBuf> {
    let absolute = |name| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = |rest: &str| std::env::home_dir().map(|home| home.join(rest));
    let parent = if cfg!(windows) {
        absolute("APPDATA").or_else(|| home("AppData/Roaming"))
    } else if cfg!(target_os = "macos") {
        // The temporary folder would do, but macOS tidies that up.
        home("Library/Application Support")
    } else {
        absolute("XDG_RUNTIME_DIR")
            .or_else(|| absolute("XDG_CONFIG_HOME"))
            .or_else(|| home(".config"))
    };
    let parent = parent.ok_or_else(|| io::Error::other("there is no home folder"))?;
    Ok(parent.join(APP_ID))
}

/// A locked file says that the app runs, a socket next to it takes requests.
#[cfg(unix)]
mod system {
    use std::{
        fs::{self, DirBuilder, File, TryLockError},
        io::{self, Read, Write},
        os::unix::{
            fs::DirBuilderExt,
            net::{UnixListener, UnixStream},
        },
        path::{Path, PathBuf},
        thread,
        time::Duration,
    };

    const ANSWER_TIME: Duration = Duration::from_millis(500);
    const YES: u8 = 1;
    const NO: u8 = 0;

    /// The system drops the lock when the process ends, however it ends.
    pub struct Instance {
        _lock: File,
    }

    pub fn try_claim(
        folder: &Path,
        show: &mut Option<impl Fn() -> bool + Send + 'static>,
    ) -> io::Result<Option<Instance>> {
        DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
        let path = folder.join("running.lock");
        let lock = File::options().create(true).truncate(false).write(true).open(path)?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => return Err(error),
        }

        // Whoever left a socket here is gone, or the lock would be taken.
        let _ = fs::remove_file(socket(folder));
        let listener = UnixListener::bind(socket(folder))?;
        if let Some(show) = show.take() {
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else {
                        // Such as too many open files. It may pass.
                        thread::sleep(ANSWER_TIME);
                        continue;
                    };
                    let _ = stream.write_all(&[if show() { YES } else { NO }]);
                }
            });
        }
        Ok(Some(Instance { _lock: lock }))
    }

    pub fn show_other(folder: &Path) -> bool {
        let ask = || -> io::Result<bool> {
            let mut stream = UnixStream::connect(socket(folder))?;
            // macOS refuses this once the other side has answered and hung up.
            // Then the answer is there, and reading it does not wait.
            let _ = stream.set_read_timeout(Some(ANSWER_TIME));
            let mut answer = [NO];
            stream.read_exact(&mut answer)?;
            Ok(answer == [YES])
        };
        ask().unwrap_or(false)
    }

    fn socket(folder: &Path) -> PathBuf {
        folder.join("show.sock")
    }
}

/// Two named events: one asks for the window, the other answers. Windows
/// removes them with the last process that has them open.
#[cfg(windows)]
mod system {
    use std::{
        io,
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        path::Path,
        ptr, thread,
    };

    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
        UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
    };

    const ANSWER_MS: u32 = 500;

    pub struct Instance {
        _show: OwnedHandle,
    }

    pub fn try_claim(
        folder: &Path,
        show: &mut Option<impl Fn() -> bool + Send + 'static>,
    ) -> io::Result<Option<Instance>> {
        let (request, exists) = event(folder, "show")?;
        if exists {
            return Ok(None);
        }
        let (answer, _) = event(folder, "shown")?;
        let instance = Instance { _show: request.try_clone()? };
        if let Some(show) = show.take() {
            thread::spawn(move || {
                // SAFETY: both handles belong to this thread.
                while unsafe { WaitForSingleObject(raw(&request), INFINITE) } == WAIT_OBJECT_0 {
                    if show() {
                        unsafe { SetEvent(raw(&answer)) };
                    }
                }
            });
        }
        Ok(Some(instance))
    }

    pub fn show_other(folder: &Path) -> bool {
        let (Ok((request, true)), Ok((answer, _))) =
            (event(folder, "show"), event(folder, "shown"))
        else {
            return false;
        };
        // SAFETY: the handles are open until the end of this function.
        unsafe {
            // Windows lets only the program that the user just started decide
            // who comes to the front.
            AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(raw(&request)) != 0
                && WaitForSingleObject(raw(&answer), ANSWER_MS) == WAIT_OBJECT_0
        }
    }

    /// Opens the event, making it if needed. Says whether it was there already.
    fn event(folder: &Path, name: &str) -> io::Result<(OwnedHandle, bool)> {
        // A backslash has a meaning in these names.
        let folder = folder.to_string_lossy().replace('\\', "/");
        let name: Vec<u16> = format!("Local\\{folder}/{name}\0").encode_utf16().collect();
        // SAFETY: the name ends in a zero. The new handle has no other owner.
        unsafe {
            let handle = CreateEventW(ptr::null(), 0, 0, name.as_ptr());
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok((OwnedHandle::from_raw_handle(handle), exists))
        }
    }

    fn raw(handle: &OwnedHandle) -> HANDLE {
        handle.as_raw_handle()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
        sync::mpsc::channel,
    };

    use super::*;

    const FOLDER: &str = "LEFTOVERS_TEST_INSTANCE_FOLDER";

    #[test]
    fn a_second_launch_shows_the_first() {
        let dir = tempfile::tempdir().unwrap();
        // Does not exist yet, as on first launch.
        let folder = dir.path().join("new");
        let (sender, shown) = channel();
        let first = claim(&folder, move || sender.send(()).is_ok()).unwrap();
        assert!(first.is_some());
        for _ in 0..3 {
            assert!(claim(&folder, || panic!("not the running app")).unwrap().is_none());
            shown.recv_timeout(PATIENCE).expect("the first launch is told");
        }
        assert!(shown.try_recv().is_err(), "once for each launch");
    }

    #[test]
    fn two_folders_are_two_apps() {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = claim(one.path(), || true).unwrap();
        let second = claim(two.path(), || true).unwrap();
        assert!(first.is_some() && second.is_some());
    }

    #[test]
    fn a_launch_takes_over_from_an_app_that_was_killed() {
        let dir = tempfile::tempdir().unwrap();
        let mut other = other_process(dir.path());
        assert!(claim(dir.path(), || true).unwrap().is_none(), "the other one runs");

        other.kill().unwrap();
        other.wait().unwrap();
        #[cfg(unix)]
        assert!(dir.path().join("show.sock").exists(), "it left its socket behind");
        assert!(claim(dir.path(), || true).unwrap().is_some());
    }

    #[test]
    fn a_launch_waits_for_an_app_that_is_quitting() {
        let dir = tempfile::tempdir().unwrap();
        let mut other = other_process(dir.path());
        // The helper answers "no" from its second request on, like an app that
        // passes nothing on any more.
        assert!(claim(dir.path(), || true).unwrap().is_none());
        let quitting = thread::spawn(move || {
            thread::sleep(PAUSE * 4);
            other.kill().unwrap();
            other.wait().unwrap();
        });
        assert!(claim(dir.path(), || true).unwrap().is_some());
        quitting.join().unwrap();
    }

    /// This test program again, running only `pretend_to_be_the_app`.
    fn other_process(folder: &Path) -> Child {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture"])
            .arg("single_instance::tests::pretend_to_be_the_app")
            .env(FOLDER, folder)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap().contains("claimed")), "the helper did not start");
        child
    }

    #[test]
    #[ignore = "a helper for the tests above, in a process of its own"]
    fn pretend_to_be_the_app() {
        let Some(folder) = std::env::var_os(FOLDER) else { return };
        let first = std::sync::atomic::AtomicBool::new(true);
        let answer = move || first.swap(false, std::sync::atomic::Ordering::Relaxed);
        let instance = claim(Path::new(&folder), answer).unwrap();
        println!("claimed");
        thread::sleep(Duration::from_secs(60));
        drop(instance);
    }
}
