# Leftovers

Coding agents such as Claude Code, Codex and Cursor create git worktrees and start dev servers, and often leave them behind. Leftovers shows what is still there, grouped by project, and says for each item whether it looks in use, probably done or unknown, and why.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/window-dark.png">
  <img src="docs/window-light.png" width="880" alt="The Leftovers window. The heading says 7 leftovers are probably done. Below it, worktrees and dev servers are grouped by project, each with a label that says probably done, unknown or in use, and the reason next to it.">
</picture>

It is a tray app with one window, plus a command-line tool that prints the same report. It runs on Windows, macOS and Linux.

This is an early version. There are no installers yet, so you have to build it from source.

## What it shows

- **Worktrees**: every linked git worktree of the repositories it finds, with its branch, the agent that made it, uncommitted files and unpushed commits.
- **Processes**: programs running inside those repositories, such as dev servers, with their open ports and what started them.

It searches the folders you choose, the folders where Codex and Cursor keep their worktrees, and the repositories around running processes.

## What it does not do

- It only looks. It never deletes a file, removes a worktree, stops a process or changes a repository.
- It makes no network calls. That includes git: it never fetches.
- It has no telemetry and no accounts.

## How an item gets its status

The first row that matches wins.

| Status | Worktree | Process |
| --- | --- | --- |
| In use | A process is running inside it, or it changed in the last 24 hours | Whatever started it is still open, or something is connected to its port |
| Probably done | No changed or untracked files, every commit is on a remote branch, not locked, and idle for 3 days | Whatever started it is gone, nothing is connected, and it has run for over 24 hours or its folder was deleted |
| Unknown | Everything else | Everything else |

If something cannot be read or proven, the item is unknown. "Probably done" is a hint, so look before you delete anything yourself. The 3 days, and the 24 hours for processes, can be changed.

## Build and run

### Command line

You need git and a recent stable [Rust](https://rustup.rs).

```sh
cargo run -- --root ~/code          # scan and print a summary
cargo run -- --root ~/code --json   # the same as JSON
cargo install --path crates/scanner # install it as `leftovers`
```

Repeat `--root` to search more than one folder. `leftovers --help` lists the other options.

### App

You also need Node.js, [pnpm](https://pnpm.io/installation) and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your system.

```sh
cd app
pnpm install
pnpm tauri dev
```

## Known limits

- A branch that was squash-merged and then deleted on the remote looks unpushed, because its own commits are on no remote branch. Recognising that would take a network call.
- What the scanner knows about remote branches is as old as your last `git fetch`.
- When the program that started a process exits, the link between them is often lost. The process may then be listed without an agent.
- Repositories more than five folders below a chosen folder are not found that way.
- On Linux the tray icon opens the window from its menu, not with a click.
- On Windows, worktrees and processes inside WSL are not scanned.

## Later

Docker containers and volumes come next. After that, cleanup once a pull request is merged. It will always show the exact command first and run it only when you say so.

## Licence

[MIT](LICENSE)
