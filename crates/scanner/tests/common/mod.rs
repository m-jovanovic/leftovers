//! A real repository, made for each test in a temporary folder.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Once,
};

use leftovers::{github::Merged, model::PullRequest, paths::normalize};
use tempfile::TempDir;

pub struct Sandbox {
    _dir: TempDir,
    pub root: PathBuf,
    pub app: PathBuf,
}

impl Sandbox {
    /// A repository "my app" with one commit, which is on a remote branch.
    pub fn new() -> Self {
        static ISOLATE: Once = Once::new();
        ISOLATE.call_once(|| {
            // SAFETY: every test comes through here before it does anything
            // else, and the environment is only read through std.
            unsafe {
                std::env::set_var("GIT_CONFIG_GLOBAL", "/dev/null");
                std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
                // On another machine, so nothing here ever asks a real Docker.
                std::env::set_var("DOCKER_HOST", "tcp://docker.invalid:1");
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let root = normalize(dir.path());
        let app = root.join("my app");
        fs::create_dir(&app).unwrap();
        git(&app, &["init", "-q", "-b", "main"]);
        fs::write(app.join("a.txt"), "one\n").unwrap();
        fs::write(app.join("b.txt"), "two\n").unwrap();
        fs::write(app.join(".gitignore"), "ignored\n.claude\n.env\n").unwrap();
        git(&app, &["add", "."]);
        git(&app, &["commit", "-q", "-m", "First"]);
        git(&app, &["remote", "add", "origin", "https://example.invalid/app.git"]);
        git(&app, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        Self { _dir: dir, root, app }
    }
}

pub fn try_git(dir: &Path, args: &[&str]) -> (bool, String) {
    let output = Command::new("git")
        .current_dir(dir)
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .envs([("GIT_AUTHOR_NAME", "Test"), ("GIT_AUTHOR_EMAIL", "test@example.invalid")])
        .envs([("GIT_COMMITTER_NAME", "Test"), ("GIT_COMMITTER_EMAIL", "test@example.invalid")])
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.success(), String::from_utf8_lossy(&text).trim().to_owned())
}

#[track_caller]
pub fn git(dir: &Path, args: &[&str]) -> String {
    let (worked, text) = try_git(dir, args);
    assert!(worked, "git {args:?}: {text}");
    text
}

pub fn commit(dir: &Path, text: &str) {
    fs::write(dir.join("a.txt"), text).unwrap();
    git(dir, &["commit", "-q", "-a", "-m", "Change"]);
}

/// Pull request 12.
pub fn pull_request(branch: &str, head: &str, base: &str, merged_at: i64) -> Merged {
    let pull_request = PullRequest {
        number: 12,
        title: "Change".into(),
        url: "https://github.com/me/app/pull/12".into(),
        merged_at,
    };
    Merged {
        pull_request,
        branch: branch.into(),
        head: head.into(),
        base_branch: "main".into(),
        base: base.into(),
    }
}
