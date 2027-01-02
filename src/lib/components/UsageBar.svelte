<script lang="ts">
  import type { LimitWindow } from "#lib/api.ts";
  import RollingText from "#lib/components/RollingText.svelte";
  import {
    describeProjection,
    describeReach,
    describeSessionReach,
    elapsedShare,
    formatFull,
    formatEarly,
    formatPercent,
    level,
    projection,
    type SessionReach,
    type WeeklyReach,
  } from "#lib/format.ts";

  interface Props {
    label: string;
    window: LimitWindow | null;
    /** Text before the percentage (right-aligned), e.g. "resets 14:30". */
    detail: string;
    /** Length of the limit window, for the burn-trend projection. */
    durationMs: number;
    now: Date;
    /** Draw the bar above the label row instead of below it. */
    barAbove?: boolean;
    /** Usage that can't be reached before reset, hatched at the right end. */
    reach?: WeeklyReach | null;
    /** Where usage would be with the current session used up, as a segment past the fill. */
    sessionReach?: SessionReach | null;
  }
  let {
    label,
    window,
    detail,
    durationMs,
    now,
    barAbove = false,
    reach = null,
    sessionReach = null,
  }: Props = $props();

  const pct = $derived(window ? window.percent : null);
  const trend = $derived(projection(window, durationMs, now));
  const pace = $derived(elapsedShare(window, durationMs, now));
  // When on pace to run out early, say how early instead of the reset time
  // (the exact time is in the tooltip).
  const runsOut = $derived(
    trend?.runsOutAt && window?.resetsAt
      ? `out ~${formatEarly(trend.runsOutAt, window.resetsAt)} early`
      : null,
  );
  const title = $derived(
    [
      window?.resetsAt ? `Resets ${formatFull(window.resetsAt)}` : "",
      describeProjection(trend, now),
      describeSessionReach(sessionReach),
      describeReach(reach),
    ]
      .filter(Boolean)
      .join("\n") || undefined,
  );
</script>

<div class={["usage", { "bar-above": barAbove }]} {title}>
  <div class="row">
    <span class="label">{label}</span>
    <span class={["detail", { out: runsOut }]}>{runsOut ?? detail}</span>
    <span class="value"><RollingText text={pct === null ? "n/a" : formatPercent(pct)} /></span>
  </div>
  <div
    class="track"
    role="progressbar"
    aria-label={label}
    aria-valuemin="0"
    aria-valuemax="100"
    aria-valuenow={pct ?? undefined}
  >
    {#if trend}
      <!-- Secondary layer: projected usage at reset, under the actual fill. -->
      <div class="trend {level(trend.percent)}" style:width="{trend.percent}%"></div>
    {/if}
    {#if sessionReach}
      <!-- Rest of the current session; the fill covers all but the part past it. -->
      <div class="session-rest" style:width="{sessionReach.percent}%"></div>
    {/if}
    {#if pct !== null}
      <div class="fill {level(pct)}" style:width="{pct}%"></div>
    {/if}
    {#if reach && pct !== null}
      <!-- Can't be used before reset (rough estimate); starts at or past the fill. -->
      <div class="lost" style:left="{Math.max(reach.reachable, pct)}%"></div>
    {/if}
    {#if pace !== null && pct !== null}
      <!-- Even-pace tick: fill past it means burning faster than the window allows. -->
      <div class="pace" style:left="{pace * 100}%"></div>
    {/if}
  </div>
</div>

<style>
  .usage {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .usage.bar-above {
    flex-direction: column-reverse;
  }
  .row {
    display: flex;
    align-items: baseline;
    gap: 6px;
    font-size: 12px;
  }
  .label {
    color: var(--muted);
    width: 52px;
  }
  .value {
    /* Fixed width so the percentages line up at the right edge. */
    min-width: 4ch;
    text-align: right;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .detail {
    flex: 1;
    text-align: right;
    color: var(--muted);
    font-size: 11px;
  }
  .track {
    position: relative;
    height: 6px;
    border-radius: 3px;
    background: var(--track);
    overflow: hidden;
  }
  .fill,
  .session-rest,
  .trend {
    position: absolute;
    inset: 0 auto 0 0;
    height: 100%;
    border-radius: 3px;
    transition: width 0.4s ease;
  }
  .trend {
    opacity: var(--trend-opacity);
  }
  /* Neutral, so it stands apart from the coloured trend under it. */
  .session-rest {
    background: var(--text);
    opacity: 0.35;
  }
  /* Chevrons (›››), one per 5px cell: each half's 50% line runs corner to
     corner, so the top "\" and bottom "/" meet at the cell's right middle. */
  .lost {
    position: absolute;
    top: 0;
    bottom: 0;
    right: 0;
    --stroke: transparent calc(50% - 0.8px), var(--muted) 0 calc(50% + 0.8px), transparent 0;
    background:
      linear-gradient(to bottom left, var(--stroke)) left top / 5px 50% repeat-x,
      linear-gradient(to top left, var(--stroke)) left bottom / 5px 50% repeat-x;
    opacity: 0.7;
    transition: left 0.4s ease;
  }
  .pace {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    transform: translateX(-50%);
    background: var(--text);
    opacity: 0.7;
    transition: left 0.4s ease;
  }
  .detail.out {
    color: var(--warn);
  }
  .normal { background: var(--ok); }
  .warning { background: var(--warn); }
  .critical { background: var(--crit); }
</style>
