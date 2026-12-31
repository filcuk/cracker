<script lang="ts">
  // Chart 8: cache misses per day: the split between cache writes and
  // uncached input, as a 100% stacked area (gaps on days with neither).
  // Cache reads (the hits, usually well over 90%) are left out of the area so
  // the misses are readable; the panel subtitle and hover text give the hit rate.
  import type { Charts } from "#lib/api.ts";
  import { CHART_H, CHART_W, SERIES, axisWidth, fitLabel, formatDay, formatTokens } from "#lib/chart.ts";

  let { days }: { days: Charts["cache"] } = $props();

  const LEFT = axisWidth(["100%"]);
  const RIGHT = 4;
  const TOP = 16;
  const BOTTOM = 14;
  const plotH = CHART_H - TOP - BOTTOM;
  /** Bottom to top. */
  const LAYERS = [
    { key: "write", label: "cache write", color: SERIES[1] },
    { key: "input", label: "uncached", color: "var(--warn)" },
  ] as const;

  const step = $derived((CHART_W - LEFT - RIGHT) / Math.max(1, days.length));
  const x = (i: number) => LEFT + (i + 0.5) * step;
  const y = (f: number) => TOP + plotH * (1 - f);
  /** Misses only (the area's 100%). */
  const total = (d: Charts["cache"][number]) => d.write + d.input;
  const all = (d: Charts["cache"][number]) => d.read + d.write + d.input;
  const pct = (v: number) => `${Math.round(v * 100)}%`;

  /** Runs of consecutive days with any input; each gets its own areas. */
  const runs = $derived.by(() => {
    const out: number[][] = [];
    let run: number[] = [];
    days.forEach((d, i) => {
      if (total(d) > 0) run.push(i);
      else {
        if (run.length) out.push(run);
        run = [];
      }
    });
    if (run.length) out.push(run);
    return out;
  });

  /** Polygon for one layer over one run: its top edge forwards, bottom back. */
  function area(run: number[], layer: number): string {
    // A lone day is drawn as a narrow block rather than a line.
    const xs = run.length === 1 ? [x(run[0]) - step * 0.4, x(run[0]) + step * 0.4] : run.map(x);
    const idx = run.length === 1 ? [run[0], run[0]] : run;
    const cum = (i: number, upto: number) => {
      const d = days[i];
      return LAYERS.slice(0, upto).reduce((n, l) => n + d[l.key], 0) / total(d);
    };
    const upper = idx.map((i, k) => `${xs[k]},${y(cum(i, layer + 1))}`);
    const lower = idx.map((i, k) => `${xs[k]},${y(cum(i, layer))}`).reverse();
    return [...upper, ...lower].join(" ");
  }
</script>

<svg width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Cache misses per day: cache writes and uncached input">
  {#each LAYERS as l, i (l.key)}
    <g transform="translate({LEFT + i * 84} 6)">
      <rect x="0" y="-3" width="7" height="7" rx="1.5" fill={l.color} />
      <text class="legend" x="10" y="0" dominant-baseline="middle">{l.label}</text>
    </g>
  {/each}
  {#each [0, 0.5, 1] as f (f)}
    <line class="grid" x1={LEFT} x2={CHART_W - RIGHT} y1={y(f)} y2={y(f)} />
    <text class="axis" x={LEFT - 4} y={y(f)} text-anchor="end" dominant-baseline="middle">{pct(f)}</text>
  {/each}
  {#each runs as run, r (r)}
    {#each LAYERS as l, k (l.key)}
      <polygon points={area(run, k)} fill={l.color} fill-opacity="0.8" />
    {/each}
  {/each}
  {#each days as d, i (d.day)}
    <g>
      {#if total(d) > 0}
        <title>{formatDay(d.day)}: {pct(d.write / total(d))} cache writes ({formatTokens(d.write)}), {pct(d.input / total(d))} uncached ({formatTokens(d.input)}); hit rate {pct(d.read / all(d))}</title>
      {:else}
        <title>{formatDay(d.day)}: no tokens</title>
      {/if}
      <rect class="hit" x={LEFT + i * step} y={TOP} width={step} height={plotH} />
      {#if (days.length - 1 - i) % 7 === 0}
        <text class="axis" x={fitLabel(x(i), formatDay(d.day))} y={CHART_H - 2} text-anchor="middle">{formatDay(d.day)}</text>
      {/if}
    </g>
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
  .hit {
    fill: transparent;
  }
  .hit:hover {
    fill: rgba(255, 255, 255, 0.12);
  }
</style>
