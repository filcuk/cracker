// Typed wrappers for the Rust commands and events (see src-tauri/src/poller.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Status = "loading" | "ok" | "stale" | "loggedOut" | "error";

export interface LimitWindow {
  /** 0–100 */
  percent: number;
  /** ISO 8601 (UTC) */
  resetsAt: string | null;
}

export interface Usage {
  session: LimitWindow | null;
  week: LimitWindow | null;
}

export interface AccountUsage {
  id: string;
  label: string;
  dir: string;
  source: "detected" | "manual";
  status: Status;
  message: string | null;
  usage: Usage | null;
  updatedAt: string | null;
}

export interface Snapshot {
  accounts: AccountUsage[];
  polledAt: string | null;
}

export const getSnapshot = () => invoke<Snapshot>("get_snapshot");
export const refreshNow = () => invoke<void>("refresh_now");

export const onUsageUpdated = (cb: (s: Snapshot) => void): Promise<UnlistenFn> =>
  listen<Snapshot>("usage-updated", (e) => cb(e.payload));

export const getAlwaysOnTop = () => invoke<boolean>("get_always_on_top");
export const setAlwaysOnTop = (on: boolean) => invoke<void>("set_always_on_top", { on });

export const onAlwaysOnTopChanged = (cb: (on: boolean) => void): Promise<UnlistenFn> =>
  listen<boolean>("always-on-top-changed", (e) => cb(e.payload));
