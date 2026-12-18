// The refresh ring's cycle: from a start time to the last account's next
// fetch, with a gap where each other account is fetched. Accounts fetched (or
// updated from Claude Code) during a cycle are due after it ends and join the
// next one, so the fill never jumps back. Times are ms since the epoch.

/** One account's wait, as sent by Rust (`nextFetches`), parsed. */
export interface FetchWait {
  from: number;
  at: number;
  fromClaude: boolean;
}

export interface Cycle {
  start: number;
  end: number;
  /** Due times of the accounts fetched before `end` (gaps in the ring). */
  stops: number[];
}

/** Two due times this close are one stop (accounts fetched together). */
const SAME_MS = 1500;
/** Gaps closer than this share of the ring merge; none this near the end. */
const MIN_GAP = 0.03;
/** At most this many gaps (the soonest), so the small ring stays readable. */
const MAX_GAPS = 3;

/** A new cycle over these waits, starting at `start` (default: the oldest
 *  wait's start, so the ring is part-filled after a restart). */
export function newCycle(waits: FetchWait[], start?: number): Cycle | null {
  if (waits.length === 0) return null;
  const end = Math.max(...waits.map((w) => w.at));
  const from = start ?? Math.min(...waits.map((w) => w.from));
  if (end <= from) return null;
  return { start: from, end, stops: waits.map((w) => w.at).filter((at) => at < end - SAME_MS) };
}

/** The cycle after new waits came in: stops whose account was fetched early
 *  go; passed stops stay. */
export function update(cycle: Cycle, waits: FetchWait[], now: number): Cycle {
  const stillDue = (t: number) => waits.some((w) => Math.abs(w.at - t) < SAME_MS);
  return { ...cycle, stops: cycle.stops.filter((t) => t <= now || stillDue(t)) };
}

/** When the cycle is effectively over: its end, or earlier if the account
 *  that ends it was fetched early (the last stop still due, or `now`). */
export function effectiveEnd(cycle: Cycle, waits: FetchWait[], now: number): number {
  const due = (t: number) => waits.some((w) => Math.abs(w.at - t) < SAME_MS);
  if (due(cycle.end)) return cycle.end;
  const left = cycle.stops.filter((t) => t > now && due(t));
  return left.length > 0 ? Math.max(...left) : now;
}

/** Whether the waits show the cycle ending early because of a Claude Code
 *  reading (quick finish) rather than *Refresh now* or a settings change. */
export function endedByClaude(cycle: Cycle, waits: FetchWait[]): boolean {
  return waits.some((w) => w.fromClaude && w.at > cycle.end + SAME_MS);
}

/** Gap positions (0–1 around the ring), merged and capped. */
export function gaps(cycle: Cycle): number[] {
  const span = cycle.end - cycle.start;
  const out: number[] = [];
  for (const t of [...cycle.stops].sort((a, b) => a - b)) {
    const f = (t - cycle.start) / span;
    if (f <= 0 || f >= 1 - MIN_GAP) continue;
    if (out.length > 0 && f - out[out.length - 1] < MIN_GAP) continue;
    out.push(f);
    if (out.length === MAX_GAPS) break;
  }
  return out;
}
