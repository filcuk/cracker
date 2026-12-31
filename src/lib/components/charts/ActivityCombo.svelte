<script lang="ts">
  // Chart 5: hours a session was working per day (bars, left axis) and
  // minutes one was waiting for the user (line, right axis).
  import type { Charts } from "#lib/api.ts";
  import { CHART_H, CHART_W, axisWidth, fitLabel, formatDay, niceMax, hoverOn, type Hover } from "#lib/chart.ts";

  let { days, onhover }: { days: Charts["activity"]; onhover: Hover } = $props();

  const TOP = 16;
  const BOTTOM = 14;
  const plotH = CHART_H - TOP - BOTTOM;
  const FRACTIONS = [0, 0.5, 1];

  const hours = $derived(days.map((d) => d.activeSecs / 3600));
  const minutes = $derived(days.map((d) => d.waitingSecs / 60));
  const maxH = $derived(niceMax(Math.max(0, ...hours)));
  const maxM = $derived(niceMax(Math.max(0, ...minutes)));
  const round = (v: number) => (v >= 10 ? Math.round(v) : Math.round(v * 10) / 10);
  const LEFT = $derived(axisWidth(FRACTIONS.map((f) => String(round(maxH * f)))));
  const RIGHT = $derived(axisWidth(FRACTIONS.map((f) => String(round(maxM * f)))));
  const plotW = $derived(CHART_W - LEFT - RIGHT);
  const step = $derived(plotW / Math.max(1, days.length));
  const yH = (v: number) => TOP + plotH * (1 - v / maxH);
  const yM = (v: number) => TOP + plotH * (1 - v / maxM);
  const cx = (i: number) => LEFT + (i + 0.5) * step;
  /** Days with any session time; the waiting line skips the others (before
   *  tracking began, or nothing ran), rather than dropping to 0. */
  const runs = $derived.by(() => {
    const out: number[][] = [];
    let run: number[] = [];
    days.forEach((d, i) => {
      if (d.activeSecs > 0 || d.waitingSecs > 0) run.push(i);
      else {
        if (run.length) out.push(run);
        run = [];
      }
    });
    if (run.length) out.push(run);
    return out;
  });
  const span = (secs: number) =>
    secs >= 3600 ? `${Math.floor(secs / 3600)}h ${Math.round((secs % 3600) / 60)}m` : `${Math.round(secs / 60)}m`;
</script>

<svg onpointerover={hoverOn(onhover)} onpointerleave={() => onhover(null)} width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Time working and waiting per day">
  <g transform="translate({LEFT} 6)">
    <rect x="0" y="-3" width="7" height="7" rx="1.5" class="bar" />
    <text class="legend" x="10" y="0" dominant-baseline="middle">working (h)</text>
    <line x1="76" x2="88" y1="0" y2="0" class="line" />
    <text class="legend" x="92" y="0" dominant-baseline="middle">waiting for you (min)</text>
  </g>
  {#each FRACTIONS as f (f)}
    <line class="grid" x1={LEFT} x2={CHART_W - RIGHT} y1={TOP + plotH * (1 - f)} y2={TOP + plotH * (1 - f)} />
    <text class="axis" x={LEFT - 4} y={TOP + plotH * (1 - f)} text-anchor="end" dominant-baseline="middle">{round(maxH * f)}</text>
    <text class="axis waiting" x={CHART_W - RIGHT + 4} y={TOP + plotH * (1 - f)} dominant-baseline="middle">{round(maxM * f)}</text>
  {/each}
  {#each days as d, i (d.day)}
    {const label = $derived(`${formatDay(d.day)}: ${span(d.activeSecs)} working · ${span(d.waitingSecs)} waiting`)}
    <g data-hover={label}>
      <title>{label}</title>
      <rect class="hit" x={LEFT + i * step} y={TOP} width={step} height={plotH} />
      {#if d.activeSecs > 0}
        {const top = $derived(Math.min(yH(hours[i]), TOP + plotH - 1))}
        <rect class="bar" x={LEFT + i * step + 1.5} y={top} width={Math.max(1, step - 3)} height={TOP + plotH - top} rx="1" />
      {/if}
      {#if (days.length - 1 - i) % 7 === 0}
        <text class="axis" x={fitLabel(cx(i), formatDay(d.day))} y={CHART_H - 2} text-anchor="middle">{formatDay(d.day)}</text>
      {/if}
    </g>
  {/each}
  {#each runs as run, r (r)}
    <polyline class="line" points={run.map((i) => `${cx(i)},${yM(minutes[i])}`).join(" ")} fill="none" />
    {#each run as i (i)}
      <circle class="dot" cx={cx(i)} cy={yM(minutes[i])} r="2" />
    {/each}
  {/each}
</svg>

<style>
  .grid {
    stroke: var(--track);
  }
  .axis,
  .legend {
    font-size: 9px;
    fill: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .axis.waiting {
    fill: var(--warn);
  }
  .hit {
    fill: transparent;
  }
  .bar {
    fill: var(--ok);
  }
  g:hover .bar {
    fill: var(--text);
  }
  .line {
    stroke: var(--warn);
    stroke-width: 1.5;
    pointer-events: none;
  }
  .dot {
    fill: var(--warn);
    pointer-events: none;
  }
</style>
