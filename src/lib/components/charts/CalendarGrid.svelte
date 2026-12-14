<script lang="ts">
  // Chart 2: GitHub-style grid of tokens per day; a column per week (Monday
  // on top), shaded in four steps of the busiest day.
  import type { DayTokens } from "#lib/api.ts";
  import { CHART_H, CHART_W, STEP_OPACITY, WEEKDAYS, formatDay, formatTokens, parseDay, step } from "#lib/chart.ts";

  let { days }: { days: DayTokens[] } = $props();

  const CELL = 11;
  const PITCH = 13;
  const LEFT = 26;
  const TOP = 12;

  const cols = $derived(Math.ceil(days.length / 7));
  const max = $derived(Math.max(0, ...days.map((d) => d.tokens)));
  // Grid and legend centred in the space right of the weekday labels.
  const x0 = $derived(LEFT + Math.max(0, (CHART_W - LEFT - (cols * PITCH - 2) - 84) / 2));
  /** Month name over the first column of each month. */
  const months = $derived.by(() => {
    const out: { col: number; label: string }[] = [];
    let last = -1;
    for (let c = 0; c < cols; c++) {
      const first = days[c * 7];
      if (!first) break;
      const m = parseDay(first.day).getMonth();
      if (m !== last) {
        // Skip a label that would collide with the previous one.
        if (!out.length || c - out[out.length - 1].col >= 3) {
          out.push({ col: c, label: parseDay(first.day).toLocaleDateString(undefined, { month: "short" }) });
        }
        last = m;
      }
    }
    return out;
  });
  const legendX = $derived(x0 + cols * PITCH + 12);
</script>

<svg width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Tokens per day, by week">
  {#each [0, 2, 4] as row (row)}
    <text class="axis" x={LEFT - 4} y={TOP + row * PITCH + CELL / 2} text-anchor="end" dominant-baseline="middle">{WEEKDAYS[row]}</text>
  {/each}
  {#each months as m (m.col)}
    <text class="axis" x={x0 + m.col * PITCH} y={TOP - 3}>{m.label}</text>
  {/each}
  {#each days as d, i (d.day)}
    {@const s = step(d.tokens, max)}
    <rect
      class="cell"
      class:empty={s === 0}
      x={x0 + Math.floor(i / 7) * PITCH}
      y={TOP + (i % 7) * PITCH}
      width={CELL}
      height={CELL}
      rx="2"
      fill-opacity={s === 0 ? 1 : STEP_OPACITY[s]}
    >
      <title>{formatDay(d.day)}: {formatTokens(d.tokens)} tokens</title>
    </rect>
  {/each}
  <g transform="translate({legendX} {TOP + 6 * PITCH})">
    <text class="axis" x="0" y={CELL / 2} dominant-baseline="middle">Less</text>
    {#each [0, 1, 2, 3, 4] as s (s)}
      <rect class="cell" class:empty={s === 0} x={22 + s * 9} y="2" width="7" height="7" rx="1.5" fill-opacity={s === 0 ? 1 : STEP_OPACITY[s]} />
    {/each}
    <text class="axis" x={22 + 5 * 9 + 2} y={CELL / 2} dominant-baseline="middle">More</text>
  </g>
</svg>

<style>
  .axis {
    font-size: 9px;
    fill: var(--muted);
  }
  .cell {
    fill: var(--ok);
  }
  .cell.empty {
    fill: var(--track);
  }
  rect.cell:hover {
    stroke: var(--text);
    stroke-width: 1;
  }
</style>
