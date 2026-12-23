// A believable machine for working on the window without the shell.
// ?state=empty|first-run|error|loading|clean|huge forces a situation.
// ?state=flaky scans once, then fails every scan and every change of settings.
// &warnings adds things that could not be read.
// Reasons and warnings are worded the way the scanner words them.

import type { Backend } from "./backend";
import type { Agent, Port, Process, Project, Report, Settings, Status, Worktree } from "./types";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const MB = 1024 ** 2;
const CODE = "/Users/sam/code";

const ago = (ms: number) => Date.now() - ms;

function worktree(path: string, over: Partial<Worktree> & Pick<Worktree, "status" | "reason">): Worktree {
  return {
    path,
    name: path.split("/").at(-1) ?? path,
    branch: null,
    head: "7c1e09b",
    agent: "unknown",
    lastActivityAt: null,
    changedFiles: 0,
    untrackedFiles: 0,
    unpushedCommits: 0,
    locked: false,
    lockReason: null,
    folderMissing: false,
    ...over,
  };
}

function process(
  pid: number,
  name: string,
  cwd: string,
  over: Partial<Process> & Pick<Process, "status" | "reason">,
): Process {
  return {
    pid,
    name,
    command: name,
    cwd,
    worktreePath: null,
    agent: "unknown",
    startedAt: null,
    startedBy: null,
    ports: [],
    childCount: 0,
    memoryBytes: 90 * MB,
    folderMissing: false,
    ...over,
  };
}

const port = (number: number, pid: number, connections = 0, exposed = false): Port => ({
  port: number,
  pid,
  exposed,
  connections,
});

function projects(): Project[] {
  const shop = `${CODE}/storefront`;
  const maps = `${CODE}/tidewater-maps`;
  const api = `${CODE}/ledger-api`;
  const design = `${CODE}/design-tokens`;
  const notes = `${CODE}/field-notes`;
  const infra = "/Users/sam/work/platform-infrastructure";
  return [
    {
      path: shop,
      name: "storefront",
      worktrees: [
        worktree(`${shop}/.claude/worktrees/checkout-address-form`, {
          branch: "claude/checkout-address-form",
          head: "e41f7a2",
          agent: "claude_code",
          status: "probably_done",
          reason: "Clean and pushed, idle 12 days",
          lastActivityAt: ago(12 * DAY + 3 * HOUR),
        }),
        worktree(`${shop}/.claude/worktrees/fix-cart-rounding`, {
          branch: "claude/fix-cart-rounding",
          head: "0b93d5c",
          agent: "claude_code",
          status: "probably_done",
          reason: "Clean and pushed, idle 6 days",
          lastActivityAt: ago(6 * DAY + 5 * HOUR),
        }),
        worktree(`${shop}/.claude/worktrees/product-search`, {
          branch: "claude/product-search-with-typo-tolerance-and-synonyms",
          head: "9ad2c10",
          agent: "claude_code",
          status: "in_use",
          reason: "Claude Code is open in it",
          lastActivityAt: ago(4 * MINUTE),
          changedFiles: 7,
          untrackedFiles: 2,
          unpushedCommits: 3,
        }),
        worktree("/Users/sam/.codex/worktrees/91c4/storefront", {
          name: "storefront",
          head: "44be1f0",
          agent: "codex",
          status: "unknown",
          reason: "4 uncommitted files, idle 9 days",
          lastActivityAt: ago(9 * DAY),
          changedFiles: 3,
          untrackedFiles: 1,
        }),
      ],
      processes: [
        process(48213, "next dev", `${shop}/.claude/worktrees/checkout-address-form`, {
          command: "node /Users/sam/code/storefront/node_modules/.bin/next dev --turbo --port 3001",
          worktreePath: `${shop}/.claude/worktrees/checkout-address-form`,
          agent: "claude_code",
          status: "probably_done",
          reason: "Claude Code that started it has closed, running 12 days",
          startedAt: ago(12 * DAY + 4 * HOUR),
          ports: [port(3001, 48230)],
          childCount: 3,
          memoryBytes: 812 * MB,
        }),
        process(71904, "next dev", `${shop}/.claude/worktrees/product-search`, {
          command: "node /Users/sam/code/storefront/node_modules/.bin/next dev --turbo",
          worktreePath: `${shop}/.claude/worktrees/product-search`,
          agent: "claude_code",
          status: "in_use",
          reason: "Claude Code is still open",
          startedAt: ago(2 * HOUR + 10 * MINUTE),
          startedBy: "Claude Code",
          ports: [port(3000, 71911, 1)],
          childCount: 3,
          memoryBytes: 655 * MB,
        }),
      ],
    },
    {
      path: maps,
      name: "tidewater-maps",
      worktrees: [
        worktree("/Users/sam/.cursor/worktrees/tidewater-maps/k3x9q", {
          branch: "cursor/tile-cache-eviction",
          head: "c02d1ee",
          agent: "cursor",
          status: "probably_done",
          reason: "Clean and pushed, idle 23 days",
          lastActivityAt: ago(23 * DAY),
        }),
        worktree("/Users/sam/.cursor/worktrees/tidewater-maps/m81ab", {
          branch: "cursor/tide-table-import",
          head: "5f7730d",
          agent: "cursor",
          status: "unknown",
          reason: "2 commits not pushed, idle 16 days",
          lastActivityAt: ago(16 * DAY),
          unpushedCommits: 2,
        }),
        worktree("/Volumes/Scratch/tidewater-offline", {
          branch: "offline-tiles",
          head: "1187acb",
          status: "unknown",
          reason: "Folder is gone, but git still lists it",
          changedFiles: null,
          untrackedFiles: null,
          unpushedCommits: null,
          folderMissing: true,
        }),
      ],
      processes: [
        process(39077, "vite", "/Users/sam/.cursor/worktrees/tidewater-maps/p20zz", {
          command: "node node_modules/.bin/vite --host 0.0.0.0 --port 5174",
          agent: "cursor",
          status: "probably_done",
          reason: "Its folder was deleted",
          startedAt: ago(8 * DAY + 7 * HOUR),
          ports: [port(5174, 39081, 0, true), port(24678, 39081)],
          childCount: 1,
          memoryBytes: 236 * MB,
          folderMissing: true,
        }),
        process(80112, "tileserver", maps, {
          command:
            "/Users/sam/code/tidewater-maps/target/release/tileserver --bind 0.0.0.0:8080 --cache-dir /Users/sam/Library/Caches/tidewater/tiles --max-zoom 18 --styles config/styles/nautical.json --styles config/styles/satellite-hybrid.json --log-level info",
          status: "in_use",
          reason: "Something is connected to port 8080",
          startedAt: ago(3 * DAY),
          startedBy: "zsh",
          ports: [port(8080, 80112, 1, true)],
          memoryBytes: 1.3 * 1024 * MB,
        }),
      ],
    },
    {
      path: api,
      name: "ledger-api",
      worktrees: [
        worktree("/Users/sam/.codex/worktrees/2fd0/ledger-api", {
          branch: "codex/idempotency-keys",
          head: "ab90f3e",
          agent: "codex",
          status: "probably_done",
          reason: "Clean and pushed, idle 4 days",
          lastActivityAt: ago(4 * DAY + 2 * HOUR),
        }),
        worktree(`${CODE}/ledger-api-release`, {
          branch: "release/2026.12",
          head: "d3308c4",
          status: "unknown",
          reason: "Locked: keep until the December close is signed off, idle 31 days",
          lastActivityAt: ago(31 * DAY),
          locked: true,
          lockReason: "keep until the December close is signed off",
        }),
      ],
      processes: [
        process(20660, "uvicorn", "/Users/sam/.codex/worktrees/2fd0/ledger-api", {
          command: "python -m uvicorn ledger.main:app --reload --port 8000",
          worktreePath: "/Users/sam/.codex/worktrees/2fd0/ledger-api",
          agent: "codex",
          status: "probably_done",
          reason: "Codex that started it has closed, running 4 days",
          startedAt: ago(4 * DAY + 3 * HOUR),
          ports: [port(8000, 20660)],
          childCount: 1,
          memoryBytes: 148 * MB,
        }),
        process(20671, "pytest --looponfail", api, {
          command: "python -m pytest --looponfail tests/reconciliation",
          status: "unknown",
          reason: "What started it has closed, but it has only run for 5 hours",
          startedAt: ago(5 * HOUR),
          memoryBytes: 97 * MB,
        }),
      ],
    },
    {
      path: infra,
      name: "platform-infrastructure",
      worktrees: [
        worktree(`${infra}/.claude/worktrees/eu-west-failover`, {
          branch: "claude/eu-west-failover",
          head: "6e5b2d7",
          agent: "claude_code",
          status: "unknown",
          reason: "No remote to compare with, idle 41 days",
          lastActivityAt: ago(41 * DAY),
          unpushedCommits: null,
        }),
        worktree(`${infra}/.claude/worktrees/rotate-service-account-credentials`, {
          branch: "claude/rotate-service-account-credentials-for-staging-and-production-clusters",
          head: "f0921bb",
          agent: "claude_code",
          status: "unknown",
          reason: "Could not open the folder: Permission denied (os error 13)",
          lastActivityAt: ago(430 * DAY),
          changedFiles: null,
          untrackedFiles: null,
          unpushedCommits: null,
        }),
      ],
      processes: [],
    },
    {
      path: design,
      name: "design-tokens",
      worktrees: [],
      processes: [
        process(66120, "storybook", design, {
          command: "node node_modules/.bin/storybook dev -p 6006 --no-open",
          agent: "cursor",
          status: "in_use",
          reason: "Cursor is still open",
          startedAt: ago(26 * HOUR),
          startedBy: "Cursor",
          ports: [port(6006, 66120)],
          childCount: 2,
          memoryBytes: 418 * MB,
        }),
      ],
    },
    {
      path: notes,
      name: "field-notes",
      worktrees: [
        worktree(`${notes}/.claude/worktrees/sync-conflicts`, {
          branch: "claude/sync-conflicts",
          head: "28d61c9",
          agent: "claude_code",
          status: "in_use",
          reason: "Changed 40 minutes ago",
          lastActivityAt: ago(40 * MINUTE),
          changedFiles: 1,
        }),
      ],
      processes: [],
    },
  ];
}

const NAMES = "harbour-cli,atlas,quill,beacon-web,orchard,mint-worker,copperline,relay,sundial,parcel-tracker,northstar,ember,switchboard,inkwell";
const TASKS = "retry-queue,date-picker,oauth-refresh,csv-export,dark-mode,rate-limits,flaky-tests,image-upload,webhooks,empty-states";

function manyProjects(): Project[] {
  const statuses: Status[] = ["probably_done", "in_use", "unknown", "in_use"];
  const agents: Agent[] = ["claude_code", "codex", "cursor", "unknown"];
  const reasons: Record<Status, string> = {
    probably_done: "Clean and pushed, idle 8 days",
    in_use: "Changed 3 hours ago",
    unknown: "1 uncommitted file, idle 8 days",
  };
  return NAMES.split(",").map((name, p) => {
    const path = `${CODE}/${name}`;
    return {
      path,
      name,
      worktrees: TASKS.split(",").flatMap((task, t) =>
        [1, 2].map((n) => {
          const status = statuses[(p + t * n) % 4] as Status;
          return worktree(`${path}/.worktrees/${task}-${n}`, {
            branch: `${task}-${n}`,
            agent: agents[(p + t) % 4] as Agent,
            status,
            reason: reasons[status],
            lastActivityAt: ago(status === "in_use" ? 3 * HOUR : (8 + t) * DAY),
            changedFiles: status === "unknown" ? 1 : 0,
          });
        }),
      ),
      processes: [0, 1].map((n) =>
        process(30_000 + p * 10 + n, "vite", path, {
          status: "in_use",
          reason: "Started by zsh, still open",
          startedAt: ago(5 * HOUR),
          startedBy: "zsh",
          ports: [port(5100 + p * 10 + n, 30_000 + p * 10 + n)],
        }),
      ),
    };
  });
}

function reportFor(params: URLSearchParams, settings: Settings): Report {
  const state = params.get("state");
  let found = state === "huge" ? manyProjects() : state === "empty" ? [] : projects();
  if (settings.roots.length === 0) {
    found = found.map((p) => ({ ...p, worktrees: [] })).filter((p) => p.processes.length > 0);
  }
  if (state === "clean") {
    const keep = <T extends { status: Status }>(items: T[]) => items.filter((i) => i.status !== "probably_done");
    found = found.map((p) => ({ ...p, worktrees: keep(p.worktrees), processes: keep(p.processes) }));
  }
  return {
    schemaVersion: 1,
    scannedAt: Date.now(),
    durationMs: 640,
    limits: { worktreeIdleHours: settings.worktreeIdleHours, processAgeHours: settings.processAgeHours },
    projects: found,
    warnings:
      state === null || state === "flaky" || params.has("warnings")
        ? [
            "Could not read /Users/sam/code/archive: Permission denied (os error 13)",
            "Could not read the remote branches of /Users/sam/code/atlas: Permission denied (os error 13)",
          ]
        : [],
  };
}

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

export function sampleBackend(params: URLSearchParams): Backend {
  const state = params.get("state");
  let settings: Settings = {
    roots: state === "first-run" ? [] : [CODE, "/Users/sam/work"],
    worktreeIdleHours: 72,
    processAgeHours: 24,
  };
  let scans = 0;
  return {
    async scan() {
      if (state === "loading") return new Promise<never>(() => {});
      await wait(500);
      if (state === "error" || (state === "flaky" && ++scans > 1)) throw "The scanner stopped before it finished: git was not found on this computer.";
      return reportFor(params, settings);
    },
    async getSettings() {
      return structuredClone(settings);
    },
    async saveSettings(next) {
      if (state === "flaky") throw "Could not save the settings: No space left on device (os error 28).";
      settings = structuredClone(next);
    },
    async pickFolder() {
      return settings.roots.includes(CODE) ? "/Users/sam/Documents/client-projects-2026" : CODE;
    },
    async copyText(text) {
      await navigator.clipboard.writeText(text);
    },
    async onRefresh(callback) {
      window.addEventListener("leftovers:refresh", callback);
    },
  };
}
