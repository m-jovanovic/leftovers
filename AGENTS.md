# Leftovers

A free, open source tray app that shows what coding agents (Claude Code, Codex, Cursor) leave behind: git worktrees, dev servers and open ports. Runs on Windows, macOS and Linux.

## Rules that never bend

- **View-only.** Nothing in this release stops a process, removes a worktree or changes a repository. Do not add code that does.
- **Never delete anything on its own.** When cleanup arrives in a later release, the app shows the exact command and waits for a click.
- **No network calls, no telemetry, no accounts.** That includes git: never fetch.
- **When unsure, say "unknown".** Anything the scanner cannot read or prove is `unknown`, never `probably_done`. A wrong "probably done" can cost someone their work.
- **Reading must not write or execute.** Run git only through `git.rs`, which turns off optional locks, hooks, fsmonitor, repo-defined filters and lazy fetching.

## Layout

| Path | What it is |
| --- | --- |
| `crates/scanner` | Rust library and the `leftovers` command-line tool. Scans once, prints, exits. |
| `crates/scanner/src/model.rs` | The JSON contract. Mirrored by hand in `app/src/lib/types.ts`; change both together. |
| `app/src` | The window: Svelte 5, TypeScript, Vite. |
| `app/src-tauri` | The Tauri shell: tray, window, settings file. Runs the scanner as a sidecar and passes its JSON through untouched. It is not part of the root Cargo workspace. |

## Status rules

First match wins.

| Status | Worktree | Process |
| --- | --- | --- |
| `in_use` | A process is running inside it, or it changed in the last 24 hours | Whatever started it is still open, or something is connected to its port |
| `probably_done` | No changed or untracked files, every commit is on a remote branch, not locked, idle for 3 days | Whatever started it is gone, nothing is connected, and it has run for over 24 hours or its folder was deleted |
| `unknown` | Everything else | Everything else |

Every item carries a `reason`: a short, plain sentence with the fact that decided it, such as "4 uncommitted files, idle 9 days".

## Commands

```sh
cargo test                          # scanner tests
cargo clippy --all-targets -- -D warnings
cargo run -- --root ~/code          # scan and print a summary
cargo run -- --root ~/code --json   # the JSON the app reads
cd app && pnpm install
pnpm dev                            # the window in a browser, with sample data
pnpm check && pnpm test             # type check and unit tests
pnpm tauri dev                      # the real app
node scripts/prepare-sidecar.mjs    # needed once before running cargo in app/src-tauri
```

## Working here

- Small commits straight to `main`, each one building. Imperative subject line that says what changed.
- Batch commits locally and push them together: CI runs on three systems and is not free. Run the checks above before pushing.
- Tests create their own temporary repositories and processes. They never touch real ones, and only stop processes they started.
- Handle every system: paths, process names and permissions differ. Put system-specific code behind `cfg` in one place, not scattered through the logic.
- Add a dependency only when it saves real work. Say why in the commit message.
- Copy in the window is plain and specific. Say what was found, not how the app works.
