// The window's state: the last report, the settings, and what is on screen.

import { SvelteSet } from "svelte/reactivity";
import type { Backend } from "./backend";
import {
  countByStatus,
  filterByStatus,
  groupReport,
  keepPlaces,
  search,
  type Filter,
  type Group,
} from "./items";
import type { Settings } from "./types";

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

export class Store {
  /** null until the first scan finishes. */
  groups = $state.raw<Group[] | null>(null);
  warnings = $state.raw<string[]>([]);
  scannedAt = $state<number | null>(null);
  scanning = $state(false);
  scanError = $state<string | null>(null);

  settings = $state.raw<Settings | null>(null);
  settingsError = $state<string | null>(null);

  filter = $state<Filter>("all");
  query = $state("");
  open = new SvelteSet<string>();
  now = $state(Date.now());
  /** Ages in the list are counted to here, so they always agree with the reasons beside them. */
  listedAt = $derived(this.scannedAt ?? this.now);

  found = $derived(search(this.groups ?? [], this.query));
  counts = $derived(countByStatus(this.found));
  visible = $derived(filterByStatus(this.found, this.filter));

  /** The settings as they were last read or written. */
  #saved: Settings | null = null;
  #queued: "keep" | "sort" | null = null;

  constructor(private backend: Backend) {}

  async start(): Promise<void> {
    setInterval(() => (this.now = Date.now()), 20_000);
    await this.loadSettings();
    // Opening the window afresh is the moment to sort again.
    void this.backend.onRefresh(() => void this.scan("sort"));
    await this.scan("sort");
  }

  async loadSettings(): Promise<void> {
    this.settingsError = null;
    // The shell reports a damaged file once and puts it aside, so ask again.
    for (let attempt = 0; attempt < 2 && !this.settings; attempt += 1) {
      try {
        this.settings = this.#saved = await this.backend.getSettings();
      } catch (error) {
        this.settingsError ??= message(error);
      }
    }
  }

  /** "keep" leaves every row where it is; "sort" puts probably done first again. */
  async scan(order: "keep" | "sort" = "keep"): Promise<void> {
    if (this.scanning) {
      this.#queued = this.#queued === "sort" ? "sort" : order;
      return;
    }
    this.scanning = true;
    try {
      const report = await this.backend.scan();
      const fresh = groupReport(report);
      this.groups = order === "keep" && this.groups ? keepPlaces(fresh, this.groups) : fresh;
      this.warnings = report.warnings;
      this.scannedAt = report.scannedAt;
      this.scanError = null;
    } catch (error) {
      this.scanError = message(error);
    }
    this.now = Date.now();
    this.scanning = false;
    if (this.#queued) {
      const next = this.#queued;
      this.#queued = null;
      await this.scan(next);
    }
  }

  async save(change: Partial<Settings>): Promise<void> {
    if (!this.settings) return;
    const next = { ...this.settings, ...change };
    this.settings = next;
    try {
      await this.backend.saveSettings(next);
      this.#saved = next;
      this.settingsError = null;
    } catch (error) {
      this.settings = this.#saved;
      this.settingsError = message(error);
      return;
    }
    await this.scan("sort");
  }

  async addFolder(): Promise<void> {
    if (!this.settings) await this.loadSettings();
    if (!this.settings) return;
    try {
      const folder = await this.backend.pickFolder();
      const { roots } = this.settings;
      if (folder && !roots.includes(folder)) await this.save({ roots: [...roots, folder] });
    } catch (error) {
      this.settingsError = message(error);
    }
  }

  async copy(text: string): Promise<boolean> {
    try {
      await this.backend.copyText(text);
      return true;
    } catch {
      return false;
    }
  }

  toggle(id: string): void {
    if (!this.open.delete(id)) this.open.add(id);
  }

  showEverything(): void {
    this.filter = "all";
    this.query = "";
  }
}
