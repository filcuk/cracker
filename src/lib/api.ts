// Typed wrappers for the Rust commands and events (see src-tauri/src/poller.rs).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** `cached`: figures saved by a previous run whose next fetch was already due
 *  (or failed) at start, not fetched yet in this one. */
export type Status = "loading" | "cached" | "ok" | "stale" | "loggedOut" | "error";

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

export interface SessionCounts {
  /** Claude Code sessions currently working. */
  active: number;
  /** Sessions blocked on the user (permission prompt, question, other dialog). */
  waiting: number;
  /** Running sessions at the prompt. */
  idle: number;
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
  /** Plan from the credentials file, e.g. "Pro" or "Max 5x". */
  plan: string | null;
  /** The last fetch was rate limited (status is then "error"). */
  rateLimited: boolean;
  sessions: SessionCounts;
  /** Weekly % one session % costs, learned from the usage history; null
   *  without enough history or with *Track usage* off. */
  weekPerSession: number | null;
}

export interface Snapshot {
  accounts: AccountUsage[];
  polledAt: string | null;
  /** Each account's next automatic fetch (ISO 8601), soonest first: from its
   *  last fetch to when it's due. `fromClaude`: the wait started from a
   *  reading Claude Code saved. Empty: nothing scheduled. */
  nextFetches: { from: string; at: string; fromClaude: boolean }[];
}

export const getSnapshot = () => invoke<Snapshot>("get_snapshot");

/** Tokens: input + output + cache writes. Days are local `YYYY-MM-DD`. */
export interface DayTokens {
  day: string;
  tokens: number;
}

/** Tokens per 1% of the session limit on `day` for the series `key` (an
 *  account id or a model id). */
export interface PerPercent {
  day: string;
  key: string;
  tokens: number;
}

/** From `day`, the series `key`'s tokens per 1% moved by `factor`. */
export interface PerPercentChange {
  day: string;
  key: string;
  factor: number;
}

/** Chart data (see src-tauri/src/charts.rs), for the snapshot's accounts. */
export interface Charts {
  /** Which history toggles are on (Settings › History). */
  tracking: { usage: boolean; sessions: boolean };
  /** Last 30 days, oldest first. */
  daily: DayTokens[];
  /** 26 weeks from a Monday, to today (the widget shows as many as fit). */
  calendar: DayTokens[];
  /** Tokens by weekday (0 = Monday) and local hour, last 60 days. */
  heatmap: number[][];
  /** Weekly windows per account, oldest first; `open`: the current one. */
  weekPeaks: { account: string; resetsAt: string; peak: number; open: boolean }[];
  /** Last 14 days: time any session was working / waiting for the user. */
  activity: { day: string; activeSecs: number; waitingSecs: number }[];
  /** Top 6 projects, last 30 days; `name` is the short form of `folder`. */
  projects: { name: string; folder: string; tokens: number }[];
  /** Estimated tokens per 1% of the session limit, per day and account. */
  perPercent: PerPercent[];
  /** Estimated tokens per 1% per day and model (accounts summed). */
  perPercentModels: PerPercent[];
  /** Last 30 days per account (days without tokens left out). */
  dailyAccounts: { day: string; account: string; tokens: number }[];
  /** Tokens per model and account over the last 30 days, biggest model
   *  first (full ids). */
  models: { model: string; account: string; tokens: number }[];
  /** Steps in `perPercent` (by account): from `day`, × `factor`. */
  changes: PerPercentChange[];
  /** Steps in `perPercentModels`. */
  modelChanges: PerPercentChange[];
}

export const getCharts = () => invoke<Charts>("get_charts");
export const setShowCharts = (on: boolean) => invoke<void>("set_show_charts", { on });
export const setChartLock = (id: string | null) => invoke<void>("set_chart_lock", { id });
export const refreshNow = () => invoke<void>("refresh_now");
export const quitApp = () => invoke<void>("quit_app");

export const onUsageUpdated = (cb: (s: Snapshot) => void): Promise<UnlistenFn> =>
  listen<Snapshot>("usage-updated", (e) => cb(e.payload));

/** Whether the widget is on top right now (follows sessions for "working"). */
export const getAlwaysOnTop = () => invoke<boolean>("get_always_on_top");

/** Keep-on-top mode: never, always, or only while a Claude Code session is working. */
export type OnTop = "off" | "always" | "working";
export const setKeepOnTop = (mode: OnTop) => invoke<void>("set_keep_on_top", { mode });

export const onAlwaysOnTopChanged = (cb: (on: boolean) => void): Promise<UnlistenFn> =>
  listen<boolean>("always-on-top-changed", (e) => cb(e.payload));

export const getMiniMode = () => invoke<boolean>("get_mini_mode");
export const setMiniMode = (on: boolean) => invoke<void>("set_mini_mode", { on });

/** Auto-minimise level: off, collapse idle accounts only, or collapse and go mini. */
export type AutoMode = "off" | "collapse" | "mini";
export const setAutoMode = (mode: AutoMode) => invoke<void>("set_auto_mode", { mode });

/** Auto-refresh every `secs`, or `null` to turn it off (*Refresh now* only). */
export const setPollInterval = (secs: number | null) => invoke<void>("set_poll_interval", { secs });

/** Auto-minimise countdown: total `ms`, how far it got, and whether it's
 *  paused (pointer over the widget). */
export interface AutoMiniPending {
  ms: number;
  elapsedMs: number;
  paused: boolean;
}

/** Sent when the countdown starts, pauses or resumes; `null` when it ends. */
export const onAutoMiniPending = (
  cb: (p: AutoMiniPending | null) => void,
): Promise<UnlistenFn> =>
  listen<AutoMiniPending | null>("auto-mini-pending", (e) => cb(e.payload));

/** The pointer entered or left the widget (pauses the auto-minimise countdown). */
export const setHovered = (on: boolean) => invoke<void>("set_hovered", { on });

/** Resize the widget window (logical px) and keep its anchor point in place;
 *  the content may be smaller than the window (see `widget::fit`). */
export const fitWidget = (fit: {
  width: number;
  height: number;
  contentWidth: number;
  contentHeight: number;
}) => invoke<void>("fit_widget", { fit });

export const onMiniModeChanged = (cb: (on: boolean) => void): Promise<UnlistenFn> =>
  listen<boolean>("mini-mode-changed", (e) => cb(e.payload));

// Settings (see src-tauri/src/settings.rs and settings_ui.rs)

export type Anchor =
  | "top-left"
  | "top"
  | "top-right"
  | "left"
  | "center"
  | "right"
  | "bottom-left"
  | "bottom"
  | "bottom-right";

export interface Settings {
  manualDirs: string[];
  /** Label overrides keyed by account id (folder path). */
  labels: Record<string, string>;
  hidden: string[];
  pollIntervalSecs: number;
  /** Fetch every pollIntervalSecs; off: only on *Refresh now* (default on). */
  autoRefresh: boolean;
  /** When the widget stays above other windows (default always). */
  keepOnTop: OnTop;
  /** Compact one-line widget showing session rings only. */
  miniMode: boolean;
  /** `collapse`: collapse idle accounts; `mini`: also go mini when no Claude
   *  Code session is working, and back to full when one starts. */
  autoMode: AutoMode;
  /** Wait after the last session stops before auto-minimising (0: at once). */
  autoMiniDelaySecs: number;
  /** Unless autoMode is `off`, collapse idle accounts this long after their
   *  last working session stops. Independent of autoMiniDelaySecs. */
  collapseIdleDelaySecs: number;
  /** Days of usage history to keep; 0 = forever. */
  historyRetentionDays: number;
  /** Record usage figures, fetch results and plan changes (default off). */
  trackUsage: boolean;
  /** Record transcript token use and session activity (default off). */
  trackSessions: boolean;
  /** Translucent widget background (default off). */
  transparent: boolean;
  /** Charts panel below the accounts (default off). */
  showCharts: boolean;
  /** Chart locked by clicking its pill; null: the panel follows hover. */
  chartLock: string | null;
  /** Look for a newer release on GitHub daily (default on). */
  checkForUpdates: boolean;
  /** The point of the widget that stays put when it resizes (default top-left). */
  widgetAnchor: Anchor;
  /** Alerts (see src-tauri/src/notify.rs). */
  notifications: NotifySettings;
}

/** Which channels an event is sent to. */
export interface Channels {
  ntfy: boolean;
  apprise: boolean;
  /** Native desktop popup. */
  desktop: boolean;
  /** Sound played by the widget. */
  sound: boolean;
}

export interface SoundSettings {
  /** A bundled sound id (see #lib/sound.ts) or "custom" for customFile. */
  choice: string;
  customFile: string | null;
  /** 0–100 */
  volume: number;
}

export type Channel = keyof Channels;

export interface NotifySettings {
  /** Empty topic: ntfy is off. */
  ntfy: { server: string; topic: string; token: string | null };
  /** Empty url: Apprise is off; urls only for the stateless /notify endpoint. */
  apprise: { url: string; urls: string };
  sound: SoundSettings;
  /** A Claude Code turn finished. */
  turnDone: Channels;
  /** A Claude Code session is waiting for the user (permission prompt, question). */
  needsInput: Channels;
  /** The 5-hour window reset after reaching sessionResetPercent. */
  sessionReset: Channels;
  /** The 7-day window reset after reaching weekResetPercent. */
  weekReset: Channels;
  /** 1–100 */
  sessionResetPercent: number;
  /** 1–100 */
  weekResetPercent: number;
}

export interface AccountInfo {
  id: string;
  dir: string;
  source: "detected" | "manual";
  autoLabel: string;
  hidden: boolean;
  loggedIn: boolean;
}

export interface SettingsView {
  settings: Settings;
  accounts: AccountInfo[];
  autostart: boolean;
  /** False in dev builds, which can't be registered to start at login (only removed). */
  autostartAvailable: boolean;
}

export const openSettings = () => invoke<void>("open_settings");
export const getSettings = () => invoke<Settings>("get_settings");
export const getSettingsView = () => invoke<SettingsView>("get_settings_view");
/** Save an edit: `settings` is a copy of `base` with the change. Rust applies
 *  only the fields that differ, so changes made meanwhile (widget, tray,
 *  auto-minimise) aren't reverted. */
export const saveSettings = (base: Settings, settings: Settings) =>
  invoke<SettingsView>("save_settings", { base, settings });
export const setAutostart = (enabled: boolean) =>
  invoke<SettingsView>("set_autostart", { enabled });
export const pickFolder = () => invoke<string | null>("pick_folder");
/** Bytes of the saved custom sound file (only that file can be read). */
export const readCustomSound = () => invoke<ArrayBuffer>("read_custom_sound");
/** Pick a custom sound; Rust saves it as the chosen sound (the webview
 *  can't set `customFile` itself). `null` if cancelled. */
export const pickSoundFile = () => invoke<string | null>("pick_sound_file");
/** Rust asks the widget to play the alert sound. */
export const onPlaySound = (cb: (s: SoundSettings) => void): Promise<UnlistenFn> =>
  listen<SoundSettings>("play-sound", (e) => cb(e.payload));

/** Sends a test message with the saved settings; rejects with the error text. */
export const testNotification = (channel: Exclude<Channel, "sound">) =>
  invoke<void>("test_notification", { channel });
/** A folder to add with `~` expanded; rejects with the reason if it's empty
 *  or already listed (also under another spelling, e.g. a symlink). */
export const checkNewFolder = (path: string) => invoke<string>("check_new_folder", { path });

// Update notification (see src-tauri/src/updates.rs)

/** A release newer than the running app. */
export interface Update {
  version: string;
  url: string;
}
export const getUpdate = () => invoke<Update | null>("get_update");
/** Sent when a newer release is found, or `null` when it's cleared. */
export const onUpdateAvailable = (cb: (u: Update | null) => void): Promise<UnlistenFn> =>
  listen<Update | null>("update-available", (e) => cb(e.payload));
/** Opens the found release's page in the browser, or the releases list without one (Rust picks the URL). */
export const openReleasePage = () => invoke<void>("open_release_page");

export const onSettingsChanged = (cb: (s: Settings) => void): Promise<UnlistenFn> =>
  listen<Settings>("settings-changed", (e) => cb(e.payload));
