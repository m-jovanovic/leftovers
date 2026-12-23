//! Runs the built program with its home folder pointed at a temporary one.
//! Processes of the machine running the tests may show up in a report, so
//! nothing here assumes that it is empty.

use std::{
    fs,
    path::Path,
    process::{Command, Output, Stdio},
};

use serde_json::Value;
use tempfile::TempDir;

fn command(home: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_leftovers"));
    command
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("CODEX_HOME", home.join(".codex"))
        .current_dir(home);
    command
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
    let version = run(&home, &["--version"]);
    assert_eq!(stdout(&version).trim(), concat!("leftovers ", env!("CARGO_PKG_VERSION")));
    assert_eq!(run(&home, &["--nonsense"]).status.code(), Some(2));
}
