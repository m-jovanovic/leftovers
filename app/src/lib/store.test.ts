import { describe, expect, it, vi } from "vitest";
import type { Backend } from "./backend";
import { report } from "./fixtures";
import { Store } from "./store.svelte";
import type { Settings } from "./types";

const stored: Settings = { roots: ["/code"], worktreeIdleHours: 72, processAgeHours: 24 };

function backend(over: Partial<Backend>): Backend {
  return {
    scan: async () => report([]),
    getSettings: async () => stored,
    saveSettings: async () => {},
    pickFolder: async () => "/more",
    copyText: async () => {},
    onRefresh: async () => {},
    ...over,
  };
}

describe("settings", () => {
  it("goes back to what was saved when two changes in a row fail", async () => {
    const store = new Store(backend({ saveSettings: () => Promise.reject("Disk full") }));
    await store.loadSettings();
    await Promise.all([store.save({ worktreeIdleHours: 24 }), store.save({ processAgeHours: 6 })]);
    expect(store.settings).toEqual(stored);
    expect(store.settingsError).toBe("Disk full");
  });

  it("asks again after a damaged file, and still says so", async () => {
    const getSettings = vi.fn(async () => stored).mockRejectedValueOnce("The settings file was damaged");
    const store = new Store(backend({ getSettings }));
    await store.loadSettings();
    expect(store.settings).toEqual(stored);
    expect(store.settingsError).toBe("The settings file was damaged");
  });

  it("adds a folder even if the settings could not be read at first", async () => {
    const store = new Store(backend({}));
    await store.addFolder();
    expect(store.settings?.roots).toEqual(["/code", "/more"]);
  });
});
