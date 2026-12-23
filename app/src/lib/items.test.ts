import { describe, expect, it } from "vitest";
import { DAY, NOW, process, project, report, worktree } from "./fixtures";
import { countByStatus, filterByStatus, groupReport, keepPlaces, search } from "./items";

const names = (groups: ReturnType<typeof groupReport>) =>
  groups.map((g) => [g.name, ...g.items.map((i) => i.name)]);

const sample = () =>
  report([
    project("quiet", [worktree({ name: "a", status: "in_use" })]),
    project("empty", []),
    project(
      "busy",
      [
        worktree({ name: "live", status: "in_use" }),
        worktree({ name: "newer", status: "probably_done", lastActivityAt: NOW - 5 * DAY }),
        worktree({ name: "older", status: "probably_done", lastActivityAt: NOW - 9 * DAY }),
        worktree({ name: "undated", status: "probably_done", lastActivityAt: null }),
        worktree({ name: "murky" }),
      ],
      [
        process({
          name: "next dev",
          pid: 7001,
          status: "probably_done",
          worktreePath: "/home/sam/code/app/.claude/worktrees/live",
          ports: [{ port: 3000, pid: 7002, exposed: false, connections: 0 }],
        }),
      ],
    ),
    project("murky-only", [worktree({ name: "z" })]),
  ]);

describe("grouping", () => {
  it("puts probably done first, oldest first, and drops empty projects", () => {
    expect(names(groupReport(sample()))).toEqual([
      ["busy", "older", "newer", "undated", "next dev", "murky", "live"],
      ["murky-only", "z"],
      ["quiet", "a"],
    ]);
  });

  it("names a detached worktree after its folder", () => {
    const groups = groupReport(report([project("p", [worktree({ name: "wt-3", branch: null })])]));
    expect(groups[0]?.items[0]?.name).toBe("wt-3");
  });

  it("knows which worktree a process runs in", () => {
    const item = groupReport(sample())[0]?.items.find((i) => i.kind === "process");
    expect(item?.kind === "process" && item.inside).toBe("live");
  });
});

describe("keeping places after a rescan", () => {
  it("does not move a row whose status changed", () => {
    const before = groupReport(sample());
    const next = sample();
    next.projects[2]!.worktrees[0]!.status = "probably_done";
    next.projects[0]!.worktrees[0]!.status = "probably_done";
    expect(names(keepPlaces(groupReport(next), before))).toEqual(names(before));
    expect(keepPlaces(groupReport(next), before)[2]?.items[0]?.status).toBe("probably_done");
  });

  it("slots new rows in and lets gone ones go", () => {
    const before = groupReport(sample());
    const next = sample();
    next.projects[2]!.worktrees.splice(1, 1, worktree({ name: "murky-2", lastActivityAt: NOW - DAY }));
    expect(names(keepPlaces(groupReport(next), before))[0]).toEqual([
      "busy",
      "older",
      "undated",
      "next dev",
      "murky",
      "murky-2",
      "live",
    ]);
  });
});

describe("search and filter", () => {
  const groups = groupReport(sample());

  it.each([
    ["OLDER", ["older"]],
    [":3000", ["next dev"]],
    ["7001", ["next dev"]],
    ["next live", ["next dev"]],
    ["quiet claude", ["a"]],
    ["nowhere", []],
  ])("finds %s", (query, expected) => {
    expect(search(groups, query).flatMap((g) => g.items.map((i) => i.name))).toEqual(expected);
  });

  it("ignores blank searches", () => expect(search(groups, "  ")).toBe(groups));

  it("counts and filters by status", () => {
    expect(countByStatus(groups)).toEqual({ all: 8, probably_done: 4, unknown: 2, in_use: 2 });
    expect(names(filterByStatus(groups, "in_use"))).toEqual([
      ["busy", "live"],
      ["quiet", "a"],
    ]);
  });
});
