// Display formatting for usage figures. `now` is passed in so views can tick.
import type { AccountUsage, LimitWindow } from "#lib/api.ts";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export type Level = "normal" | "warning" | "critical";

/** Bar colour thresholds (see DESIGN.md). */
export function level(percent: number): Level {
  if (percent >= 90) return "critical";
  if (percent >= 70) return "warning";
  return "normal";
}

export const formatPercent = (percent: number) => `${Math.round(percent)}%`;

function sameDay(a: Date, b: Date) {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

/** Local "14:30". */
export const time = (d: Date) =>
  d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

/** Session reset: "resets 14:30", or "resets 8 Dec 14:30" when not today. */
export function formatResetTime(iso: string | null, now: Date): string {
  if (!iso) return "";
  return `resets ${formatWhen(new Date(iso), now)}`;
}

/** Time until a reset: "3d 4h", "5h", "40m"; "" when unknown or passed. */
export function formatTimeUntil(iso: string | null, now: Date): string {
  if (!iso) return "";
  const ms = new Date(iso).getTime() - now.getTime();
  if (ms <= 0) return "";
  const days = Math.floor(ms / DAY);
  const hours = Math.floor((ms % DAY) / HOUR);
  if (days >= 1) return `${days}d ${hours}h`;
  if (hours >= 1) return `${hours}h`;
  return `${Math.max(1, Math.floor(ms / MINUTE))}m`;
}

/** Week reset: "3d 4h left", "5h left", "40m left". */
export function formatTimeLeft(iso: string | null, now: Date): string {
  if (!iso) return "";
  const until = formatTimeUntil(iso, now);
  return until ? `${until} left` : "resetting";
}

/** Countdown: "45s", "2m 10s", "25m" (seconds dropped from 10 minutes). */
export function formatCountdown(ms: number): string {
  const secs = Math.max(0, Math.ceil(ms / 1000));
  const mins = Math.floor(secs / 60);
  if (mins === 0) return `${secs}s`;
  if (mins >= 10) return `${mins}m`;
  return `${mins}m ${secs % 60}s`;
}

/** Full local date-time, for tooltips. */
export const formatFull = (iso: string | null) =>
  iso ? new Date(iso).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" }) : "";

/** Fixed lengths of the limit windows (the API only gives the reset time). */
export const SESSION_MS = 5 * HOUR;
export const WEEK_MS = 7 * DAY;

/** Below this share of the window elapsed, a projection is too noisy to show. */
const MIN_ELAPSED = 0.1;

export interface Projection {
  /** Usage expected at reset at the current average rate, capped at 100. */
  percent: number;
  /** When usage would hit 100% at that rate, if before the reset. */
  runsOutAt: Date | null;
}

/** Share of the window that has passed (0–1): the even-pace point. */
export function elapsedShare(
  window: LimitWindow | null,
  durationMs: number,
  now: Date,
): number | null {
  if (!window?.resetsAt) return null;
  const start = new Date(window.resetsAt).getTime() - durationMs;
  return Math.min(1, Math.max(0, (now.getTime() - start) / durationMs));
}

/** Linear projection of a window's usage to its reset (see DESIGN.md);
 *  null once the window is used up, as there's nothing left to project. */
export function projection(
  window: LimitWindow | null,
  durationMs: number,
  now: Date,
): Projection | null {
  const elapsed = elapsedShare(window, durationMs, now);
  if (!window?.resetsAt || window.percent <= 0 || window.percent >= 100 || elapsed === null)
    return null;
  if (elapsed < MIN_ELAPSED) return null;
  const start = new Date(window.resetsAt).getTime() - durationMs;
  const projected = window.percent / elapsed;
  const runsOutAt = projected > 100 ? new Date(start + durationMs * (100 / projected)) : null;
  return { percent: Math.min(projected, 100), runsOutAt };
}

/** "14:30", or "8 Dec 14:30" when not today. */
export function formatWhen(d: Date, now: Date): string {
  if (sameDay(d, now)) return time(d);
  return `${d.toLocaleDateString(undefined, { day: "numeric", month: "short" })} ${time(d)}`;
}

/** How long before the reset usage runs out: "3 days", "5 hours", "40 min"
 *  (rounded; minutes under an hour, at least 1). */
export function formatEarly(runsOutAt: Date, resetsAt: string): string {
  const ms = Math.max(0, new Date(resetsAt).getTime() - runsOutAt.getTime());
  const hours = Math.round(ms / HOUR);
  if (hours >= 24) {
    const days = Math.round(ms / DAY);
    return days === 1 ? "1 day" : `${days} days`;
  }
  if (hours >= 1) return hours === 1 ? "1 hour" : `${hours} hours`;
  return `${Math.max(1, Math.round(ms / MINUTE))} min`;
}

/** Tooltip line describing a projection. */
export function describeProjection(p: Projection | null, now: Date): string {
  if (!p) return "";
  if (p.runsOutAt) return `On pace to run out ~${formatWhen(p.runsOutAt, now)}`;
  return `On pace for ~${formatPercent(p.percent)} by reset`;
}

/**
 * "as of 14:30" when the shown figures didn't come from the latest poll
 * (saved from a previous run, rate limited, stale…); null when they're live.
 */
export function asOf(account: AccountUsage, now: Date): string | null {
  if (account.status === "ok" || account.usage === null || !account.updatedAt) return null;
  return timeAgo(new Date(account.updatedAt), now);
}

/** Tooltip for an `asOf` note: the exact time, e.g. "Updated 9 Dec 2026, 10:02". */
export const asOfExact = (account: AccountUsage) =>
  account.updatedAt ? `Updated ${formatFull(account.updatedAt)}` : "";

const relative = new Intl.RelativeTimeFormat("en", { numeric: "always" });

/** "just now", "5 minutes ago", "1 hour ago", "3 days ago" (rounded down). */
function timeAgo(d: Date, now: Date): string {
  const mins = Math.floor((now.getTime() - d.getTime()) / MINUTE);
  if (mins < 1) return "just now";
  if (mins < 60) return relative.format(-mins, "minute");
  const hours = Math.floor(mins / 60);
  if (hours < 24) return relative.format(-hours, "hour");
  return relative.format(-Math.floor(hours / 24), "day");
}
