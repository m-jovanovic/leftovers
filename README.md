<div align="center">

<img src="docs/social-preview.png" width="880" alt="Leftovers. See what your coding agents left behind. Free and open source, for Windows, macOS and Linux.">

# Leftovers

**See what your coding agents left behind, and clean it up safely.**

Claude Code, Codex and Cursor create git worktrees, start dev servers and bring up containers.<br>
Leftovers finds the ones that are still there, and tells you which are probably done, and why.

[![Latest version](https://img.shields.io/github/v/release/m-jovanovic/leftovers?label=version&color=ffcb1f)](https://github.com/m-jovanovic/leftovers/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/m-jovanovic/leftovers/total?label=downloads&color=2a78c8)](https://github.com/m-jovanovic/leftovers/releases)
[![Build](https://img.shields.io/github/actions/workflow/status/m-jovanovic/leftovers/ci.yml?branch=main&label=build)](https://github.com/m-jovanovic/leftovers/actions/workflows/ci.yml?query=branch%3Amain)
[![Test coverage](https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fm-jovanovic%2Fleftovers%2Fbadges%2Fcoverage.json)](AGENTS.md#test-coverage)
[![MIT licence](https://img.shields.io/badge/licence-MIT-ffcb1f)](LICENSE)
![Windows, macOS and Linux](https://img.shields.io/badge/runs%20on-Windows%20%C2%B7%20macOS%20%C2%B7%20Linux-1f3642)
![100% Rust](https://img.shields.io/badge/100%25-Rust-b7410e)

[Website](https://getleftovers.dev) · [Install](#try-it) · [What it finds](#what-it-finds) · [Safety](#it-never-surprises-you) · [Command line](#command-line) · [Known limits](#known-limits)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/demo-dark.gif">
  <img src="docs/demo-light.gif" width="880" alt="A recording of Leftovers. A project folds into one line and opens again. Four rows marked probably done are ticked, the Hand off menu opens with Claude Desktop, Claude CLI and Codex, then the cleanup panel shows the exact commands, runs them after a click and lists what was freed.">
</picture>

<sub>The real app, cleaning up made-up data.</sub>

</div>

## What it finds

| | |
| --- | --- |
| **Worktrees** | Every linked git worktree, with its branch, the agent that made it, uncommitted files and unpushed commits. |
| **Dev servers and ports** | Programs running inside your repositories, their open ports and what started them. |
| **Docker** | Containers and volumes, next to the project they were started for. |
| **Merged pull requests** | Whether all commits of a worktree are in one. Asks GitHub through your own [`gh`](https://cli.github.com), and is off until you switch it on. |

Everything is grouped by project and marked **in use**, **probably done** or **unknown**, with the reason beside it: "Pull request #418 was merged", "4 uncommitted files, idle 9 days". When something cannot be read or proven, it says unknown.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/window-dark.png">
  <img src="docs/window-light.png" width="880" alt="The Leftovers window. The heading says 11 leftovers are probably done. Below it, worktrees, dev servers and containers are grouped by project, each marked probably done, unknown or in use, with the reason next to it.">
</picture>

The banner adds up the disk space, ports and memory you would get back. Disk space is measured in the background, after the scan. Search the list, or filter it by status, type, agent and project. A click on a project's name folds it into one line, and one button folds or opens them all.

It lives in the tray. It searches the folders you choose, the folders where Codex and Cursor keep their worktrees, and the repositories around running processes and containers.

## Clean up, or hand it off

Tick one item, a range with <kbd>Shift</kbd>, or a whole project. Then choose:

- **Clean up** shows the exact commands and what cannot be undone. Untick what you want to keep, then click to run the rest. At the end you see what you got back: disk space, ports and memory.
- **Hand off** opens Claude Desktop, the Claude CLI or Codex with the list and the reasons filled in, whichever you have installed. The prompt asks the agent to look first and to wait for your yes. Nothing is sent until you press Enter there. For any other agent, choose **Copy prompt**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/cleanup-dark.png">
  <img src="docs/cleanup-light.png" width="880" alt="The cleanup panel. It lists the exact git, kill and docker commands for each item, with a warning where something would be lost.">
</picture>

## It never surprises you

- **Nothing is deleted or stopped on its own.** There are no timers. You see the exact commands first, and nothing runs until you click.
- **It checks again.** Right before a command runs, it makes sure nothing has changed since you looked.
- **It never forces git or Docker.** The one exception is the branch of a merged pull request: it goes with `git branch -D`, because after a squash merge git does not see it as merged. On Windows, `taskkill` needs `/F` to stop a program without a window, and the command you see says so.
- **Scanning only looks.** It reads git with hooks, filters and background writes switched off, and never fetches. It never starts Docker or connects to Docker on another machine.
- **Your data stays yours.** No telemetry and no accounts. It never stores or shows the environment variables or commands of containers. The last results are kept in a small file in your cache folder, without command lines, so that the window opens at once. Nothing is cleaned up from those; it scans again first.
- **It only ever talks to GitHub.** Once a day, or when you press **Check for updates**, it asks whether there is a newer version, and sends nothing about your machine. If you switch it on, it also asks which pull requests were merged. With both switched off in Settings, it never uses the network.
- **It updates when you say so.** For a newer version, you see the exact command and an **Update and restart** button. Nothing is installed until you press it.

## Try it

**Windows**, in PowerShell:

```powershell
irm https://getleftovers.dev/install.ps1 | iex
```

**macOS and Linux**:

```sh
curl -fsSL https://getleftovers.dev/install.sh | sh
```

This installs or updates Leftovers for your user only, without administrator rights. It checks the download against a known SHA-256, and only then asks before it closes a Leftovers that is open. If you have the latest version, it does nothing. It also puts the `leftovers` command on your `PATH`, which on macOS and Linux may add one line to your shell's startup file. You can read [install.ps1](install.ps1) and [install.sh](install.sh) first.

| System | What it needs |
| --- | --- |
| Windows | 64-bit |
| macOS | 12 or newer, Apple silicon or Intel |
| Linux | x86_64 with glibc 2.35 or newer, such as Ubuntu 22.04 and later |

Or download it from the [latest release](https://github.com/m-jovanovic/leftovers/releases/latest). The installers are not signed, so Windows and macOS warn you about a file that came through the browser.

> [!NOTE]
> This is an early version. The tests run on all three systems, but they use stand-ins for Docker and GitHub. Scanning and removing volumes have been tried with a real Docker, on Windows. Removing containers and asking GitHub have not been tried for real yet.

### Remove it

On Windows, use **Settings > Apps**. On macOS and Linux:

```sh
curl -fsSL https://getleftovers.dev/install.sh | sh -s uninstall
```

This leaves your settings. If you installed the `.deb`, remove it with `sudo apt remove leftovers`.

### Build it from source

You need git and [rustup](https://rustup.rs), which gets the right Rust version by itself. Docker and `gh` are optional.

```sh
git clone https://github.com/m-jovanovic/leftovers
cd leftovers
cargo run -p leftovers-app -- --sample # look around with made-up data
cargo run -p leftovers-app             # the real thing
```

<details>
<summary><b>What your system needs to build the window</b></summary>
<br>

The window is drawn with [GPUI](https://gpui.rs), which needs a few things from your system:

- **Linux**: a Vulkan driver for your graphics card, and these packages on Debian and Ubuntu:

  ```sh
  sudo apt install build-essential pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
    libwayland-dev libx11-xcb-dev libfontconfig-dev libvulkan1
  ```

- **macOS**: Xcode or its command line tools.
- **Windows**: the "Desktop development with C++" workload of Visual Studio or its Build Tools.

To make installers, run `packaging/linux/package.sh`, or the one for macOS or Windows. They end up in `target/installers`, and they are not signed.

</details>

## Command line

The same scan, without the window. It only looks, and never cleans up. The one-line installs add the `leftovers` command, which works in a new terminal:

```sh
leftovers --root ~/code          # scan and print a summary
leftovers --root ~/code --json   # the same as JSON, for scripts and agents
leftovers --root ~/code --github # also ask GitHub about merged pull requests
```

Repeat `--root` to search more than one folder. `leftovers --help` lists the other options.

If you dragged the app from the `.dmg`, you do not have the command. Run the one-line install, or `cargo install --path crates/scanner` in a clone of this repository.

## How an item gets its status

<details>
<summary><b>The exact rules</b></summary>
<br>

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

</details>

## Known limits

<details>
<summary><b>What it cannot see, and where it can be wrong</b></summary>
<br>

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

</details>

## Contributing

Bug reports, ideas and pull requests are welcome. [CONTRIBUTING.md](.github/CONTRIBUTING.md) says how to start, and [AGENTS.md](AGENTS.md) has the layout and the rules that never bend, for people and coding agents alike.

Found a security problem? Please [report it privately](.github/SECURITY.md).

## Licence

[MIT](LICENSE)
