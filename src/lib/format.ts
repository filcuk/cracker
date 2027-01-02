// Display formatting for usage figures. `now` is passed in so views can tick.
import type { AccountUsage, LimitWindow, Usage } from "#lib/api.ts";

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

/** Share of the day awake (8h sleep) for the unreachable-usage estimate. */
const AWAKE_SHARE = 16 / 24;
/** Below this much unreachable weekly %, the hatch isn't shown. */
const MIN_LOST = 2;

export interface WeeklyReach {
  /** Most weekly % still usable before reset (≥ the current week %). */
  reachable: number;
  /** 100 − reachable. */
  lost: number;
  /** Weekly % one full session costs. */
  perSession: number;
}

/**
 * The session still running at `now`: when it ends, and the weekly % that
 * using up the rest of it would cost. Null when none is running.
 */
function restOfSession(session: LimitWindow | null | undefined, weekPerSession: number, now: Date) {
  if (!session?.resetsAt) return null;
  const end = new Date(session.resetsAt).getTime();
  if (end <= now.getTime()) return null;
  return { end, cost: Math.max(0, 100 - session.percent) * weekPerSession };
}

/**
 * Rough estimate of how much of the week can't be used before it resets,
 * given `weekPerSession` (weekly % per session %, see DESIGN.md): the rest
 * of the current session, plus full sessions during waking hours until the
 * week resets. Null when unknown or too small to show.
 */
export function weeklyReach(
  usage: Usage | null,
  weekPerSession: number | null,
  now: Date,
): WeeklyReach | null {
  const week = usage?.week;
  if (!weekPerSession || weekPerSession <= 0 || !week?.resetsAt || week.percent >= 100) return null;
  const weekEnd = new Date(week.resetsAt).getTime();
  const session = restOfSession(usage?.session, weekPerSession, now);
  const current = session?.cost ?? 0;
  const from = session?.end ?? now.getTime();
  const later = (Math.max(0, weekEnd - from) * AWAKE_SHARE) / SESSION_MS;
  const reachable = Math.min(100, week.percent + current + later * 100 * weekPerSession);
  const lost = 100 - Math.max(reachable, week.percent);
  if (lost < MIN_LOST) return null;
  return { reachable: 100 - lost, lost, perSession: 100 * weekPerSession };
}

/** Tooltip line for `weeklyReach`. */
export function describeReach(r: WeeklyReach | null): string {
  if (!r) return "";
  return `~${formatPercent(r.lost)} can't be used before reset (a full session ≈ ${formatPercent(r.perSession)} of the week; assumes 8h sleep a day)`;
}

/** Below this much added weekly %, the rest-of-session segment isn't shown. */
const MIN_ADDED = 1;

export interface SessionReach {
  /** Weekly % once the current session is used to 100%, capped at 100. */
  percent: number;
  /** `percent` minus the current week %. */
  added: number;
}

/**
 * Rough estimate of where the week would be with the current session used to
 * 100% (same `weekPerSession` as `weeklyReach`). Null when unknown, with no
 * session running, or too small to show.
 */
export function sessionReach(
  usage: Usage | null,
  weekPerSession: number | null,
  now: Date,
): SessionReach | null {
  const week = usage?.week;
  if (!weekPerSession || weekPerSession <= 0 || !week || week.percent >= 100) return null;
  // The week has reset since these figures; its % no longer applies.
  if (week.resetsAt && new Date(week.resetsAt).getTime() <= now.getTime()) return null;
  const session = restOfSession(usage?.session, weekPerSession, now);
  if (!session) return null;
  const percent = Math.min(100, week.percent + session.cost);
  const added = percent - week.percent;
  return added < MIN_ADDED ? null : { percent, added };
}

/** Tooltip line for `sessionReach`. */
export function describeSessionReach(r: SessionReach | null): string {
  if (!r) return "";
  return `Using all of this session takes the week to ~${formatPercent(r.percent)} (+${formatPercent(r.added)})`;
}

/** Tooltip line describing a projection. */
export function describeProjection(p: Projection | null, now: Date): string {
  if (!p) return "";
  if (p.runsOutAt) return `On pace to run out ~${formatWhen(p.runsOutAt, now)}`;
  return `On pace for ~${formatPercent(p.percent)} by reset`;
}

/**
 * Whether the shown figures are over `liveForMs` old, so they're faded. Only
 * their age counts: a failed or rate-limited refresh doesn't make figures
 * from minutes ago outdated.
 */
export function isOutdated(account: AccountUsage, now: Date, liveForMs = LIVE_FOR_MS): boolean {
  if (account.usage === null || !account.updatedAt) return false;
  return now.getTime() - new Date(account.updatedAt).getTime() > liveForMs;
}

/**
 * "updated 5 minutes ago": how fresh the figures are, when there's a status
 * message (rate limited, network error…) or they're outdated; else null.
 */
export function asOf(account: AccountUsage, now: Date, liveForMs = LIVE_FOR_MS): string | null {
  if (account.usage === null || !account.updatedAt) return null;
  if (!account.message && !isOutdated(account, now, liveForMs)) return null;
  return `updated ${timeAgo(new Date(account.updatedAt), now)}`;
}

/** Figures count as live for at least this long. */
export const LIVE_FOR_MS = 30 * MINUTE;

/** How long figures count as live: 30 minutes, or two poll intervals if longer. */
export const liveFor = (autoRefresh: boolean, pollIntervalSecs: number) =>
  Math.max(LIVE_FOR_MS, autoRefresh ? 2 * pollIntervalSecs * 1000 : 0);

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
