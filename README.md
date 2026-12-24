# Leftovers

Coding agents such as Claude Code, Codex and Cursor create git worktrees, start dev servers and bring up Docker containers, and often leave them behind. Leftovers shows what is still there, grouped by project, and says for each item whether it looks in use, probably done or unknown, and why. When you want something gone, it shows the exact command and runs it after you click.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/window-dark.png">
  <img src="docs/window-light.png" width="880" alt="The Leftovers window. The heading says 7 leftovers are probably done. Below it, worktrees and dev servers are grouped by project, each with a label that says probably done, unknown or in use, and the reason next to it.">
</picture>

It is a tray app with one window, plus a command-line tool that prints the same report. Both are written in Rust and run on Windows, macOS and Linux.

This is an early version. You have to build it from source.

## What it shows

- **Worktrees**: every linked git worktree of the repositories it finds, with its branch, the agent that made it, uncommitted files and unpushed commits.
- **Processes**: programs running inside those repositories, such as dev servers, with their open ports and what started them.
- **Docker**: containers and volumes, listed with the project they were started for. Those that lead to no project come last.
- **Merged pull requests**: whether all commits of a worktree are in one. This asks GitHub through your own [`gh`](https://cli.github.com), and is off until you switch it on.

It searches the folders you choose, the folders where Codex and Cursor keep their worktrees, and the repositories around running processes and containers.

## Cleaning up

Only the app can clean up. The command-line tool only looks.

For a worktree, process, container or volume, the app shows the exact commands and what cannot be undone. Nothing runs until you click. Right before it runs them, it checks that nothing has changed since.

## What it never does

- It never deletes or stops anything on its own. There are no timers, and it never forces git or Docker. On Windows, `taskkill` needs `/F` to stop a program without a window, and the command you see says so.
- It never changes anything while scanning. It reads git with hooks, filters and background writes switched off, and never fetches.
- It never starts Docker and never connects to Docker on another machine.
- It never stores or shows the environment variables or commands of containers.
- It has no telemetry and no accounts. The only network call is the one to GitHub, if you switch it on.

## How an item gets its status

The first row that matches wins.

| Status | Worktree | Process |
| --- | --- | --- |
| In use | A process is running inside it, or it changed in the last 24 hours | Whatever started it is still open, or something is connected to its port |
| Probably done | No changed or untracked files, every commit is on a remote branch, not locked, and idle for 3 days | Whatever started it is gone, nothing is connected, and it has run for over 24 hours or its folder was deleted |
| Unknown | Everything else | Everything else |

A clean worktree whose commits are all in a merged pull request is probably done at once, unless an agent, editor, shell, service or a program someone still has open is running in it.

| Status | Container | Volume |
| --- | --- | --- |
| In use | Running, and its folder was not deleted | A running container mounts it |
| Probably done | Its folder was deleted, or Compose made it and it stopped 3 days ago | It has no name of its own, and no container mounts it |
| Unknown | Everything else | Everything else, because a named volume may hold data |

A container that Compose did not make stays unknown after it stops, because changes inside it would be lost. So do dev containers, and containers that belong to a tool such as Kubernetes, Testcontainers or Aspire.

If something cannot be read or proven, the item is unknown. "Probably done" is a hint, so look before you remove anything. The 3 days, and the 24 hours for processes, can be changed.

## Build and run

You need git and a recent stable [Rust](https://rustup.rs). Docker and `gh` are optional.

### Command line

```sh
cargo run -- --root ~/code          # scan and print a summary
cargo run -- --root ~/code --json   # the same as JSON
cargo run -- --root ~/code --github # also ask GitHub about merged pull requests
cargo install --path crates/scanner # install it as `leftovers`
```

Repeat `--root` to search more than one folder. `leftovers --help` lists the other options.

### App

```sh
cargo run -p leftovers-app             # the app
cargo run -p leftovers-app -- --sample # the window with made-up data
```

The window is drawn with [GPUI](https://gpui.rs), which needs a few things from your system:

- **Linux**: a Vulkan driver for your graphics card, and these packages on Debian and Ubuntu:

  ```sh
  sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
    libwayland-dev libx11-xcb-dev libfontconfig-dev libvulkan1
  ```

- **macOS**: Xcode or its command line tools.
- **Windows**: the "Desktop development with C++" workload of Visual Studio or its Build Tools.

### Tests

```sh
cargo test              # the scanner
cargo test --workspace  # the app too
```

To make installers, run `packaging/linux/package.sh`, or the one for macOS or Windows. They end up in `target/installers`.

## Known limits

- With GitHub switched off, a branch that was squash-merged and then deleted on the remote looks unpushed, because its own commits are on no remote branch.
- What the scanner knows about remote branches is as old as your last `git fetch`.
- When the program that started a process exits, the link between them is often lost. The process may then be listed without an agent.
- Repositories more than five folders below a chosen folder are not found that way.
- Before you clean up a worktree, know what the check cannot see: a git repository of its own below an ignored folder such as `node_modules` or `build`, a program that another user runs in it, and an editor that has the folder open but runs nothing inside it.
- Docker is read through the `docker` command. Podman works through its own `docker` command on Linux only, unless the real one is set to use Podman's socket.
- A container is linked to a project by its Compose or dev container labels, or by a folder it mounts. Without those it is listed without a project.
- If you moved a project, its old containers look as if their folder was deleted.
- On Windows, worktrees and processes inside WSL are not scanned, and containers started from a folder inside WSL are listed without a project.
- On some Linux desktops, such as GNOME with the AppIndicator extension, a click on the tray icon opens its menu. Choose Open Leftovers there. Desktops without tray icons get only the window, and closing it quits the app.

## Licence

[MIT](LICENSE)
