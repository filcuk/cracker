<script lang="ts">
  // Chart 7: estimated tokens per 1% of the session limit, a line per
  // account over the last 30 days; gaps where a day had no estimate.
  import type { Charts } from "#lib/api.ts";
  import { CHART_H, CHART_W, SERIES, axisWidth, fitLabel, formatDay, formatTokens, niceMax, hoverOn, type Hover } from "#lib/chart.ts";

  interface Props {
    points: Charts["perPercent"];
    /** The 30 days on the x axis, oldest first. */
    days: string[];
    accounts: { id: string; label: string }[];
    onhover: Hover;
  }
  let { points, days, accounts, onhover }: Props = $props();

  const RIGHT = 4;
  const BOTTOM = 14;

  const series = $derived(
    accounts
      .map((a, i) => {
        const byDay = new Map(points.filter((p) => p.account === a.id).map((p) => [p.day, p.tokens]));
        // Runs of consecutive days with a value; each is its own line.
        const runs: { i: number; v: number }[][] = [];
        let run: { i: number; v: number }[] = [];
        days.forEach((day, i) => {
          const v = byDay.get(day);
          if (v === undefined) {
            if (run.length) runs.push(run);
            run = [];
          } else run.push({ i, v });
        });
        if (run.length) runs.push(run);
        return {
          ...a,
          short: a.label.length > 18 ? `${a.label.slice(0, 17)}…` : a.label,
          color: SERIES[i % SERIES.length],
          runs,
        };
      })
      .filter((s) => s.runs.length > 0),
  );
  const top = $derived(series.length > 1 ? 16 : 6);
  const max = $derived(niceMax(Math.max(0, ...points.map((p) => p.tokens))));
  const ticks = $derived([0, max / 2, max]);
  const LEFT = $derived(axisWidth(ticks.map(formatTokens)));
  const step = $derived((CHART_W - LEFT - RIGHT) / Math.max(1, days.length));
  const x = (i: number) => LEFT + (i + 0.5) * step;
  const y = (v: number) => top + (1 - v / max) * (CHART_H - top - BOTTOM);
  /** Account of the hovered dot or legend entry: its legend and line stay,
   *  the others dim. */
  let hot = $state<string | null>(null);
</script>

<svg
  onpointerover={hoverOn(onhover, (id) => (hot = id))}
  onpointerleave={() => {
    onhover(null);
    hot = null;
  }}
  width={CHART_W}
  height={CHART_H}
  viewBox="0 0 {CHART_W} {CHART_H}"
  role="img"
  aria-label="Estimated tokens per 1% of the session limit">
  {#if series.length > 1}
    {#each series as s, i (s.id)}
      <g class={["legend-item", { dim: hot && hot !== s.id }]} data-series={s.id} data-hover={s.label} transform="translate({LEFT + i * ((CHART_W - LEFT) / series.length)} 6)">
        <circle cx="3" cy="0" r="3" fill={s.color} />
        <text class="legend" x="9" y="0" dominant-baseline="middle">{s.short}</text>
      </g>
    {/each}
  {/if}
  {#each ticks as tick (tick)}
    <line class="grid" x1={LEFT} x2={CHART_W - RIGHT} y1={y(tick)} y2={y(tick)} />
    <text class="axis" x={LEFT - 4} y={y(tick)} text-anchor="end" dominant-baseline="middle">{formatTokens(tick)}</text>
  {/each}
  {#each days as day, i (day)}
    {#if (days.length - 1 - i) % 7 === 0}
      <text class="axis" x={fitLabel(x(i), formatDay(day))} y={CHART_H - 2} text-anchor="middle">{formatDay(day)}</text>
    {/if}
  {/each}
  {#each series as s (s.id)}
    <g class={{ dim: hot && hot !== s.id }}>
      {#each s.runs as run, r (r)}
        <polyline points={run.map((p) => `${x(p.i)},${y(p.v)}`).join(" ")} fill="none" stroke={s.color} stroke-width="1.5" />
        {#each run as p (p.i)}
          {const label = $derived(`${s.label} · ${formatDay(days[p.i])}: ~${formatTokens(p.v)} tokens per 1%`)}
          {const short = $derived(`${formatDay(days[p.i])}: ~${formatTokens(p.v)} tokens per 1%`)}
          <circle data-hover={short} data-series={s.id} class="dot" cx={x(p.i)} cy={y(p.v)} r="2.5" fill={s.color}>
            <title>{label}</title>
          </circle>
        {/each}
      {/each}
    </g>
  {/each}
</svg>

<style>
  .legend-item {
    cursor: default;
  }
  .dim {
    opacity: 0.3;
    transition: opacity 0.12s linear;
  }
  .grid {
    stroke: var(--track);
  }
  .axis,
  .legend {
    font-size: 9px;
    fill: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .dot:hover {
    r: 4;
  }
</style>
