<script lang="ts">
  import type { LimitWindow } from "$lib/api";
  import { formatFull, formatPercent, level } from "$lib/format";

  interface Props {
    label: string;
    window: LimitWindow | null;
    /** Text after the percentage, e.g. "resets 14:30". */
    detail: string;
  }
  let { label, window, detail }: Props = $props();

  const pct = $derived(window ? window.percent : null);
</script>

<div class="usage" title={window?.resetsAt ? `Resets ${formatFull(window.resetsAt)}` : undefined}>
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
    height: 6px;
    border-radius: 3px;
    background: var(--track);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    border-radius: 3px;
    transition: width 0.4s ease;
  }
  .normal { background: var(--ok); }
  .warning { background: var(--warn); }
  .critical { background: var(--crit); }
</style>
