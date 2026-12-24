//! Looks for a newer version of the app, and installs it when asked to.
//!
//! The install scripts in the repository name the latest release, so they are
//! what is asked for its version. They also do the installing: the same command
//! that anyone can run in a terminal.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use leftovers::command::find_program;

use crate::APP_ID;

pub const THIS: &str = env!("CARGO_PKG_VERSION");

const SCRIPT: &str = if cfg!(windows) {
    "https://raw.githubusercontent.com/m-jovanovic/leftovers/main/install.ps1"
} else {
    "https://raw.githubusercontent.com/m-jovanovic/leftovers/main/install.sh"
};
/// The scripts are much shorter.
const LONGEST: u64 = 200_000;
/// How a script starts the line that says what went wrong.
const FAILED: &str = "Leftovers was not installed: ";

/// Asks GitHub which version is the latest. Blocks.
pub fn latest() -> Result<String, String> {
    let curl = find_program("curl").or_else(system_curl).ok_or("Could not find curl.")?;
    let mut command = Command::new(curl);
    command
        .args(["--fail", "--silent", "--location", "--proto", "=https", "--max-time", "30"])
        .arg(SCRIPT)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide(&mut command);
    let ask = || -> io::Result<String> {
        let mut curl = command.spawn()?;
        let mut script = String::new();
        let read =
            curl.stdout.take().map(|output| output.take(LONGEST).read_to_string(&mut script));
        let status = curl.wait()?;
        read.transpose()?;
        if status.success() { Ok(script) } else { Err(io::Error::other(status.to_string())) }
    };
    let mut ask = ask;
    let script = ask().map_err(|error| format!("Could not ask GitHub: {error}."))?;
    named_in(&script).ok_or_else(|| "GitHub gave no version.".into())
}

/// Windows has one, which may not be in PATH.
fn system_curl() -> Option<PathBuf> {
    let curl = PathBuf::from(std::env::var_os("SystemRoot")?).join(r"System32\curl.exe");
    curl.is_file().then_some(curl)
}

/// From the line `version=1.2.3` or `$version = '1.2.3'`.
fn named_in(script: &str) -> Option<String> {
    script.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        let value = value.trim().trim_matches('\'');
        (name.trim().trim_start_matches('$') == "version" && parts(value).is_some())
            .then(|| value.to_owned())
    })
}

fn parts(version: &str) -> Option<[u32; 3]> {
    let numbers: Option<Vec<u32>> = version
        .split('.')
        .map(|part| part.parse().ok().filter(|_| part.bytes().all(|byte| byte.is_ascii_digit())))
        .collect();
    numbers?.try_into().ok()
}

pub fn is_newer(version: &str) -> bool {
    parts(version) > parts(THIS)
}

/// The command that updates this very copy of the app. `None` if the install
/// script would put the new one somewhere else, as with the .deb package.
pub fn command() -> Option<String> {
    let app = std::env::current_exe().ok()?.canonicalize().ok()?;
    is_from_script(&app).then(|| {
        if cfg!(windows) {
            format!("irm {SCRIPT} | iex")
        } else {
            format!("curl -fsSL {SCRIPT} | sh")
        }
    })
}

#[cfg(windows)]
fn is_from_script(app: &Path) -> bool {
    app.with_file_name("uninstall.exe").is_file()
}

#[cfg(target_os = "macos")]
fn is_from_script(app: &Path) -> bool {
    let own = dirs::home_dir().map(|home| home.join("Applications"));
    let folders = [Some(PathBuf::from("/Applications")), own];
    folders.into_iter().flatten().any(|folder| app.starts_with(folder.join("Leftovers.app")))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn is_from_script(app: &Path) -> bool {
    let data = dirs::data_dir().and_then(|data| data.canonicalize().ok());
    data.is_some_and(|data| app == data.join("leftovers/bin/leftovers-app"))
}

/// Runs the command. It closes the app when the new version is ready to take
/// its place, so if this comes back at all, the update did not work out.
/// Blocks.
pub fn install(command: &str) -> String {
    let log = dirs::cache_dir().map(|cache| cache.join(APP_ID));
    let ended = log.ok_or(io::Error::other("there is no folder for its messages"));
    let ended = ended.and_then(|folder| run(command, &folder));
    match ended {
        Ok(output) => why(&output),
        Err(error) => format!("The command did not start: {error}."),
    }
}

/// The output goes to a file, because nobody would be there to read a pipe
/// once the app has closed, and writing to it would end the script.
fn run(command: &str, folder: &Path) -> io::Result<String> {
    fs::create_dir_all(folder)?;
    let path = folder.join("update.log");
    let log = File::create(&path)?;
    let mut shell = shell(command);
    // What the scripts take for a yes to "Close Leftovers and update now?".
    shell.env("LEFTOVERS_UPDATE", "yes");
    shell.stdin(Stdio::null()).stdout(log.try_clone()?).stderr(log);
    hide(&mut shell);
    shell.status()?;
    Ok(String::from_utf8_lossy(&fs::read(path)?).into_owned())
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    let usual = std::env::var_os("SystemRoot").map(|system| {
        PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
    });
    let mut shell = Command::new(usual.unwrap_or_else(|| "powershell".into()));
    shell.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", command]);
    shell
}

#[cfg(unix)]
fn shell(command: &str) -> Command {
    use std::os::unix::process::CommandExt;
    let mut shell = Command::new("/bin/sh");
    // Of its own, so that it goes on when a terminal ends the app's group.
    shell.args(["-c", command]).process_group(0);
    shell
}

/// No console window flashes up.
fn hide(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    let _ = command;
}

fn why(output: &str) -> String {
    // curl draws its progress over and over in the same line.
    let mut lines = output.split(['\n', '\r']).map(str::trim).filter(|line| !line.is_empty());
    match lines.clone().rev().find_map(|line| line.strip_prefix(FAILED)) {
        Some(why) => {
            let mut why = why.to_owned();
            if let Some(first) = why.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            why
        }
        None => lines.next_back().unwrap_or("It ended without saying why.").to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_version_of_both_scripts() {
        for script in ["install.sh", "install.ps1"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(script);
            let version = named_in(&fs::read_to_string(path).unwrap()).unwrap();
            assert!(parts(&version).is_some(), "{script}: {version}");
        }
        for nonsense in ["", "404: Not Found", "version=", "version=1.2", "version=1.2.3-beta"] {
            assert_eq!(named_in(nonsense), None, "{nonsense}");
        }
        assert_eq!(named_in("a=b\nversion=10.0.12\r\n").as_deref(), Some("10.0.12"));
    }

    #[test]
    fn only_a_later_version_is_news() {
        assert!(is_newer("999.0.0"));
        assert!(!is_newer(THIS));
        assert!(!is_newer("0.0.9"));
        assert!(!is_newer("nonsense"));
        assert!(parts("0.1.10") > parts("0.1.9"), "numbers, not text");
    }

    #[test]
    fn a_test_is_not_an_installed_app() {
        assert_eq!(command(), None);
    }

    #[test]
    fn says_why_a_script_gave_up() {
        let dir = tempfile::tempdir().unwrap();
        let command = if cfg!(windows) {
            "Write-Host 'Downloading'; Write-Host \"Leftovers was not installed: it is $env:LEFTOVERS_UPDATE.\"; exit 1"
        } else {
            "echo Downloading; echo \"Leftovers was not installed: it is $LEFTOVERS_UPDATE.\" >&2; exit 1"
        };
        let output = run(command, &dir.path().join("cache")).unwrap();
        assert_eq!(why(&output), "It is yes.");
        assert_eq!(why("## 1%\r## 100%\ncurl: (6) no host\n"), "curl: (6) no host");
        assert_eq!(why(""), "It ended without saying why.");
    }
}
