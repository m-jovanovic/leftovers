// Mirrors crates/scanner/src/model.rs. Change both together.
// All times are milliseconds since the Unix epoch.

export type Status = "in_use" | "probably_done" | "unknown";
export type Agent = "claude_code" | "codex" | "cursor" | "unknown";

export interface Report {
  schemaVersion: 1;
  scannedAt: number;
  durationMs: number;
  limits: Limits;
  projects: Project[];
  /** Things the scan could not read, in plain words. */
  warnings: string[];
}

export interface Limits {
  worktreeIdleHours: number;
  processAgeHours: number;
}

export interface Project {
  path: string;
  name: string;
  worktrees: Worktree[];
  processes: Process[];
}

export interface Worktree {
  path: string;
  name: string;
  /** null when HEAD is detached. */
  branch: string | null;
  head: string | null;
  agent: Agent;
  status: Status;
  reason: string;
  lastActivityAt: number | null;
  changedFiles: number | null;
  untrackedFiles: number | null;
  /** null when unreadable or there is no remote. */
  unpushedCommits: number | null;
  locked: boolean;
  lockReason: string | null;
  folderMissing: boolean;
}

export interface Process {
  pid: number;
  name: string;
  command: string;
  cwd: string;
  /** null for the main checkout. */
  worktreePath: string | null;
  agent: Agent;
  status: Status;
  reason: string;
  startedAt: number | null;
  startedBy: string | null;
  ports: Port[];
  childCount: number;
  memoryBytes: number;
  folderMissing: boolean;
}

export interface Port {
  port: number;
  pid: number;
  exposed: boolean;
  /** A real count on Linux only. Elsewhere it just says whether there are any. */
  connections: number;
}

/** What the app stores in its own settings file. */
export interface Settings {
  roots: string[];
  worktreeIdleHours: number;
  processAgeHours: number;
}
