<script lang="ts">
  // Chart 4: highest weekly-limit % each week reached, a line per account;
  // the current week (peak so far) is a hollow dot.
  import type { Charts } from "#lib/api.ts";
  import { CHART_H, CHART_W, SERIES, axisWidth, formatDay, seriesOn } from "#lib/chart.ts";
  import { tip } from "#lib/tip.svelte.ts";

  interface Props {
    peaks: Charts["weekPeaks"];
    /** Shown accounts, in widget order (sets each line's colour). */
    accounts: { id: string; label: string }[];
  }
  let { peaks, accounts }: Props = $props();

  const LEFT = axisWidth(["100%"]);
  const RIGHT = 6;
  const BOTTOM = 14;

  const series = $derived(
    accounts
      .map((a, i) => ({
        ...a,
        // Labels default to email addresses; keep the legend on one line.
        short: a.label.length > 18 ? `${a.label.slice(0, 17)}…` : a.label,
        color: SERIES[i % SERIES.length],
        points: peaks
          .filter((p) => p.account === a.id)
          .map((p) => ({ ...p, t: Date.parse(p.resetsAt) }))
          .sort((x, y) => x.t - y.t),
      }))
      .filter((s) => s.points.length > 0),
  );
  const top = $derived(series.length > 1 ? 16 : 6);
  const span = $derived.by(() => {
    const ts = series.flatMap((s) => s.points.map((p) => p.t));
    const lo = Math.min(...ts);
    const hi = Math.max(...ts);
    // One week only: centre it.
    return hi > lo ? { lo, hi } : { lo: lo - 3.5 * 86_400_000, hi: hi + 3.5 * 86_400_000 };
  });
  const x = (t: number) => LEFT + ((t - span.lo) / (span.hi - span.lo)) * (CHART_W - LEFT - RIGHT);
  const y = (p: number) => top + (1 - Math.min(100, p) / 100) * (CHART_H - top - BOTTOM);
  const ends = $derived([span.lo, span.hi]);
  /** Account of the hovered dot or legend entry: its legend and line stay,
   *  the others dim. */
  let hot = $state<string | null>(null);
</script>

<svg
  onpointerover={seriesOn((id) => (hot = id))}
  onpointerleave={() => (hot = null)}
  width={CHART_W}
  height={CHART_H}
  viewBox="0 0 {CHART_W} {CHART_H}"
  role="img"
  aria-label="Weekly limit peaks">
  {#if series.length > 1}
    {#each series as s, i (s.id)}
      <g class={["legend-item", { dim: hot && hot !== s.id }]} data-series={s.id} {@attach tip(() => (s.label === s.short ? null : { text: s.label }), { mark: true })} transform="translate({LEFT + i * ((CHART_W - LEFT) / series.length)} 6)">
        <circle cx="3" cy="0" r="3" fill={s.color} />
        <text class="legend" x="9" y="0" dominant-baseline="middle">{s.short}</text>
      </g>
    {/each}
  {/if}
  {#each [0, 50, 100] as tick (tick)}
    <line class="grid" x1={LEFT} x2={CHART_W - RIGHT} y1={y(tick)} y2={y(tick)} />
    <text class="axis" x={LEFT - 4} y={y(tick)} text-anchor="end" dominant-baseline="middle">{tick}%</text>
  {/each}
  {#each ends as t, i (i)}
    <text class="axis" x={x(t)} y={CHART_H - 2} text-anchor={i === 0 ? "start" : "end"}>{formatDay(new Date(t))}</text>
  {/each}
  {#each series as s (s.id)}
    <g class={{ dim: hot && hot !== s.id }}>
      <polyline points={s.points.map((p) => `${x(p.t)},${y(p.peak)}`).join(" ")} fill="none" stroke={s.color} stroke-width="1.5" />
      {#each s.points as p (p.t)}
        {const value = $derived(`${Math.round(p.peak)}%${p.open ? " so far" : ""}`)}
        <circle
          {@attach tip(
            () => ({
              heading: `Week to ${formatDay(new Date(p.t))}`,
              ...(series.length > 1
                ? { rows: [{ swatch: "block", color: s.color, label: s.label, value }] }
                : { text: value }),
            }),
            { mark: true },
          )}
          data-series={s.id} class={["dot", { open: p.open }]} cx={x(p.t)} cy={y(p.peak)} r="3" stroke={s.color} fill={p.open ? "var(--bg-opaque)" : s.color}
        />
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
    stroke-width: 1;
  }
  .axis,
  .legend {
    font-size: 9px;
    fill: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .dot {
    stroke-width: 1.5;
  }
  .dot:hover {
    r: 4.5;
  }
</style>
