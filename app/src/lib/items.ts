// From a scan report to the rows on screen: one flat list of items per
// project, sorted, filtered and searched.

import type { Agent, Port, Process, Project, Report, Status, Worktree } from "./types";

interface Base {
  /** Stable between scans, so a row keeps its place and stays open. */
  id: string;
  name: string;
  status: Status;
  reason: string;
  agent: Agent;
  /** Last change for a worktree, start time for a process. */
  at: number | null;
  path: string;
  ports: Port[];
}

export interface WorktreeItem extends Base {
  kind: "worktree";
  worktree: Worktree;
}

export interface ProcessItem extends Base {
  kind: "process";
  process: Process;
  /** Name of the linked worktree it runs in, if any. */
  inside: string | null;
}

export type Item = WorktreeItem | ProcessItem;

export interface Group {
  path: string;
  name: string;
  items: Item[];
}

export type Filter = Status | "all";
export type Counts = Record<Filter, number>;

export const STATUS_LABEL: Record<Status, string> = {
  probably_done: "Probably done",
  unknown: "Unknown",
  in_use: "In use",
};

export const AGENT_LABEL: Record<Agent, string> = {
  claude_code: "Claude Code",
  codex: "Codex",
  cursor: "Cursor",
  unknown: "",
};

const STATUS_RANK: Record<Status, number> = { probably_done: 0, unknown: 1, in_use: 2 };

export function worktreeTitle(worktree: Worktree): string {
  return worktree.branch ?? worktree.name;
}

function toItems(project: Project): Item[] {
  const titles = new Map(project.worktrees.map((w) => [w.path, worktreeTitle(w)]));
  const worktrees = project.worktrees.map(
    (worktree): Item => ({
      kind: "worktree",
      id: `worktree:${worktree.path}`,
      name: worktreeTitle(worktree),
      status: worktree.status,
      reason: worktree.reason,
      agent: worktree.agent,
      at: worktree.lastActivityAt,
      path: worktree.path,
      ports: [],
      worktree,
    }),
  );
  const processes = project.processes.map(
    (process): Item => ({
      kind: "process",
      id: `process:${process.pid}:${process.startedAt ?? ""}`,
      name: process.name,
      status: process.status,
      reason: process.reason,
      agent: process.agent,
      at: process.startedAt,
      path: process.cwd,
      ports: process.ports,
      process,
      inside: process.worktreePath === null ? null : (titles.get(process.worktreePath) ?? null),
    }),
  );
  return [...worktrees, ...processes];
}

function compareItems(a: Item, b: Item): number {
  return (
    STATUS_RANK[a.status] - STATUS_RANK[b.status] ||
    (a.kind === b.kind ? 0 : a.kind === "worktree" ? -1 : 1) ||
    (a.at ?? Infinity) - (b.at ?? Infinity) ||
    a.name.localeCompare(b.name) ||
    a.id.localeCompare(b.id)
  );
}

function countStatus(group: Group, status: Status): number {
  return group.items.filter((item) => item.status === status).length;
}

function compareGroups(a: Group, b: Group): number {
  return (
    countStatus(b, "probably_done") - countStatus(a, "probably_done") ||
    countStatus(b, "unknown") - countStatus(a, "unknown") ||
    a.name.localeCompare(b.name) ||
    a.path.localeCompare(b.path)
  );
}

/** Projects with the most probably-done items first; the same inside each project, oldest first. */
export function groupReport(report: Report): Group[] {
  return report.projects
    .map((project) => ({
      path: project.path,
      name: project.name,
      items: toItems(project).sort(compareItems),
    }))
    .filter((group) => group.items.length > 0)
    .sort(compareGroups);
}

/**
 * Lays fresh results over the ones on screen: what was there keeps its order,
 * and anything new slots in after the neighbour it would normally follow.
 */
export function keepPlaces(fresh: Group[], previous: Group[]): Group[] {
  const before = new Map(previous.map((group) => [group.path, group]));
  return keepOrder(fresh, previous, (group) => group.path).map((group) => ({
    ...group,
    items: keepOrder(group.items, before.get(group.path)?.items ?? [], (item) => item.id),
  }));
}

function keepOrder<T>(fresh: T[], previous: T[], key: (value: T) => string): T[] {
  const byKey = new Map(fresh.map((value) => [key(value), value]));
  const order = previous.map(key).filter((k) => byKey.has(k));
  const placed = new Set(order);
  let last: string | null = null;
  for (const k of byKey.keys()) {
    if (!placed.has(k)) order.splice(last === null ? 0 : order.indexOf(last) + 1, 0, k);
    last = k;
  }
  return order.map((k) => byKey.get(k) as T);
}

function searchText(item: Item, group: Group): string {
  const shared = [
    item.name,
    item.reason,
    item.path,
    AGENT_LABEL[item.agent],
    group.name,
    group.path,
    STATUS_LABEL[item.status],
  ];
  const own =
    item.kind === "worktree"
      ? [item.worktree.name, item.worktree.head, item.worktree.lockReason]
      : [
          item.process.command,
          item.process.startedBy,
          item.inside,
          String(item.process.pid),
          ...item.ports.map((port) => `:${port.port}`),
        ];
  return [...shared, ...own].filter(Boolean).join("\n").toLowerCase();
}

/** Every word has to appear somewhere in the item. */
export function search(groups: Group[], query: string): Group[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return groups;
  return keepMatching(groups, (item, group) => {
    const text = searchText(item, group);
    return words.every((word) => text.includes(word));
  });
}

export function filterByStatus(groups: Group[], filter: Filter): Group[] {
  return filter === "all" ? groups : keepMatching(groups, (item) => item.status === filter);
}

function keepMatching(groups: Group[], test: (item: Item, group: Group) => boolean): Group[] {
  return groups
    .map((group) => ({ ...group, items: group.items.filter((item) => test(item, group)) }))
    .filter((group) => group.items.length > 0);
}

export function countByStatus(groups: Group[]): Counts {
  const counts: Counts = { all: 0, probably_done: 0, unknown: 0, in_use: 0 };
  for (const group of groups) {
    for (const item of group.items) {
      counts.all += 1;
      counts[item.status] += 1;
    }
  }
  return counts;
}
