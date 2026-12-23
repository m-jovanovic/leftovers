import { expect, it } from "vitest";
import { process, project, report, worktree } from "./fixtures";
import { groupReport } from "./items";
import { summarise } from "./summary";
import type { Process, Worktree } from "./types";

const done = { status: "probably_done" } as const;
const of = (worktrees: Worktree[], processes: Process[] = []) =>
  summarise(groupReport(report([project("p", worktrees, processes)])));
const port = (n: number) => ({ port: n, pid: 1, exposed: false, connections: 0 });

it("speaks of one", () => {
  expect(of([worktree(done)])).toEqual({
    lead: "1 leftover is",
    detail: ["1 worktree with everything committed and pushed."],
  });
  expect(of([], [process({ ...done, ports: [port(5173)] })]).detail).toEqual(["1 process with nothing connected, holding 1 port and 200 MB of memory."]);
});

it("speaks of many", () => {
  const summary = of(
    [worktree({ ...done, name: "a" }), worktree({ ...done, name: "b" }), worktree({ name: "c" })],
    [process({ ...done, pid: 1, ports: [port(1), port(2)] }), process({ ...done, pid: 2 })],
  );
  expect(summary).toEqual({
    lead: "4 leftovers are",
    detail: [
      "2 worktrees with everything committed and pushed.",
      "2 processes with nothing connected, holding 2 ports and 400 MB of memory.",
    ],
  });
});

it("never claims more than the scan proved", () => {
  expect(of([worktree(done), worktree({ ...done, name: "b", unpushedCommits: null })]).detail).toEqual(["2 worktrees."]);
});

it("says so when nothing is done", () => {
  expect(of([worktree({ status: "in_use" })])).toEqual({ lead: "Nothing is", detail: ["1 item is in use."] });
  expect(
    of([worktree({ status: "in_use", name: "a" }), worktree({ status: "in_use", name: "b" }), worktree()])
      .detail,
  ).toEqual(["2 items are in use and 1 could not be judged."]);
  expect(of([worktree()]).detail).toEqual(["1 item could not be judged."]);
  expect(of([]).detail).toEqual([]);
});
