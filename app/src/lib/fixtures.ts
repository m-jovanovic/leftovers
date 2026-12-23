// Short builders for test data.

import type { Process, Project, Report, Worktree } from "./types";

export const NOW = new Date(2026, 11, 23, 14, 30).getTime();
export const HOUR = 3_600_000;
export const DAY = 24 * HOUR;

export function worktree(over: Partial<Worktree> = {}): Worktree {
  const name = over.name ?? "fix-login";
  return {
    path: `/home/sam/code/app/.claude/worktrees/${name}`,
    name,
    branch: name,
    head: "a1b2c3d",
    agent: "claude_code",
    status: "unknown",
    reason: "2 uncommitted files, idle 4 days",
    lastActivityAt: NOW - 4 * DAY,
    changedFiles: 0,
    untrackedFiles: 0,
    unpushedCommits: 0,
    locked: false,
    lockReason: null,
    folderMissing: false,
    ...over,
  };
}

export function process(over: Partial<Process> = {}): Process {
  return {
    pid: 4242,
    name: "vite",
    command: "node node_modules/.bin/vite --port 5173",
    cwd: "/home/sam/code/app",
    worktreePath: null,
    agent: "unknown",
    status: "unknown",
    reason: "Running for 5 hours, nothing connected",
    startedAt: NOW - 5 * HOUR,
    startedBy: null,
    ports: [],
    childCount: 0,
    memoryBytes: 200 * 1024 ** 2,
    folderMissing: false,
    ...over,
  };
}

export function project(name: string, worktrees: Worktree[], processes: Process[] = []): Project {
  return { path: `/home/sam/code/${name}`, name, worktrees, processes };
}

export function report(projects: Project[]): Report {
  return {
    schemaVersion: 1,
    scannedAt: NOW,
    durationMs: 400,
    limits: { worktreeIdleHours: 72, processAgeHours: 24 },
    projects,
    warnings: [],
  };
}
