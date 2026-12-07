// Display formatting for usage figures. `now` is passed in so views can tick.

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

const time = (d: Date) => d.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

/** Session reset: "resets 14:30", or "resets 8 Dec 14:30" when not today. */
export function formatResetTime(iso: string | null, now: Date): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (sameDay(d, now)) return `resets ${time(d)}`;
  const date = d.toLocaleDateString(undefined, { day: "numeric", month: "short" });
  return `resets ${date} ${time(d)}`;
}

/** Week reset: "3d 4h left", "5h left", "40m left". */
export function formatTimeLeft(iso: string | null, now: Date): string {
  if (!iso) return "";
  const ms = new Date(iso).getTime() - now.getTime();
  if (ms <= 0) return "resetting";
  const days = Math.floor(ms / DAY);
  const hours = Math.floor((ms % DAY) / HOUR);
  if (days >= 1) return `${days}d ${hours}h left`;
  if (hours >= 1) return `${hours}h left`;
  return `${Math.max(1, Math.floor(ms / MINUTE))}m left`;
}

/** Full local date-time, for tooltips. */
export const formatFull = (iso: string | null) =>
  iso ? new Date(iso).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" }) : "";
