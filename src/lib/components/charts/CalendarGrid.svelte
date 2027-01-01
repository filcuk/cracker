<script lang="ts">
  // Chart 2: GitHub-style grid of tokens per day; a column per week (Monday
  // on top), the latest weeks that fit, shaded in four steps of the busiest
  // day. Rows match the hour heatmap's. Today (the last day) is outlined.
  import type { DayTokens } from "#lib/api.ts";
  import {
    CALENDAR_COLS,
    CHART_H,
    CHART_W,
    ROW_H,
    ROW_LABEL_W,
    ROW_STRIP_H,
    STEP_OPACITY,
    WEEKDAYS,
    formatDay,
    formatTokens,
    parseDay,
    step,
    hoverOn,
    type Hover,
  } from "#lib/chart.ts";

  /** Starts on a Monday; already cut to `CALENDAR_COLS` weeks. */
  let { days, onhover }: { days: DayTokens[]; onhover: Hover } = $props();

  const cols = $derived(Math.min(CALENDAR_COLS, Math.ceil(days.length / 7)));
  const max = $derived(Math.max(0, ...days.map((d) => d.tokens)));
  // Right-aligned, so the current week sits at the edge.
  const x0 = $derived(CHART_W - cols * ROW_H);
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
</script>

<svg onpointerover={hoverOn(onhover)} onpointerleave={() => onhover(null)} width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Tokens per day, by week">
  {#each WEEKDAYS as name, row (name)}
    <text class="axis" x={ROW_LABEL_W - 4} y={ROW_STRIP_H + (row + 0.5) * ROW_H} text-anchor="end" dominant-baseline="middle">{name}</text>
  {/each}
  {#each months as m (m.col)}
    <text class="axis" x={x0 + m.col * ROW_H} y={ROW_STRIP_H - 3}>{m.label}</text>
  {/each}
  {#each days as d, i (d.day)}
    {const s = $derived(step(d.tokens, max))}
    {const label = $derived(`${formatDay(d.day)}: ${formatTokens(d.tokens)} tokens`)}
    <rect data-hover={label}
      class={["cell", { empty: s === 0, now: i === days.length - 1 }]}
      x={x0 + Math.floor(i / 7) * ROW_H + 0.5}
      y={ROW_STRIP_H + (i % 7) * ROW_H + 0.5}
      width={ROW_H - 1}
      height={ROW_H - 1}
      rx="2"
      fill-opacity={s === 0 ? 1 : STEP_OPACITY[s]}
    >
      <title>{label}</title>
    </rect>
  {/each}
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
  .cell.now {
    stroke: var(--text);
    stroke-opacity: 0.6;
    stroke-width: 1;
  }
  .cell:hover {
    stroke: var(--text);
    stroke-width: 1;
  }
</style>
