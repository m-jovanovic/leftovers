//! Starts the real app and talks to it the way a desktop does: through its
//! tray icon. Opens windows, so it only runs when asked. Needs a screen, a
//! D-Bus session, `gdbus` and `xwininfo`:
//!
//! ```sh
//! dbus-run-session -- xvfb-run --server-args="-screen 0 1280x1024x24 -noreset" \
//!   cargo test -p leftovers-app --test launch -- --ignored
//! ```
//!
//! Without `-noreset`, the screen starts over whenever the last program on it
//! ends, such as `xwininfo`, and an app that starts at that moment has none.
//!
//! The app gets a home folder of its own, and a Docker that is out of reach.
#![cfg(target_os = "linux")]

use std::{
    fs::{self, File},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(20);

// Places in the tray's menu, counted from 1. The third is a line.
const OPEN: &str = "1";
const REFRESH: &str = "2";
const ABOUT: &str = "4";
const QUIT: &str = "5";

/// Ends the app even if the test fails.
struct App(Child);

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl App {
    /// Asks the session bus something about the tray icon.
    fn call(&self, object: &str, method: &str, args: &[&str]) -> Output {
        let name = format!("org.kde.StatusNotifierItem-{}-1", self.0.id());
        Command::new("gdbus")
            .args(["call", "--session", "--dest", &name, "--object-path", object])
            .args(["--method", method])
            .args(args)
            .output()
            .expect("gdbus is installed")
    }

    fn menu(&self) -> Option<String> {
        let layout = self.call("/MenuBar", "com.canonical.dbusmenu.GetLayout", &["0", "1", "[]"]);
        layout.status.success().then(|| String::from_utf8_lossy(&layout.stdout).into_owned())
    }

    fn choose(&self, choice: &str) {
        let event = [choice, "clicked", "<int32 0>", "0"];
        let answer = self.call("/MenuBar", "com.canonical.dbusmenu.Event", &event);
        assert!(answer.status.success(), "{}", String::from_utf8_lossy(&answer.stderr));
    }

    fn click(&self) {
        // Two clicks in a row would count as one.
        thread::sleep(Duration::from_millis(600));
        let answer =
            self.call("/StatusNotifierItem", "org.kde.StatusNotifierItem.Activate", &["0", "0"]);
        assert!(answer.status.success(), "{}", String::from_utf8_lossy(&answer.stderr));
    }

    fn runs(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }

    /// Fails with what it said if it has ended, and there is no point in
    /// waiting any longer.
    #[track_caller]
    fn has_ended(&mut self, home: &Path) -> bool {
        if let Some(status) = self.0.try_wait().unwrap() {
            let said = fs::read_to_string(home.join("said")).unwrap_or_default();
            panic!("the app ended with {status}: {said}");
        }
        false
    }
}

fn app(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_leftovers-app"));
    command
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home.join("run"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("CODEX_HOME", home.join("codex"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("DOCKER_HOST", "tcp://docker.invalid:1")
        .env_remove("WAYLAND_DISPLAY")
        .current_dir(home)
        .stderr(File::create(home.join("said")).map_or_else(|_| Stdio::null(), Stdio::from));
    command
}

/// A home with one repository and one worktree in a folder that is searched.
fn home() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir(home.join("run")).unwrap();
    fs::set_permissions(home.join("run"), fs::Permissions::from_mode(0o700)).unwrap();
    let code = home.join("code");
    let app = code.join("app");
    fs::create_dir_all(&app).unwrap();
    for args in [
        &["init", "-q"][..],
        &["commit", "-q", "--allow-empty", "-m", "First"],
        &["worktree", "add", "-q", "../fix"],
    ] {
        let git = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.invalid"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .current_dir(&app)
            .status();
        assert!(git.unwrap().success());
    }
    // Without a look for new versions, so that nothing here uses the network.
    let settings = format!("{{\"roots\": [{code:?}], \"updates\": false}}");
    for config in ["config", ".config"] {
        let folder = home.join(config).join("tech.milanjovanovic.leftovers");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("settings.json"), &settings).unwrap();
    }
    dir
}

/// One test at a time, since all of them look at the same screen.
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether there is a window of the app on the screen.
fn has_window() -> bool {
    let tree = Command::new("xwininfo").args(["-root", "-tree"]).output();
    let tree = tree.expect("xwininfo is installed");
    String::from_utf8_lossy(&tree.stdout).contains("\"Leftovers\"")
}

#[track_caller]
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < PATIENCE, "not in time: {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
#[ignore = "opens windows: needs a screen and a D-Bus session"]
fn lives_in_the_tray_until_told_to_quit() {
    let _turn = turn();
    let home = home();
    let mut first = App(app(home.path()).spawn().unwrap());
    wait_until("a tray icon", || first.menu().is_some());
    wait_until("a window", || has_window() || first.has_ended(home.path()));
    let menu = first.menu().unwrap();
    for label in ["Open Leftovers", "Refresh", "About Leftovers", "Quit Leftovers"] {
        assert!(menu.contains(label), "{menu}");
    }

    // Nobody manages windows on a bare screen, so none is ever in front, and
    // a click brings it there.
    first.click();
    first.choose(REFRESH);
    first.choose(OPEN);
    first.choose(ABOUT);
    let second = app(home.path()).status().unwrap();
    assert!(second.success(), "a second launch only shows the first");
    assert!(first.runs() && has_window());

    first.choose(QUIT);
    wait_until("the end", || !first.runs());
    assert!(first.0.wait().unwrap().success());
    assert!(!has_window());

    // Not on the session bus: it runs without an icon.
    let bus = "unix:path=/no/such/bus";
    let mut third = App(app(home.path()).env("DBUS_SESSION_BUS_ADDRESS", bus).spawn().unwrap());
    wait_until("a window without a tray", || has_window() || third.has_ended(home.path()));
    assert!(third.menu().is_none());
    drop(third);
    wait_until("its end", || !has_window());

    // Without the folders that a desktop names, there is one in the home folder.
    let mut plain = app(home.path());
    plain.env_remove("XDG_RUNTIME_DIR").env_remove("XDG_CONFIG_HOME");
    let mut fourth = App(plain.spawn().unwrap());
    wait_until("a tray icon", || fourth.menu().is_some());
    let folder = home.path().join(".config").join("tech.milanjovanovic.leftovers");
    assert!(folder.join("running.lock").exists());
    fourth.choose(QUIT);
    wait_until("the end", || !fourth.runs());

    // It would rather run twice than not at all.
    let blocked = home.path().join("code").join("app").join(".git").join("HEAD");
    let fifth = App(app(home.path()).env("XDG_RUNTIME_DIR", blocked).spawn().unwrap());
    wait_until("a tray icon", || fifth.menu().is_some());
}

#[test]
#[ignore = "opens windows: needs a screen and a D-Bus session"]
fn shows_made_up_data_next_to_the_real_app() {
    let _turn = turn();
    let home = home();
    for theme in ["dark", "light", "neither"] {
        let sample = app(home.path()).arg("--sample").env("LEFTOVERS_THEME", theme).spawn();
        let mut sample = App(sample.unwrap());
        wait_until("a window", || has_window() || sample.has_ended(home.path()));
        assert!(sample.menu().is_none(), "no tray icon of its own");
        // Long enough to draw it.
        thread::sleep(Duration::from_millis(500));
        assert!(has_window());
        drop(sample);
        wait_until("its end", || !has_window());
    }
    assert!(!home.path().join("run").join("tech.milanjovanovic.leftovers").exists());
}
