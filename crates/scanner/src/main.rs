mod text;

use std::{
    env,
    io::{self, ErrorKind, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use clap::Parser;
use leftovers::{
    Options, agents,
    model::{Limits, Report},
    paths, scan,
};

/// Shows the git worktrees, dev servers, open ports, Docker containers and
/// volumes that coding agents leave behind.
#[derive(Parser)]
#[command(
    version,
    after_help = "This command only looks. It never deletes files, stops processes or changes Docker,\n\
                  and it uses the network only with --github.\n\
                  The folders where agents keep worktrees and the folders of running processes\n\
                  and containers are always searched."
)]
struct Args {
    /// Folder to search for repositories; repeat for more than one
    #[arg(long = "root", value_name = "PATH")]
    roots: Vec<PathBuf>,

    /// Print one JSON document instead of text
    #[arg(long)]
    json: bool,

    /// Hours without changes before a clean, pushed worktree is probably done;
    /// also for stopped Compose containers
    #[arg(long, value_name = "HOURS", default_value_t = Limits::default().worktree_idle_hours)]
    worktree_idle_hours: u32,

    /// Hours an abandoned process must have run before it is probably done
    #[arg(long, value_name = "HOURS", default_value_t = Limits::default().process_age_hours)]
    process_age_hours: u32,

    /// Ask GitHub, through `gh`, which pull requests were merged
    #[arg(long)]
    github: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let options = Options {
        roots: args.roots.iter().map(|root| expand_home(root)).collect(),
        limits: Limits {
            worktree_idle_hours: args.worktree_idle_hours,
            process_age_hours: args.process_age_hours,
        },
        github: args.github,
    };
    let report = scan(&options);

    let printed = if args.json { print_json(&report) } else { print_text(&report, &options) };
    match printed {
        // The reader has seen enough, as with `leftovers | head`.
        Err(error) if error.kind() != ErrorKind::BrokenPipe => {
            let _ = writeln!(io::stderr(), "Could not print the report: {error}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}

fn print_json(report: &Report) -> io::Result<()> {
    let json = text::json(report)?;
    let mut out = io::stdout().lock();
    out.write_all(json.as_bytes())?;
    out.flush()
}

fn print_text(report: &Report, options: &Options) -> io::Result<()> {
    // A missing folder gets a warning instead.
    let mut searched: Vec<PathBuf> = options
        .roots
        .iter()
        .filter(|root| root.is_dir())
        .map(|root| paths::normalize(root))
        .collect();
    searched.extend(agents::worktree_folders());
    let text = text::render(report, &searched, use_color());
    let mut out = io::stdout().lock();
    let printed = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    for warning in &report.warnings {
        let _ = writeln!(io::stderr(), "Warning: {}", text::clean(warning));
    }
    printed
}

/// Shells do this on macOS and Linux, but not on Windows or in `--root=~/code`.
fn expand_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), paths::home()) {
        (Ok(below), Some(home)) => home.join(below),
        _ => path.to_path_buf(),
    }
}

fn use_color() -> bool {
    let set = |name: &str| env::var_os(name).is_some_and(|value| !value.is_empty());
    io::stdout().is_terminal()
        && !set("NO_COLOR")
        && env::var_os("TERM").is_none_or(|term| term != "dumb")
        // The old Windows console prints escape codes as they are; these are
        // set by terminals that understand them.
        && (cfg!(not(windows)) || ["WT_SESSION", "TERM", "TERM_PROGRAM", "ConEmuANSI"].into_iter().any(set))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_the_home_folder() {
        let home = paths::home().unwrap();
        assert_eq!(expand_home(Path::new("~")), home);
        assert_eq!(expand_home(Path::new("~/code")), home.join("code"));
        assert_eq!(expand_home(Path::new("~other/code")), Path::new("~other/code"));
        assert_eq!(expand_home(Path::new("code/~")), Path::new("code/~"));
    }
}
