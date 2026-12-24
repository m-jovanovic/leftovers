//! Runs the built program with its home folder pointed at a temporary one.
//! Processes of the machine running the tests may show up in a report, so
//! nothing here assumes that it is empty. Docker is a stub or out of reach.

mod stub;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use serde_json::{Value, json};
use tempfile::TempDir;

fn command(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_leftovers"));
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("CODEX_HOME", home.join(".codex"))
        .env("DOCKER_HOST", docker_host(home))
        .env_remove("DOCKER_CONTEXT")
        .current_dir(home);
    command
}

/// An engine on this machine that is not there, unless a test makes the file.
fn docker_host(home: &Path) -> String {
    match cfg!(windows) {
        true => "npipe:////./pipe/leftovers-no-such-engine".into(),
        false => format!("unix://{}", home.join("docker.sock").display()),
    }
}

fn run(home: &TempDir, args: &[&str]) -> Output {
    command(home.path()).args(args).output().unwrap()
}

fn stdout(output: &Output) -> &str {
    str::from_utf8(&output.stdout).unwrap()
}

fn stderr(output: &Output) -> &str {
    str::from_utf8(&output.stderr).unwrap()
}

#[test]
fn json_is_one_line_and_holds_the_warnings() {
    let home = tempfile::tempdir().unwrap();
    let output = run(&home, &["--json", "--root", "~/missing", "--worktree-idle-hours", "5"]);
    assert!(output.status.success());
    assert_eq!(stderr(&output), "");
    assert_eq!(stdout(&output).trim_end().lines().count(), 1);

    let report: Value = serde_json::from_str(stdout(&output)).unwrap();
    assert_eq!(report["schemaVersion"], 2);
    assert_eq!(report["limits"]["worktreeIdleHours"], 5);
    assert_eq!(report["limits"]["processAgeHours"], 24);
    assert!(report["projects"].is_array());
    let missing = Path::new("~").join("missing").display().to_string();
    let warnings = report["warnings"].as_array().unwrap();
    assert!(warnings.contains(&format!("{missing} does not exist.").into()), "{warnings:?}");
}

#[test]
fn text_mode_puts_warnings_on_stderr_without_color() {
    let home = tempfile::tempdir().unwrap();
    let output = run(&home, &["--root", "missing-a", "--root", "missing-b"]);
    assert!(output.status.success());
    assert!(stderr(&output).contains("Warning: missing-a does not exist."));
    assert!(stderr(&output).contains("Warning: missing-b does not exist."));
    assert!(!stdout(&output).is_empty());
    assert!(!stdout(&output).contains("does not exist"));
    assert!(!stdout(&output).contains('\x1b'));
}

#[test]
fn agent_folders_are_searched_without_a_root() {
    let home = tempfile::tempdir().unwrap();
    for id in ["a", "b"] {
        let folder = home.path().join(".codex").join("worktrees").join(id).join("app");
        fs::create_dir_all(&folder).unwrap();
        let gone = home.path().join("gone").join(".git").join("worktrees").join(id);
        fs::write(folder.join(".git"), format!("gitdir: {}\n", gone.display())).unwrap();
    }
    let output = run(&home, &[]);
    assert!(output.status.success());
    let warning = stderr(&output);
    assert!(warning.contains("2 folders in ~"), "{warning}");
    assert!(warning.contains("a repository that can no longer be found."), "{warning}");
}

#[test]
fn a_closed_pipe_is_not_an_error() {
    for args in [&["--json"][..], &[]] {
        let home = tempfile::tempdir().unwrap();
        let mut child = command(home.path())
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
        assert!(!stderr(&output).contains("panicked"));
    }
}

#[test]
fn help_says_that_it_only_looks() {
    let home = tempfile::tempdir().unwrap();
    let help = run(&home, &["--help"]);
    assert!(help.status.success());
    assert!(stdout(&help).contains("only looks"));
    assert!(stdout(&help).contains("only with --github"));
    let version = run(&home, &["--version"]);
    assert_eq!(stdout(&version).trim(), concat!("leftovers ", env!("CARGO_PKG_VERSION")));
    assert_eq!(run(&home, &["--nonsense"]).status.code(), Some(2));
}

fn stub_docker(home: &Path) -> PathBuf {
    let bin = stub::programs(home, &["docker"]);
    fs::write(home.join("docker.sock"), "").unwrap();
    bin
}

fn command_with_docker(home: &Path, bin: PathBuf) -> Command {
    let mut command = command(home);
    command.env("PATH", stub::path_with(&bin)).env("STUB_ANSWERS", home.join("answers"));
    command
}

#[test]
fn docker_is_only_asked_and_its_secrets_are_not_shown() {
    let home = tempfile::tempdir().unwrap();
    let app = home.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(app.join("compose.yml"), "").unwrap();
    let git = Command::new("git").arg("init").arg("-q").arg(&app).status().unwrap();
    assert!(git.success());
    let bin = stub_docker(home.path());

    let answers = home.path().join("answers");
    fs::create_dir(&answers).unwrap();
    let write = |name: &str, answer: String| fs::write(answers.join(name), answer).unwrap();
    let (id, gone, random) = ("ab".repeat(32), "cd".repeat(32), "0f".repeat(32));
    write("ps", format!("{id}\n{gone}\n"));
    write("volume-ls", format!("{random}\napp_data\n"));
    let container = json!([{
        "Id": id,
        "Name": "/app-db-1",
        "Args": ["--password=hunter2"],
        "State": { "Status": "exited", "FinishedAt": "2025-02-18T17:43:40.123456789Z" },
        "Mounts": [{ "Type": "volume", "Name": "app_data" }],
        "Config": {
            "Image": "postgres:16",
            "Env": ["POSTGRES_PASSWORD=hunter2"],
            "Cmd": ["hunter2"],
            "Labels": {
                "com.docker.compose.project": "app",
                "com.docker.compose.project.config_files": app.join("compose.yml"),
                "com.docker.compose.project.working_dir": app,
                "note": "hunter2"
            }
        }
    }]);
    write("container-inspect", container.to_string());
    write(
        "container-inspect.err",
        format!("Error response from daemon: No such container: {gone}"),
    );
    let volumes = json!([{ "Name": random, "Labels": null, "CreatedAt": "2025-02-18T17:43:40Z" }, { "Name": "app_data" }]);
    write("volume-inspect", volumes.to_string());

    let output =
        command_with_docker(home.path(), bin.clone()).args(["--json", "--root", "app"]).output();
    let output = output.unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!stdout(&output).contains("hunter2"));
    let report: Value = serde_json::from_str(stdout(&output)).unwrap();
    let projects = report["projects"].as_array().unwrap();
    let project = projects.iter().find(|project| project["name"] == "app").unwrap();
    let container = &project["docker"]["containers"][0];
    assert_eq!(container["name"], "app-db-1");
    assert_eq!(container["status"], "probably_done", "{container}");
    assert_eq!(project["docker"]["volumes"][0]["name"], "app_data");
    assert_eq!(report["other"]["volumes"][0]["status"], "probably_done");
    let warnings = report["warnings"].to_string();
    assert!(!warnings.contains("Docker"), "{warnings}");

    let text = command_with_docker(home.path(), bin).args(["--root", "app"]).output().unwrap();
    assert!(stdout(&text).contains("app-db-1 (postgres:16)"), "{}", stdout(&text));

    let asked = fs::read_to_string(answers.join("asked")).unwrap();
    let host = docker_host(home.path());
    for line in asked.lines() {
        let question = line.strip_prefix(&format!("--host {host} ")).unwrap_or(line);
        let reads = ["--version", "ps -aq --no-trunc", "volume ls -q"];
        let inspects = ["container inspect ", "volume inspect "];
        assert!(
            reads.contains(&question) || inspects.iter().any(|start| question.starts_with(start)),
            "{line}"
        );
    }
}

#[test]
fn another_machines_docker_is_left_alone() {
    let home = tempfile::tempdir().unwrap();
    let bin = stub_docker(home.path());
    let answers = home.path().join("answers");
    fs::create_dir(&answers).unwrap();
    fs::write(answers.join("context-inspect"), "ssh://me@server\n").unwrap();
    let output = command_with_docker(home.path(), bin).env_remove("DOCKER_HOST").output().unwrap();
    assert!(stderr(&output).contains("another machine"), "{}", stderr(&output));
    let asked = fs::read_to_string(answers.join("asked")).unwrap();
    assert_eq!(asked.lines().count(), 2, "{asked}");
}

#[test]
fn a_repository_that_git_cannot_read_is_named() {
    let home = tempfile::tempdir().unwrap();
    let app = home.path().join("app");
    fs::create_dir(&app).unwrap();
    assert!(Command::new("git").arg("init").arg("-q").arg(&app).status().unwrap().success());
    fs::write(app.join(".git").join("config"), "[broken\n").unwrap();
    let output = run(&home, &["--root", "app"]);
    assert!(output.status.success());
    assert!(stderr(&output).contains("Could not read "), "{}", stderr(&output));
}

/// Such as when the disk is full.
#[cfg(target_os = "linux")]
#[test]
fn a_report_that_cannot_be_printed_is_an_error() {
    let home = tempfile::tempdir().unwrap();
    let full = fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
    let output = command(home.path()).arg("--json").stdout(full).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("Could not print the report"), "{}", stderr(&output));
}

/// `script` gives it a terminal. It is another program elsewhere.
#[cfg(target_os = "linux")]
#[test]
fn a_terminal_gets_color_unless_the_person_does_not_want_it() {
    let home = tempfile::tempdir().unwrap();
    // Something to color: a worktree.
    let app = home.path().join("app");
    fs::create_dir(&app).unwrap();
    for args in [
        &["init", "-q"][..],
        &["-c", "user.name=x", "-c", "user.email=x", "commit", "-q", "--allow-empty", "-m", "x"],
        &["worktree", "add", "-q", "--detach", "../fix"],
    ] {
        assert!(Command::new("git").current_dir(&app).args(args).status().unwrap().success());
    }
    let printed = |name: &str, value: &str| {
        let mut command = command(home.path());
        let program = format!("{} --root app", command.get_program().to_str().unwrap());
        let mut script = Command::new("script");
        script.args(["-qec", &program, "/dev/null"]).current_dir(home.path());
        for (name, value) in command.current_dir(home.path()).get_envs() {
            if let Some(value) = value {
                script.env(name, value);
            }
        }
        script.env("TERM", "xterm").env_remove("NO_COLOR").env(name, value);
        let output = script.stdin(Stdio::null()).output().unwrap();
        assert!(stdout(&output).contains("Worktrees"), "{}", stdout(&output));
        stdout(&output).contains('\x1b')
    };
    assert!(printed("NO_COLOR", ""));
    assert!(!printed("NO_COLOR", "1"));
    assert!(!printed("TERM", "dumb"));
}
