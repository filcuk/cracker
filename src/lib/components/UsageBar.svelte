<script lang="ts">
  import type { LimitWindow } from "$lib/api";
  import { describeProjection, formatFull, formatPercent, level, projection } from "$lib/format";

  interface Props {
    label: string;
    window: LimitWindow | null;
    /** Text after the percentage, e.g. "resets 14:30". */
    detail: string;
    /** Length of the limit window, for the burn-trend projection. */
    durationMs: number;
    now: Date;
  }
  let { label, window, detail, durationMs, now }: Props = $props();

  const pct = $derived(window ? window.percent : null);
  const trend = $derived(projection(window, durationMs, now));
  const title = $derived(
    [window?.resetsAt ? `Resets ${formatFull(window.resetsAt)}` : "", describeProjection(trend, now)]
      .filter(Boolean)
      .join("\n") || undefined,
  );
</script>

<div class="usage" {title}>
  <div class="row">
    <span class="label">{label}</span>
    <span class="value">{pct === null ? "n/a" : formatPercent(pct)}</span>
    <span class="detail">{detail}</span>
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
    {#if pct !== null}
      <div class="fill {level(pct)}" style:width="{pct}%"></div>
    {/if}
  </div>
</div>

<style>
  .row {
    display: flex;
    align-items: baseline;
    gap: 6px;
    font-size: 12px;
    margin-bottom: 3px;
  }
  .label {
    color: var(--muted);
    width: 52px;
  }
  .value {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .detail {
    margin-left: auto;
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
  .trend {
    position: absolute;
    inset: 0 auto 0 0;
    height: 100%;
    border-radius: 3px;
    transition: width 0.4s ease;
  }
  .trend {
    opacity: 0.3;
  }
  .normal { background: var(--ok); }
  .warning { background: var(--warn); }
  .critical { background: var(--crit); }
</style>
