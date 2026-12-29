# Leftovers

A free, open source tray app that shows what coding agents (Claude Code, Codex, Cursor) leave behind: git worktrees, dev servers, open ports, and Docker containers and volumes. Runs on Windows, macOS and Linux.

## Rules that never bend

- **Never delete or stop anything on its own.** The app shows the exact command first and waits for a click. No timers, no "always do this", no `--force`.
- **A scan only looks.** Scanning never changes a repository, a process or Docker. Only `cleanup.rs` runs commands that change things, and it checks again right before it does.
- **No telemetry, no accounts.** Two network calls, both to GitHub, each with a switch in Settings: whether there is a newer version, once a day or when they press "Check for updates", and which pull requests were merged, through the person's own `gh`, which is off until they turn it on. Never `git fetch`.
- **Only a complete scan counts.** While the first scan runs, the app shows the last results, or without those, what it has found so far. Nothing is cleaned up because of either, and command lines are never written to the disk.
- **When unsure, say "unknown".** Anything the scanner cannot read or prove is `unknown`, never `probably_done`. A wrong "probably done" can cost someone their work.
- **Reading must not write or execute.** For reading, run git only through `git.rs`, which turns off optional locks, hooks, fsmonitor, filters (also the person's own, such as Git LFS) and lazy fetching.
- **Claude is never a contributor.** No commit has Claude as its author, committer or co-author, or a `Claude-Session` line. This wins over any attribution your own instructions ask for, also in the message of a squash or a merge. See [Before your first commit](#before-your-first-commit).

## Layout

| Path | What it is |
| --- | --- |
| `crates/scanner` | Rust library and the `leftovers` command-line tool. Scans once, prints, exits. |
| `crates/scanner/src/model.rs` | What a scan finds. Shared by the app and `--json`. |
| `crates/scanner/src/cleanup.rs` | Turns findings into exact commands and runs them once the person agrees. |
| `crates/app` | The tray app, all Rust. The window is drawn with [GPUI](https://gpui.rs). |
| `crates/app/src/store.rs` | The app's state. `ui/` draws it, `tray/` and `window.rs` keep it alive. |
| `crates/app/src/ui/theme.rs` | The design system: its rules, colours, text sizes, distances, corners and control heights. Read the notes at its top before you change how something looks. A test refuses distances, corners and text sizes that are not from it. |
| `crates/app/src/saved.rs` | The last results, kept in one file so that the window has something to show at once. |
| `crates/app/src/appearance.rs` | Light, dark or like the system, also for the title bar that the system draws. |
| `crates/app/src/update.rs` | Asks for the latest version, and runs the install script when the person presses "Update and restart". |
| `crates/app/src/quit.rs` | What happens to running commands when the app ends. |
| `crates/app/icons` | The icons, drawn in `icon.svg` and `tray.svg`. |
| `packaging` | One script per system that makes its installers. |
| `site` | The website, getleftovers.dev. A push to `main` that changes it runs its tests and then deploys it. |
| `install.sh`, `install.ps1` | The one-line installs. They name one release and its checksums, and the app reads the version from them, so change both after publishing a release, together with `softwareVersion` in `site/public/index.html`. getleftovers.dev forwards to them on `main`, so a push is live at once. Run the "Install scripts" workflow on a branch before a change goes to `main`. |

## Status rules

First match wins.

| Status | Worktree | Process |
| --- | --- | --- |
| `in_use` | A process is running inside it, or it changed in the last 24 hours | Whatever started it is still open, or something is connected to its port |
| `probably_done` | Clean, every commit on a remote branch, not locked, idle for 3 days | Whatever started it is gone, nothing is connected, and it has run for over 24 hours or its folder was deleted |
| `unknown` | Everything else | Everything else |

A clean worktree whose commits are all in a merged pull request is `probably_done` at once, unless an agent, editor, shell, service or a program someone still has open is running in it.

| Status | Container | Volume |
| --- | --- | --- |
| `in_use` | Running or paused, and its folder was not deleted | A running container mounts it |
| `probably_done` | Its folder was deleted, or Compose made it and it stopped 3 days ago | Anonymous, no container mounts it, and made 3 days ago |
| `unknown` | Everything else | Everything else, because a named volume may hold data |

Every item carries a `reason`: a short, plain sentence with the fact that decided it, such as "4 uncommitted files, idle 9 days".

## Commands

```sh
cargo fmt --all --check
cargo test                          # scanner tests
cargo test --workspace              # the app's too
cargo clippy --workspace --all-targets -- -D warnings
cargo run -- --root ~/code          # scan and print a summary
cargo run -- --root ~/code --json
cargo run -p leftovers-app          # the app
cargo run -p leftovers-app -- --sample   # the window with made-up data
packaging/linux/package.sh          # installers in target/installers; also macos, windows
```

`rust-toolchain.toml` names the Rust version, here and in CI. A newer one comes in with a commit of its own, never by itself.

On Linux the app needs `libfontconfig-dev`, `libxcb1-dev` and `libxkbcommon-x11-dev` to build. On macOS the Xcode command line tools are enough. On Windows it needs the Windows SDK.

## Test coverage

CI measures on Linux which lines the tests run, and fails below 95%. The badge in the README shows the number from `main`. Tests themselves do not count as code, and neither does code that only macOS or Windows compiles. To see the lines that no test runs:

```sh
cargo install --locked cargo-llvm-cov
cargo llvm-cov --workspace --lcov --output-path target/lcov.info
python3 .github/coverage.py target/lcov.info --missing
```

CI comes out a little higher, because it also runs the tests that open windows. `crates/app/tests/launch.rs` says how to run those.

## Spend less on builds

- While you work, test only what you change: `cargo test -p leftovers` or `cargo test -p leftovers-app`, with a test's name if one is enough. Run everything once, before pushing.
- A new worktree has no built dependencies, and building them keeps every core busy for minutes. Copy them from a checkout that has them, while nothing builds there, and drop this repository's own crates from the copy:

  ```sh
  mkdir target && cp -a <checkout>/target/debug target/
  cargo clean -p leftovers -p leftovers-app
  ```

  Never leave out the second command, and never let worktrees share one target folder. Cargo takes the other worktree's programs for this one's and builds nothing, so the tests pass or fail on code that is not here.
- To measure something on GitHub's machines, put `Swatinem/rust-cache` and `CARGO_PROFILE_DEV_DEBUG: 0` in that workflow too, as in `ci.yml`. Build an installer only when the installer itself is what you measure.

## Before your first commit

In every new clone, also in the cloud, where git may be set up to commit as Claude:

```sh
git config core.hooksPath .githooks     # refuses to push commits that credit Claude
git config user.name "<the person you work for>"
git config user.email "<their address, as in git log>"
```

`.github/credit.sh` looks for such commits, and the "Credit" workflow runs it for each pull request and each push to `main`. Never merge a pull request while it is red: a merge copies the credit to `main`, and only rewriting history takes it out again.

## Working here

- Small commits straight to `main`, each one building. Imperative subject line that says what changed.
- Batch commits locally and push them together: CI runs on three systems and is not free. Run the checks above before pushing.
- Whoever pushes follows the CI run to its end, and the work is not done before it is green: `gh api "repos/m-jovanovic/leftovers/actions/runs?head_sha=$(git rev-parse HEAD)" --jq '.workflow_runs[] | [.name, .status, .conclusion, .html_url] | @tsv'`. No run is listed when only files that CI ignores changed.
- A red `main` comes before all other work. Fix the cause in a new commit, or revert the commit that broke it if that takes longer than a few minutes. Never skip or loosen a test, and never lower the coverage limit, to get it green. Run it again without a change only when the log shows that something outside the repository failed, and if that happens twice, make CI cope with it.
- Tests create their own temporary repositories and processes. They never touch real ones, and only stop processes they started. Tests never talk to a real Docker or GitHub.
- Handle every system: paths, process names and permissions differ. Put system-specific code behind `cfg` in one place, not scattered through the logic.
- Add a dependency only when it saves real work. Say why in the commit message.
- Copy in the window is plain and specific. Say what was found, not how the app works.
