// Everything the window asks of the shell. In a browser (pnpm dev) the same
// interface is answered with sample data.

import type { Report, Settings } from "./types";

export interface Backend {
  scan(): Promise<Report>;
  getSettings(): Promise<Settings>;
  saveSettings(settings: Settings): Promise<void>;
  /** null when the person cancels. */
  pickFolder(): Promise<string | null>;
  copyText(text: string): Promise<void>;
  /** The tray menu asked for a scan, or the window was shown again. */
  onRefresh(callback: () => void): Promise<void>;
}

async function tauriBackend(): Promise<Backend> {
  const [{ invoke }, { listen }, { open }, { writeText }] = await Promise.all([
    import("@tauri-apps/api/core"),
    import("@tauri-apps/api/event"),
    import("@tauri-apps/plugin-dialog"),
    import("@tauri-apps/plugin-clipboard-manager"),
  ]);
  return {
    scan: () => invoke<Report>("scan"),
    getSettings: () => invoke<Settings>("get_settings"),
    saveSettings: (settings) => invoke<void>("save_settings", { settings }),
    pickFolder: () => open({ directory: true, title: "Choose a folder that holds your projects" }),
    copyText: (text) => writeText(text),
    onRefresh: async (callback) => {
      await listen("refresh", callback);
    },
  };
}

export async function connect(): Promise<Backend> {
  if ("__TAURI_INTERNALS__" in window) return tauriBackend();
  return (await import("./sample")).sampleBackend(new URLSearchParams(location.search));
}
