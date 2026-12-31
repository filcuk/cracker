<script lang="ts">
  // Chart 8: estimated tokens per 1% of the session limit, a line per account
  // and model over the last 30 days; gaps where a day had no estimate. Each
  // account keeps its colour; its other models are dashed. Detected changes
  // (`changes`) are dashed vertical markers with ▲/▼.
  import type { Charts } from "#lib/api.ts";
  import {
    CHART_H,
    CHART_W,
    SERIES,
    axisWidth,
    ellipsize,
    fitLabel,
    formatDay,
    formatTokens,
    niceMax,
    shortAccount,
    shortModel,
    hoverOn,
    type Hover,
  } from "#lib/chart.ts";

  interface Props {
    points: Charts["perPercent"];
    changes: Charts["changes"];
    /** The 30 days on the x axis, oldest first. */
    days: string[];
    accounts: { id: string; label: string }[];
    onhover: Hover;
  }
  let { points, changes, days, accounts, onhover }: Props = $props();

  const RIGHT = 4;
  const BOTTOM = 14;
  /** Dash patterns for an account's 1st, 2nd, 3rd… model. */
  const DASHES = ["", "4 2", "1.5 2"];
  const LEGEND_PER_ROW = 3;
  const LEGEND_ROW_H = 11;

  const key = (account: string, model: string) => `${account}|${model}`;
  const series = $derived.by(() => {
    const multiAccount = new Set(points.map((p) => p.account)).size > 1;
    const multiModel = new Set(points.map((p) => p.model)).size > 1;
    return accounts.flatMap((a, ai) => {
      const mine = points.filter((p) => p.account === a.id);
      // The account's models, the one with the most days first (solid).
      const counts = new Map<string, number>();
      for (const p of mine) counts.set(p.model, (counts.get(p.model) ?? 0) + 1);
      const models = [...counts.keys()].sort((m, n) => counts.get(n)! - counts.get(m)! || m.localeCompare(n));
      return models.map((model, mi) => {
        const byDay = new Map(mine.filter((p) => p.model === model).map((p) => [p.day, p.tokens]));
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
        const name = [multiAccount ? shortAccount(a.label) : "", multiModel ? shortModel(model) : ""]
          .filter(Boolean)
          .join(" · ");
        return {
          id: key(a.id, model),
          account: a.id,
          model,
          name,
          full: `${a.label} · ${model}`,
          color: SERIES[ai % SERIES.length],
          dash: DASHES[Math.min(mi, DASHES.length - 1)],
          runs,
        };
      });
    }).filter((s) => s.runs.length > 0);
  });
  const legendRows = $derived(series.length > 1 ? Math.ceil(series.length / LEGEND_PER_ROW) : 0);
  const perRow = $derived(Math.min(LEGEND_PER_ROW, series.length));
  const top = $derived(legendRows ? 6 + legendRows * LEGEND_ROW_H : 6);
  const max = $derived(niceMax(Math.max(0, ...points.map((p) => p.tokens))));
  const ticks = $derived([0, max / 2, max]);
  const LEFT = $derived(axisWidth(ticks.map(formatTokens)));
  const slot = $derived((CHART_W - LEFT) / Math.max(1, perRow));
  const step = $derived((CHART_W - LEFT - RIGHT) / Math.max(1, days.length));
  const x = (i: number) => LEFT + (i + 0.5) * step;
  const y = (v: number) => top + (1 - v / max) * (CHART_H - top - BOTTOM);
  /** Changes on a shown series and day, with where to draw them. */
  const markers = $derived(
    changes.flatMap((c) => {
      const s = series.find((s) => s.id === key(c.account, c.model));
      const i = days.indexOf(c.day);
      return s && i >= 0 ? [{ ...c, s, i }] : [];
    }),
  );
  const factorText = (f: number) => `${f >= 1 ? "▲" : "▼"}${f.toFixed(1)}×`;
  /** Series of the hovered dot, marker or legend entry; the others dim. */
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
  aria-label="Estimated tokens per 1% of the session limit"
>
  {#if legendRows}
    {#each series as s, i (s.id)}
      <g
        class={["legend-item", { dim: hot && hot !== s.id }]}
        data-series={s.id}
        data-hover={s.full}
        transform="translate({LEFT + (i % perRow) * slot} {6 + Math.floor(i / perRow) * LEGEND_ROW_H})"
      >
        <line x1="0" x2="10" y1="0" y2="0" stroke={s.color} stroke-width="1.5" stroke-dasharray={s.dash || undefined} />
        <text class="legend" x="13" y="0" dominant-baseline="middle">{ellipsize(s.name, slot - 17)}</text>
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
  {#each markers as m (`${m.s.id}|${m.day}`)}
    {const text = $derived(`From ${formatDay(m.day)}: ${factorText(m.factor)} per 1%${m.s.name ? ` · ${m.s.name}` : ""}`)}
    <g class={["marker", { dim: hot && hot !== m.s.id }]} data-series={m.s.id} data-hover={text}>
      <title>From {formatDay(m.day)}, ~{m.factor.toFixed(1)}× the tokens per 1% before ({m.s.full})</title>
      <line class="marker-line" x1={x(m.i)} x2={x(m.i)} y1={top} y2={CHART_H - BOTTOM} stroke={m.s.color} />
      <!-- Wider invisible line to hover. -->
      <line class="marker-hit" x1={x(m.i)} x2={x(m.i)} y1={top} y2={CHART_H - BOTTOM} />
      <text class="marker-text" x={x(m.i) + 2} y={top + 6} fill={m.s.color}>{m.factor >= 1 ? "▲" : "▼"}</text>
    </g>
  {/each}
  {#each series as s (s.id)}
    <g class={{ dim: hot && hot !== s.id }}>
      {#each s.runs as run, r (r)}
        <polyline
          points={run.map((p) => `${x(p.i)},${y(p.v)}`).join(" ")}
          fill="none"
          stroke={s.color}
          stroke-width="1.5"
          stroke-dasharray={s.dash || undefined}
        />
        {#each run as p (p.i)}
          {const label = $derived(`${s.full} · ${formatDay(days[p.i])}: ~${formatTokens(p.v)} tokens per 1%`)}
          {const short = $derived(`${formatDay(days[p.i])}: ~${formatTokens(p.v)} per 1%${s.name ? ` · ${s.name}` : ""}`)}
          <circle data-hover={short} data-series={s.id} class="dot" cx={x(p.i)} cy={y(p.v)} r="2.5" fill={s.color}>
            <title>{label}</title>
          </circle>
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
