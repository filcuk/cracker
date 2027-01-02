<script lang="ts">
  // Charts 8 and 9: estimated tokens per 1% of the session limit over the
  // last 30 days, a line per series (accounts, or models); gaps where a day
  // had no estimate. Detected changes are dashed vertical markers with ▲/▼.
  import type { PerPercent, PerPercentChange } from "#lib/api.ts";
  import {
    CHART_H,
    CHART_W,
    axisWidth,
    ellipsize,
    fitLabel,
    formatDay,
    formatTokens,
    niceMax,
    seriesOn,
  } from "#lib/chart.ts";
  import { tip } from "#lib/tip.svelte.ts";

  /** A line: `key` matches `PerPercent.key`; `name` goes in the legend,
   *  `full` in tooltips. */
  export interface Line {
    key: string;
    name: string;
    full: string;
    color: string;
  }

  interface Props {
    points: PerPercent[];
    changes: PerPercentChange[];
    /** The 30 days on the x axis, oldest first. */
    days: string[];
    /** In legend order; lines without data are left out. */
    lines: Line[];
  }
  let { points, changes, days, lines }: Props = $props();

  const RIGHT = 4;
  const BOTTOM = 14;
  const LEGEND_PER_ROW = 3;
  const LEGEND_ROW_H = 11;

  const series = $derived(
    lines
      .map((l) => {
        const byDay = new Map(points.filter((p) => p.key === l.key).map((p) => [p.day, p.tokens]));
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
        return { ...l, runs };
      })
      .filter((s) => s.runs.length > 0),
  );
  const shownKeys = $derived(new Set(series.map((s) => s.key)));
  const legendRows = $derived(series.length > 1 ? Math.ceil(series.length / LEGEND_PER_ROW) : 0);
  const perRow = $derived(Math.min(LEGEND_PER_ROW, series.length));
  const top = $derived(legendRows ? 6 + legendRows * LEGEND_ROW_H : 6);
  const max = $derived(niceMax(Math.max(0, ...points.filter((p) => shownKeys.has(p.key)).map((p) => p.tokens))));
  const ticks = $derived([0, max / 2, max]);
  const LEFT = $derived(axisWidth(ticks.map(formatTokens)));
  const slot = $derived((CHART_W - LEFT) / Math.max(1, perRow));
  const step = $derived((CHART_W - LEFT - RIGHT) / Math.max(1, days.length));
  const x = (i: number) => LEFT + (i + 0.5) * step;
  const y = (v: number) => top + (1 - v / max) * (CHART_H - top - BOTTOM);
  /** Changes on a shown line and day, with where to draw them. */
  const markers = $derived(
    changes.flatMap((c) => {
      const s = series.find((s) => s.key === c.key);
      const i = days.indexOf(c.day);
      return s && i >= 0 ? [{ ...c, s, i }] : [];
    }),
  );
  const factorText = (f: number) => `${f >= 1 ? "▲" : "▼"}${f.toFixed(1)}×`;
  /** Line of the hovered dot, marker or legend entry; the others dim. */
  let hot = $state<string | null>(null);
  const many = $derived(series.length > 1);
</script>

<svg
  onpointerover={seriesOn((id) => (hot = id))}
  onpointerleave={() => (hot = null)}
  width={CHART_W}
  height={CHART_H}
  viewBox="0 0 {CHART_W} {CHART_H}"
  role="img"
  aria-label="Estimated tokens per 1% of the session limit"
>
  {#if legendRows}
    {#each series as s, i (s.key)}
      <g
        class={["legend-item", { dim: hot && hot !== s.key }]}
        data-series={s.key}
        {@attach tip(() => (s.full === s.name ? null : { text: s.full }), { mark: true })}
        transform="translate({LEFT + (i % perRow) * slot} {6 + Math.floor(i / perRow) * LEGEND_ROW_H})"
      >
        <circle cx="3" cy="0" r="3" fill={s.color} />
        <text class="legend" x="9" y="0" dominant-baseline="middle">{ellipsize(s.name, slot - 13)}</text>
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
  {#each markers as m (`${m.s.key}|${m.day}`)}
    <g class={["marker", { dim: hot && hot !== m.s.key }]} data-series={m.s.key}
      {@attach tip(
        () => ({
          heading: `From ${formatDay(m.day)}`,
          rows: many
            ? [{ swatch: "block", color: m.s.color, label: m.s.full, value: factorText(m.factor) }]
            : undefined,
          text: many ? "Change in tokens per 1%" : `${factorText(m.factor)} tokens per 1%`,
        }),
        { mark: true },
      )}
    >
      <line class="marker-line" x1={x(m.i)} x2={x(m.i)} y1={top} y2={CHART_H - BOTTOM} stroke={m.s.color} />
      <!-- Wider invisible line to hover. -->
      <line class="marker-hit" x1={x(m.i)} x2={x(m.i)} y1={top} y2={CHART_H - BOTTOM} />
      <text class="marker-text" x={x(m.i) + 2} y={top + 6} fill={m.s.color}>{m.factor >= 1 ? "▲" : "▼"}</text>
    </g>
  {/each}
  {#each series as s (s.key)}
    <g class={{ dim: hot && hot !== s.key }}>
      {#each s.runs as run, r (r)}
        <polyline points={run.map((p) => `${x(p.i)},${y(p.v)}`).join(" ")} fill="none" stroke={s.color} stroke-width="1.5" />
        {#each run as p (p.i)}
          <circle
            {@attach tip(
              () => ({
                heading: formatDay(days[p.i]),
                ...(many
                  ? { rows: [{ swatch: "block", color: s.color, label: s.full, value: `~${formatTokens(p.v)} per 1%` }] }
                  : { text: `~${formatTokens(p.v)} tokens per 1%` }),
              }),
              { mark: true },
            )}
            data-series={s.key} class="dot" cx={x(p.i)} cy={y(p.v)} r="2.5" fill={s.color}
          />
        {/each}
      {/each}
    </g>
  {/each}
</svg>

<style>
  .legend-item,
  .marker {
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
  .marker-line {
    stroke-width: 1;
    stroke-dasharray: 2 2;
    stroke-opacity: 0.7;
  }
  .marker-hit {
    stroke: transparent;
    stroke-width: 7;
  }
  .marker-text {
    font-size: 7px;
  }
  .marker:hover .marker-line {
    stroke-opacity: 1;
  }
  .dot:hover {
    r: 4;
  }
</style>
