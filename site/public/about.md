# About Leftovers

Leftovers is a free, open source tray app that shows what coding agents such as Claude Code, Codex and Cursor leave behind on your machine: git worktrees, dev servers, open ports, and Docker containers and volumes. A command-line tool prints the same report.

## Why it exists

Agents create worktrees, start dev servers and bring up containers while they work, and often leave them there afterwards. What remains is spread over many folders and tools, and it is hard to tell which of it still matters. Leftovers lists it in one window, grouped by project, and says for each item whether it is in use, probably done or unknown, and why.

## How it decides

The status comes from fixed rules, not from a guess by a language model. A worktree is probably done only when it has no changed or untracked files, every commit is on a remote branch, it is not locked, and nothing happened in it for 3 days. The one shortcut is a clean worktree whose commits are all in a merged pull request, which Leftovers checks only if you let it ask GitHub.

Anything the scanner cannot read or prove is unknown. "Probably done" is still a hint, so look before you remove anything.

## What state it is in

This is an early version. You can install a release or build it from source with Rust. The scanner and the app are covered by automated tests. Scanning and removing volumes have been tried with a real Docker, on Windows. Removing containers and asking GitHub have not been tried for real yet. On Windows, worktrees and processes inside WSL are not scanned.

## Who makes it

Leftovers is made by Milan Jovanović, [m-jovanovic](https://github.com/m-jovanovic) on GitHub. The app and the scanner are written in Rust, and the code is on [GitHub](https://github.com/m-jovanovic/leftovers) under the MIT licence. It has no accounts and no telemetry.
