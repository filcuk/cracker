<script lang="ts">
  // Chart 1: tokens per day as bars, oldest left, with a 0 / half / max axis.
  import type { DayTokens } from "#lib/api.ts";
  import { CHART_H, CHART_W, axisWidth, fitLabel, formatDay, formatTokens, niceMax, hoverOn, type Hover } from "#lib/chart.ts";

  let { days, onhover }: { days: DayTokens[]; onhover: Hover } = $props();

  const TOP = 4;
  const BOTTOM = 14;
  const plotH = CHART_H - TOP - BOTTOM;

  const max = $derived(niceMax(Math.max(0, ...days.map((d) => d.tokens))));
  const ticks = $derived([0, max / 2, max]);
  const LEFT = $derived(axisWidth(ticks.map(formatTokens)));
  const plotW = $derived(CHART_W - LEFT);
  const barW = $derived(plotW / Math.max(1, days.length));
  const y = (v: number) => TOP + plotH * (1 - v / max);
</script>

<svg onpointerover={hoverOn(onhover)} onpointerleave={() => onhover(null)} width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Tokens per day">
  {#each ticks as tick (tick)}
    <line class="grid" x1={LEFT} x2={CHART_W} y1={y(tick)} y2={y(tick)} />
    <text class="axis" x={LEFT - 4} y={y(tick)} text-anchor="end" dominant-baseline="middle">{formatTokens(tick)}</text>
  {/each}
  {#each days as d, i (d.day)}
    {const label = $derived(`${formatDay(d.day)}: ${formatTokens(d.tokens)} tokens`)}
    <g data-hover={label}>
      <title>{label}</title>
      <rect class="hit" x={LEFT + i * barW} y={TOP} width={barW} height={plotH} />
      {#if d.tokens > 0}
        {const top = $derived(Math.min(y(d.tokens), TOP + plotH - 1))}
        <rect class="bar" x={LEFT + i * barW + 0.75} y={top} width={Math.max(1, barW - 1.5)} height={TOP + plotH - top} rx="1" />
      {/if}
      {#if (days.length - 1 - i) % 7 === 0}
        <text class="axis" x={fitLabel(LEFT + (i + 0.5) * barW, formatDay(d.day))} y={CHART_H - 2} text-anchor="middle">{formatDay(d.day)}</text>
      {/if}
    </g>
  {/each}
</svg>

<style>
  .grid {
    stroke: var(--track);
    stroke-width: 1;
  }
  .axis {
    font-size: 9px;
    fill: var(--muted);
    font-variant-numeric: tabular-nums;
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
</style>
