//! What happens to running commands when the app ends.
//!
//! A scan only reads, so its commands are stopped. A cleanup changes things,
//! so its current commands get to finish, and no more are started.

use std::{collections::HashSet, ffi::OsStr, path::Path, thread, time::Duration};

use gpui::{App, Entity, QuitMode};
use leftovers::cleanup;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use crate::{Requests, store::Store, tray};

/// The programs that scans and cleanups run. The app may have opened other
/// things for the user, such as a file manager, and those stay.
const PROGRAMS: [&str; 5] = ["git", "docker", "gh", "systemctl", "taskkill"];

const PAUSE: Duration = Duration::from_millis(5);

/// After this many looks the app goes, and leaves a slow command running.
const LONGEST_WAIT: u32 = 60_000;

/// However the app quits: from the menus, the tray, the last window or because
/// the user logs out.
pub fn init(store: &Entity<Store>, requests: Requests, cx: &mut App) {
    let store = store.clone();
    cx.on_app_quit(move |cx| {
        // A launch from here on is for the next app.
        requests.close();
        let cleaning = store.read(cx).busy_cleaning();
        // Ending the commands takes a moment, or longer during a cleanup, so
        // take what cannot answer off the screen first.
        cx.set_quit_mode(QuitMode::Explicit);
        for window in cx.windows() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
        #[cfg(windows)]
        system::hide_windows();
        tray::remove(cx);
        if cleaning {
            wait_for_commands();
        } else {
            system::stop_commands();
        }
        // macOS ends the process itself, without going back to `main`. On
        // Windows, going back takes seconds while a scan starts commands.
        if cfg!(any(target_os = "macos", windows)) {
            finish();
            std::process::exit(0);
        }
        async {}
    })
    .detach();
}

/// The very last thing before the process ends: nothing works after it.
pub fn finish() {
    system::finish();
}

fn wait_for_commands() {
    cleanup::start_no_more();
    let Ok(mut system) = System::new() else { return };
    for _ in 0..LONGEST_WAIT {
        // In this order: once nothing changes, nothing will again.
        if !cleanup::is_changing() && commands(&mut system).is_empty() {
            return;
        }
        thread::sleep(PAUSE);
    }
}

/// The commands this process started, and what those started.
fn commands(system: &mut System) -> Vec<Pid> {
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().without_tasks(),
    );
    let children = |parent: Pid| {
        system.processes().values().filter(move |process| process.parent() == Some(parent))
    };
    let Ok(this) = sysinfo::get_current_pid() else { return Vec::new() };
    let mut found: Vec<Pid> =
        children(this).filter(|child| is_ours(child.name())).map(|child| child.pid()).collect();
    let mut seen: HashSet<Pid> = found.iter().copied().collect();
    let mut next = 0;
    while let Some(parent) = found.get(next).copied() {
        found.extend(children(parent).map(|child| child.pid()).filter(|pid| seen.insert(*pid)));
        next += 1;
    }
    found
}

fn is_ours(name: &OsStr) -> bool {
    let stem = Path::new(name).file_stem().unwrap_or(name);
    PROGRAMS.iter().any(|program| stem.eq_ignore_ascii_case(program))
}

#[cfg(unix)]
mod system {
    use std::{sync::Mutex, thread, time::Instant};

    use sysinfo::{Pid, Signal, System};

    use super::{Duration, PAUSE, commands};

    static HELD: Mutex<Vec<Pid>> = Mutex::new(Vec::new());

    /// Long enough for every thread of the scan to get stuck.
    const LIMIT: Duration = Duration::from_secs(1);

    /// Ending the scan's commands would only make it start the next ones. Held
    /// still, they hold up the scan too, and `finish` ends them.
    pub fn stop_commands() {
        let started = Instant::now();
        let Ok(mut system) = System::new() else { return };
        let mut held = HELD.lock().unwrap();
        let mut quiet = 0;
        while quiet < 3 && started.elapsed() < LIMIT {
            let fresh: Vec<Pid> =
                commands(&mut system).into_iter().filter(|pid| !held.contains(pid)).collect();
            if fresh.is_empty() {
                quiet += 1;
                thread::sleep(PAUSE);
                continue;
            }
            quiet = 0;
            for pid in &fresh {
                if let Some(process) = system.process(*pid) {
                    process.kill_with(Signal::Stop);
                }
            }
            held.extend(fresh);
        }
    }

    pub fn finish() {
        let held = std::mem::take(&mut *HELD.lock().unwrap());
        if held.is_empty() {
            return;
        }
        let Ok(mut system) = System::new() else { return };
        // Looked up again, so that a number that now belongs to another
        // program is left alone.
        let still_ours = commands(&mut system);
        // The next commands of the scan cannot start without a file to open.
        let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: only reads the structure. Files that are open stay open.
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &none) };
        for pid in held.iter().filter(|pid| still_ours.contains(pid)) {
            if let Some(process) = system.process(*pid) {
                process.kill();
            }
        }
    }
}

#[cfg(windows)]
mod system {
    use std::{
        ffi::c_void,
        mem::size_of,
        ptr,
        sync::atomic::{AtomicPtr, Ordering},
    };

    use sysinfo::{Pid, System};
    use windows_sys::{
        Win32::{
            Foundation::{CloseHandle, HANDLE, HWND, LPARAM},
            System::{
                JobObjects::{
                    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
                    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
                },
                Threading::{
                    GetCurrentProcess, GetCurrentThreadId, OpenProcess,
                    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
                },
            },
            UI::WindowsAndMessaging::{EnumThreadWindows, SW_HIDE, ShowWindow},
        },
        core::BOOL,
    };

    const MOST_LOOKS: u32 = 20;

    /// This process and its commands, once `stop_commands` has run.
    static JOB: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

    /// GPUI only asks for its windows to be hidden, and the event loop that
    /// would do it has ended. They would stay until the process is gone.
    pub fn hide_windows() {
        unsafe extern "system" fn hide(window: HWND, _: LPARAM) -> BOOL {
            // SAFETY: the window belongs to this thread and was just listed.
            unsafe { ShowWindow(window, SW_HIDE) };
            1
        }
        // SAFETY: the function has the right shape and needs no value.
        unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(hide), 0) };
    }

    /// Puts the scan's commands into a job together with this process, where
    /// those it starts from here on are as well. `finish` ends all of it.
    pub fn stop_commands() {
        // SAFETY: the structure is zeroes and one flag, and its size is passed
        // along. The job stays open until the process ends, which is the point.
        let job = unsafe {
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let set = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if set == 0 || AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
                return;
            }
            job
        };
        JOB.store(job, Ordering::Release);
        let Ok(mut system) = System::new() else { return };
        // A command that was not in the job yet may have started another one
        // since they were listed, so look until there is nothing to add.
        for _ in 0..MOST_LOOKS {
            let added = super::commands(&mut system).into_iter().filter(|pid| add(job, *pid));
            if added.count() == 0 {
                break;
            }
        }
    }

    /// Whether it was not in the job before, and is now.
    fn add(job: HANDLE, pid: Pid) -> bool {
        const ACCESS: u32 =
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA | PROCESS_TERMINATE;
        // SAFETY: the handle is checked, and closed right after.
        unsafe {
            let process = OpenProcess(ACCESS, 0, pid.as_u32());
            if process.is_null() {
                return false;
            }
            let mut inside = 0;
            let added = IsProcessInJob(process, job, &mut inside) != 0
                && inside == 0
                && AssignProcessToJobObject(job, process) != 0;
            CloseHandle(process);
            added
        }
    }

    /// Ends all of the job at once, and this process with it. The usual end
    /// waits for each command that is just being started.
    pub fn finish() {
        let job = JOB.load(Ordering::Acquire);
        if !job.is_null() {
            // SAFETY: the job is open until the process ends.
            unsafe { TerminateJobObject(job, 0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        process::{Command, Stdio},
        time::Instant,
    };

    use super::*;

    const HELPER: &str = "LEFTOVERS_TEST_QUIT";

    #[test]
    fn knows_the_commands_of_a_scan() {
        for name in ["git", "git.exe", "GIT.EXE", "docker", "gh"] {
            assert!(is_ours(OsStr::new(name)), "{name}");
        }
        for name in ["gitk", "leftovers-app", "nautilus", ""] {
            assert!(!is_ours(OsStr::new(name)), "{name}");
        }
    }

    #[test]
    fn quitting_during_a_scan_leaves_no_commands_behind() {
        // In a process of its own, because it ends every git command it has.
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "--nocapture", "quit::tests::pretend_to_scan"])
            .env(HELPER, "1")
            .output()
            .unwrap();
        let output = String::from_utf8_lossy(&output.stdout);
        let started: Vec<Pid> = output
            .lines()
            .filter_map(|line| line.split_once("started ")?.1.trim().parse().ok())
            .collect();
        assert!(started.len() >= 4, "{output}");

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut system = System::new().unwrap();
            system.refresh_processes(ProcessesToUpdate::Some(&started), true);
            let left: Vec<_> = system.processes().values().map(|p| p.name().to_owned()).collect();
            if left.is_empty() {
                break;
            }
            assert!(Instant::now() < deadline, "still running: {left:?}");
            thread::sleep(PAUSE);
        }
    }

    #[test]
    fn quitting_during_a_cleanup_lets_its_command_finish() {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "quit::tests::pretend_to_clean_up"])
            .env(HELPER, "1")
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(status.success());
        assert!(dir.path().join("finished").exists());
    }

    #[test]
    #[ignore = "a helper for the test above, in a process of its own"]
    fn pretend_to_clean_up() {
        if std::env::var_os(HELPER).is_none() {
            return;
        }
        let mut git = Command::new("git")
            .args(["-c", "alias.slow=!sleep 1 && touch finished", "slow"])
            .spawn()
            .unwrap();
        thread::spawn(move || git.wait());
        wait_for_commands();
        finish();
        std::process::exit(0);
    }

    /// Like a scan: several threads that each run one git command after the
    /// other, here ones that take long.
    #[test]
    #[ignore = "a helper for a test above, in a process of its own"]
    fn pretend_to_scan() {
        if std::env::var_os(HELPER).is_none() {
            return;
        }
        for _ in 0..4 {
            thread::spawn(|| {
                loop {
                    let mut git = Command::new("git")
                        .args(["-c", "alias.nap=!sleep 30", "nap"])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .unwrap();
                    println!("started {}", git.id());
                    let _ = git.wait();
                }
            });
        }
        thread::sleep(Duration::from_millis(500));
        system::stop_commands();
        finish();
        std::process::exit(0);
    }
}
