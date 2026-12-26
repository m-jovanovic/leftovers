# Leftovers

Leftovers is a free, open source tray app that shows what coding agents such as Claude Code, Codex and Cursor leave behind on your machine: git worktrees, dev servers, open ports, and Docker containers and volumes. It groups them by project and says for each one whether it looks in use, probably done or unknown, and why. When you want something gone, it shows the exact command and runs it after you click.

It is a tray app with one window, plus a command-line tool that prints the same report. Both are written in Rust and run on Windows, macOS and Linux.

This is an early version. You can install a release, download an installer from <https://github.com/m-jovanovic/leftovers/releases/latest>, or build it from source. The code is at <https://github.com/m-jovanovic/leftovers>.

## What it finds

- **Worktrees**: every linked git worktree of the repositories it finds, with its branch, the agent that made it, uncommitted files and unpushed commits.
- **Processes**: programs running inside those repositories, such as dev servers, with their open ports and what started them.
- **Docker**: containers and volumes, listed with the project they were started for. Those that lead to no project come last.
- **Merged pull requests**: whether all commits of a worktree are in one. This asks GitHub through your own [`gh`](https://cli.github.com), and is off until you switch it on.

It searches the folders you choose, the folders where Codex and Cursor keep their worktrees, and the repositories around running processes and containers.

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
| Probably done | Its folder was deleted, or Compose made it and it stopped 3 days ago | It has no name of its own, no container mounts it, and it was made at least 3 days ago |
| Unknown | Everything else | Everything else, because a named volume may hold data |

A container that Compose did not make stays unknown after it stops, because changes inside it would be lost. So do dev containers, and containers that belong to a tool such as Kubernetes, Testcontainers or Aspire.

If something cannot be read or proven, the item is unknown. "Probably done" is a hint, so look before you remove anything. The 3 days, and the 24 hours for processes, can be changed.

## Choosing and handing off

The window says how much disk space, how many ports and how much memory you get back by clearing what is probably done. The disk space is that of worktrees and volumes.

The window filters by status, type, agent and project, and has a search. A click on a project's name folds it into one line that says what is in it, and one button folds or unfolds all projects. The app remembers which ones are folded. You can select many items at once, to clean them up together or to hand the list to an agent. The menu offers Claude Desktop, Claude CLI and Codex, if they are installed, and opens the one you choose with a prompt filled in. "Copy prompt" is there for any other agent. Nothing is sent until you press Enter there. The prompt tells the agent not to remove or stop anything before you say yes.

## Cleaning up

Only the app can clean up. The command-line tool only looks.

For a worktree, process, container or volume, the app shows the exact commands and what cannot be undone. Nothing runs until you click. Right before it runs them, it checks that nothing has changed since.

## What it never does

- It never deletes or stops anything on its own. There are no timers, and it never forces git or Docker, except that the branch of a merged pull request is deleted with `git branch -D`, because after a squash merge git does not see it as merged. On Windows, `taskkill` needs `/F` to stop a program without a window, and the command you see says so.
- It never changes anything while scanning. It reads git with hooks, filters and background writes switched off, and never fetches.
- It never starts Docker and never connects to Docker on another machine.
- It never stores or shows the environment variables or commands of containers.
- It has no telemetry and no accounts. It only contacts GitHub: once a day, or when you press Check for updates, to check for a new version, and about merged pull requests if you switch that on. Both can be switched off in Settings.
- It never updates on its own. When there is a new version, it shows the command and installs it only after you press "Update and restart".
- It never saves the command lines of processes. The last results are kept in a file in your cache folder, without them, so that the window opens at once. Nothing is cleaned up from those: it scans again first.

## Install

Install the latest release from GitHub on macOS or Linux:

```sh
curl -fsSL https://getleftovers.dev/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://getleftovers.dev/install.ps1 | iex
```

It installs the app for you alone, without administrator rights or sudo, and checks the download first. It asks before it closes a Leftovers that is open. Run it again to update. If you have the latest version, it does nothing.

- **Windows**: 64-bit, built for x64. The app opens when it is installed.
- **macOS**: 12 or newer, on Apple silicon and Intel. Tested on Apple silicon only. The app opens when it is installed.
- **Linux**: x86_64 with glibc 2.35 or newer, such as Ubuntu 22.04. Open it from the applications menu.

The `leftovers` command-line tool comes with the app and works in a new terminal. On Windows, the installer adds its folder to your `PATH`. On macOS and Linux, the script links it in `~/.local/bin`, and adds one line to your shell's file if that folder is not on your `PATH`.

To remove Leftovers on Windows, use Settings > Apps. On macOS and Linux:

```sh
curl -fsSL https://getleftovers.dev/install.sh | sh -s uninstall
```

The installers are not signed yet, so Windows and macOS warn about one that you download in a browser.

## Build and run

You need git and [rustup](https://rustup.rs), which gets the right Rust version by itself. Docker and `gh` are optional.

```sh
git clone https://github.com/m-jovanovic/leftovers
cd leftovers
cargo run -p leftovers-app             # the app
cargo run -p leftovers-app -- --sample # the window with made-up data
```

The window needs a few things from your system:

- **Linux**: a Vulkan driver for your graphics card, and these packages on Debian and Ubuntu:

  ```sh
  sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
    libwayland-dev libx11-xcb-dev libfontconfig-dev libvulkan1
  ```

- **macOS**: Xcode or its command line tools.
- **Windows**: the "Desktop development with C++" workload of Visual Studio or its Build Tools.

To make installers yourself, run the script for your system in `packaging`. They end up in `target/installers`.

## Command line

The command-line tool scans once, prints a report and exits. It changes nothing.

```sh
cargo install --path crates/scanner # install it as `leftovers`, from the cloned repository
leftovers --root ~/code             # scan and print a summary
leftovers --root ~/code --json      # the same as JSON
leftovers --root ~/code --github    # also ask GitHub about merged pull requests
```

Repeat `--root` to search more than one folder. `leftovers --help` lists the other options.

With `--json` it prints one document:

- `schemaVersion`, `scannedAt`, `durationMs` and `limits` describe the scan. Times are in milliseconds since the Unix epoch.
- `projects` lists each project with its `path`, `name`, `worktrees`, `processes` and `docker`, which holds `containers` and `volumes`.
- `other` holds the containers and volumes that lead to no known project.
- `warnings` lists what the scan could not read, in plain words.

Every worktree, process, container and volume has a `status`, which is `in_use`, `probably_done` or `unknown`, and a `reason`, a short sentence with the fact that decided it. It also has an `agent`, which is `claude_code`, `codex`, `cursor` or `unknown`.

## Known limits

- Scanning and removing volumes have been tried with a real Docker, on Windows. Removing containers and asking GitHub have not been tried for real yet.
- With GitHub switched off, a branch that was squash-merged and then deleted on the remote looks unpushed, because its own commits are on no remote branch.
- What the scanner knows about remote branches is as old as your last `git fetch`.
- When the program that started a process exits, the link between them is often lost. The process may then be listed without an agent.
- Repositories more than five folders below a chosen folder are not found that way.
- Before you clean up a worktree, know what the check cannot see: a git repository of its own below an ignored folder such as `node_modules` or `build`, a program that another user runs in it, and an editor that has the folder open but runs nothing inside it.
- Docker is read through the `docker` command. Podman works through its own `docker` command on Linux only, unless the real one is set to use Podman's socket.
- A container is linked to a project by its Compose or dev container labels, or by a folder it mounts. Without those it is listed without a project.
- If you moved a project, its old containers look as if their folder was deleted.
- On Windows, worktrees and processes inside WSL are not scanned, and containers started from a folder inside WSL are listed without a project.
- Handing off to the Claude CLI works once you have used it in a terminal, and Codex needs its desktop app. If the list is too long for a link, you paste it yourself.
- On some Linux desktops, such as GNOME with the AppIndicator extension, a click on the tray icon opens its menu. Choose Open Leftovers there. Desktops without tray icons get only the window, and closing it quits the app.

## More

- [About](https://getleftovers.dev/about)
- [Privacy](https://getleftovers.dev/privacy)
- [Contact](https://getleftovers.dev/contact)
- [Source code](https://github.com/m-jovanovic/leftovers), under the MIT licence
