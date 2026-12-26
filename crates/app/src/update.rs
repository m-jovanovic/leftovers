//! Looks for a newer version of the app, and installs it when asked to.
//!
//! The install scripts in the repository name the latest release, so they are
//! what is asked for its version. They also do the installing: the same command
//! that anyone can run in a terminal.

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use leftovers::command::find_program;

use crate::{APP_ID, format::capital};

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
    let curl = curl().ok_or("Could not find curl.")?;
    let mut command = Command::new(curl);
    command
        .args(["--fail", "--silent", "--location", "--proto", "=https", "--max-time", "30"])
        .arg(SCRIPT)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide(&mut command);
    let mut ask = || -> io::Result<String> {
        let mut curl = command.spawn()?;
        let mut script = String::new();
        let read =
            curl.stdout.take().map(|output| output.take(LONGEST).read_to_string(&mut script));
        let status = curl.wait()?;
        read.transpose()?;
        if status.success() { Ok(script) } else { Err(io::Error::other(status.to_string())) }
    };
    let script = ask().map_err(|error| format!("Could not ask GitHub: {error}."))?;
    named_in(&script).ok_or_else(|| "GitHub gave no version.".into())
}

fn curl() -> Option<PathBuf> {
    find_program("curl").or_else(system_curl)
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

/// The command that updates this very copy of the app, one step in each line.
/// `None` if the install script would put the new one somewhere else, as with
/// the .deb package.
pub fn command() -> Option<String> {
    let app = std::env::current_exe().ok()?.canonicalize().ok()?;
    if !is_from_script(&app) {
        return None;
    }
    if cfg!(windows) {
        Some(from_file(&folder()?.join("install.ps1")))
    } else {
        Some(format!("curl -fsSL {SCRIPT} | sh"))
    }
}

/// Not `irm | iex` as in a terminal: Windows refused to start PowerShell with
/// that from the app, most likely because malware does the same. This way the
/// script is a file that an antivirus can look at before it runs.
fn from_file(script: &Path) -> String {
    let script = script.display();
    format!(
        "curl.exe --fail --silent --show-error --location --proto =https --output \"{script}\" {SCRIPT}\n\
         powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File \"{script}\""
    )
}

/// For the script, and for what it says.
fn folder() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join(APP_ID))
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
    let ended = folder().ok_or("There is no folder for its messages.".to_owned());
    match ended.and_then(|folder| run(command, &folder)) {
        Ok(output) => why(&output),
        Err(error) => error,
    }
}

/// The output goes to a file, because nobody would be there to read a pipe
/// once the app has closed, and writing to it would end the script.
fn run(command: &str, folder: &Path) -> Result<String, String> {
    let path = folder.join("update.log");
    let no_log = |error: io::Error| format!("Could not write {}: {error}.", path.display());
    fs::create_dir_all(folder).map_err(no_log)?;
    let log = File::create(&path).map_err(no_log)?;
    for mut step in steps(command) {
        // What the scripts take for a yes to "Close Leftovers and update now?".
        step.env("LEFTOVERS_UPDATE", "yes");
        step.stdin(Stdio::null())
            .stdout(log.try_clone().map_err(no_log)?)
            .stderr(log.try_clone().map_err(no_log)?);
        hide(&mut step);
        let status = step.status().map_err(|error| not_started(step.get_program(), &error))?;
        if !status.success() {
            break;
        }
    }
    let output =
        fs::read(&path).map_err(|error| format!("Could not read its messages: {error}."))?;
    Ok(String::from_utf8_lossy(&output).into_owned())
}

fn not_started(program: &OsStr, error: &io::Error) -> String {
    let name = Path::new(program).file_name().unwrap_or(program).to_string_lossy();
    let hint = if error.kind() == io::ErrorKind::PermissionDenied {
        " Your antivirus may have blocked it. You can run this in a terminal yourself:"
    } else {
        ""
    };
    format!("{name} did not start: {error}.{hint}")
}

/// Each line as it is, so that what runs is what the person has read.
#[cfg(windows)]
fn steps(command: &str) -> Vec<Command> {
    use std::os::windows::process::CommandExt;
    let step = |line: &str| {
        let (program, options) = line.split_once(' ').unwrap_or((line, ""));
        let usual = match program {
            "curl.exe" => curl(),
            "powershell.exe" => std::env::var_os("SystemRoot").map(|system| {
                PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
            }),
            _ => None,
        };
        let mut step = Command::new(usual.unwrap_or_else(|| program.into()));
        step.raw_arg(options);
        step
    };
    command.lines().map(step).collect()
}

#[cfg(unix)]
fn steps(command: &str) -> Vec<Command> {
    use std::os::unix::process::CommandExt;
    let mut shell = Command::new("/bin/sh");
    // Of its own, so that it goes on when a terminal ends the app's group.
    shell.args(["-c", command]).process_group(0);
    vec![shell]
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
        Some(why) => capital(why),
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
            assert!(named_in(&fs::read_to_string(path).unwrap()).is_some(), "{script}");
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
    fn says_why_a_script_gave_up() {
        let dir = tempfile::tempdir().unwrap();
        let command = if cfg!(windows) {
            "powershell.exe -NoProfile -Command Write-Host 'Downloading'; Write-Host ('Leftovers was not installed: it is ' + $env:LEFTOVERS_UPDATE + '.'); exit 1\n\
             powershell.exe -NoProfile -Command Write-Host 'Not after a step that failed'"
        } else {
            "echo Downloading; echo \"Leftovers was not installed: it is $LEFTOVERS_UPDATE.\" >&2; exit 1"
        };
        let output = run(command, &dir.path().join("cache")).unwrap();
        assert_eq!(why(&output), "It is yes.");
        assert_eq!(why("## 1%\r## 100%\ncurl: (6) no host\n"), "curl: (6) no host");
        assert_eq!(why(""), "It ended without saying why.");
    }

    #[test]
    fn says_what_did_not_start() {
        let refused = io::Error::from(io::ErrorKind::PermissionDenied);
        let said = not_started(OsStr::new("powershell.exe"), &refused);
        assert!(said.starts_with("powershell.exe did not start: "), "{said}");
        assert!(said.contains("antivirus"), "{said}");
        let missing = io::Error::from(io::ErrorKind::NotFound);
        assert!(!not_started(OsStr::new("curl.exe"), &missing).contains("antivirus"));

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(run("", &file).unwrap_err().starts_with("Could not write "));
    }

    #[test]
    fn the_windows_command_never_runs_a_download_directly() {
        let command = from_file(Path::new(r"C:\Users\Ada L\install.ps1"));
        let [download, install] = command.lines().collect::<Vec<_>>()[..] else {
            panic!("{command}")
        };
        assert!(download.starts_with("curl.exe ") && download.ends_with(SCRIPT), "{download}");
        assert!(install.ends_with(r#" -File "C:\Users\Ada L\install.ps1""#), "{install}");
        assert!(!install.contains("http") && !command.contains("iex"), "{command}");
    }

    /// The two steps for real, with a script from this computer.
    #[cfg(windows)]
    #[test]
    fn runs_a_script_from_a_folder_with_a_space() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Ada L");
        fs::create_dir(&folder).unwrap();
        let script = folder.join("install.ps1");
        fs::write(&script, "& { Write-Host \"Leftovers was not installed: it is $env:LEFTOVERS_UPDATE.\"; exit 1 }").unwrap();
        let command = from_file(&script);
        let output = run(command.lines().last().unwrap(), &folder).unwrap();
        assert_eq!(why(&output), "It is yes.", "{output}");
        // Nothing listens there, so nothing is run.
        let address = "https://127.0.0.1:1/install.ps1";
        let output = run(&command.replace(SCRIPT, address), &folder).unwrap();
        assert!(why(&output).starts_with("curl: "), "{output}");
    }
}
