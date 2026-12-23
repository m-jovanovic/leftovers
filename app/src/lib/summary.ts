// The sentence at the top of the window: what can go, and is it safe?

import { formatBytes, joinWords, plural } from "./format";
import { countByStatus, type Group, type Item, type ProcessItem, type WorktreeItem } from "./items";

export interface Summary {
  /** The headline up to the words "probably done", which are set as a label. */
  lead: string;
  /** One sentence for each kind of thing. */
  detail: string[];
}

export function summarise(groups: Group[]): Summary {
  const counts = countByStatus(groups);
  const done = groups.flatMap((g) => g.items).filter((item) => item.status === "probably_done");
  if (done.length === 0) return { lead: "Nothing is", detail: describeRest(counts.in_use, counts.unknown) };

  const worktrees = done.filter((item: Item): item is WorktreeItem => item.kind === "worktree");
  const processes = done.filter((item: Item): item is ProcessItem => item.kind === "process");
  return {
    lead: done.length === 1 ? "1 leftover is" : `${done.length} leftovers are`,
    detail: [describeWorktrees(worktrees), describeProcesses(processes)].filter(Boolean),
  };
}

function describeWorktrees(items: WorktreeItem[]): string {
  if (items.length === 0) return "";
  // Only claim what the numbers show for every one of them.
  const safe = items.every(
    ({ worktree: w }) => w.changedFiles === 0 && w.untrackedFiles === 0 && w.unpushedCommits === 0,
  );
  return `${plural(items.length, "worktree")}${safe ? " with everything committed and pushed" : ""}.`;
}

function describeProcesses(items: ProcessItem[]): string {
  if (items.length === 0) return "";
  const ports = new Set(items.flatMap((item) => item.ports.map((port) => port.port)));
  const memory = items.reduce((sum, item) => sum + item.process.memoryBytes, 0);
  const idle = items.every((item) => item.ports.every((port) => port.connections === 0));
  const holding = joinWords([
    ...(ports.size > 0 ? [plural(ports.size, "port")] : []),
    `${formatBytes(memory)} of memory`,
  ]);
  return `${plural(items.length, "process", "processes")}${idle ? " with nothing connected" : ""}, holding ${holding}.`;
}

function describeRest(inUse: number, unknown: number): string[] {
  const parts = [
    ...(inUse > 0 ? [`${plural(inUse, "item")} ${inUse === 1 ? "is" : "are"} in use`] : []),
    ...(unknown > 0
      ? [`${inUse > 0 ? unknown : plural(unknown, "item")} ${unknown === 1 ? "is" : "are"} unknown`]
      : []),
  ];
  return parts.length > 0 ? [`${joinWords(parts)}.`] : [];
}
