import { describe, expect, it } from "vitest";
import { DAY, HOUR, NOW } from "./fixtures";
import * as f from "./format";

describe("ages", () => {
  it.each([
    [0, "now", "less than a minute"],
    [60_000, "1 min", "1 minute"],
    [59 * 60_000, "59 min", "59 minutes"],
    [HOUR, "1 h", "1 hour"],
    [23.9 * HOUR, "23 h", "23 hours"],
    [DAY, "1 d", "1 day"],
    [132 * DAY, "132 d", "132 days"],
    [800 * DAY, "2 y", "2 years"],
  ])("%d ms ago", (ms, short, long) => {
    expect(f.shortAge(NOW - ms, NOW)).toBe(short);
    expect(f.longAge(NOW - ms, NOW)).toBe(long);
  });

  it("treats a clock that ran ahead as now", () => {
    expect(f.shortAge(NOW + HOUR, NOW)).toBe("now");
    expect(f.timeAgo(NOW + HOUR, NOW)).toBe("just now");
  });

  it("writes a date that fits a label", () => {
    expect(f.shortDate(NOW - HOUR, NOW)).toBe("Today");
    expect(f.shortDate(NOW - 9 * DAY, NOW)).toBe("14 Dec");
    expect(f.shortDate(new Date(2024, 2, 5).getTime(), NOW)).toBe("Mar 2024");
    expect(f.fullDate(new Date(2026, 0, 2, 9, 5).getTime())).toBe("2 Jan 2026, 09:05");
  });
});

it("formats memory", () => {
  expect(f.formatBytes(1000)).toBe("under 1 MB");
  expect(f.formatBytes(312 * 1024 ** 2)).toBe("312 MB");
  expect(f.formatBytes(1.44 * 1024 ** 3)).toBe("1.4 GB");
  expect(f.formatBytes(12.6 * 1024 ** 3)).toBe("13 GB");
});

it("formats limits the way people say them", () => {
  expect([1, 6, 24, 36, 72, 168, 336].map(f.formatHours)).toEqual([
    "1 hour",
    "6 hours",
    "1 day",
    "36 hours",
    "3 days",
    "1 week",
    "2 weeks",
  ]);
});

it("shortens the home folder on every system", () => {
  expect(f.shortPath("/Users/sam/code/app")).toBe("~/code/app");
  expect(f.shortPath("/home/sam")).toBe("~");
  expect(f.shortPath("C:\\Users\\Sam\\code")).toBe("~\\code");
  expect(f.shortPath("/opt/home/sam/x")).toBe("/opt/home/sam/x");
});
