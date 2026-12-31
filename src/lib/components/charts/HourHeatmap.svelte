<script lang="ts">
  // Chart 3: tokens by weekday (rows, Monday first) and local hour (columns),
  // hour labels on top so the rows line up with the calendar grid's. The
  // current hour's cell is outlined.
  import { CHART_H, CHART_W, ROW_H, ROW_LABEL_W, ROW_STRIP_H, STEP_OPACITY, WEEKDAYS, formatTokens, step, hoverOn, type Hover } from "#lib/chart.ts";

  /** `now`: when the data was loaded, for the current-hour outline. */
  let { cells, now, onhover }: { cells: number[][]; now: Date; onhover: Hover } = $props();

  const LEFT = ROW_LABEL_W;
  const cellW = (CHART_W - LEFT) / 24;
  const cellH = ROW_H;
  const hour = (h: number) => `${String(h).padStart(2, "0")}:00`;

  const max = $derived(Math.max(0, ...cells.flat()));
  const nowDay = $derived((now.getDay() + 6) % 7);
  const nowHour = $derived(now.getHours());
</script>

<svg onpointerover={hoverOn(onhover)} onpointerleave={() => onhover(null)} width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Tokens by weekday and hour">
  {#each cells as row, d (d)}
    <text class="axis" x={LEFT - 4} y={ROW_STRIP_H + (d + 0.5) * cellH} text-anchor="end" dominant-baseline="middle">{WEEKDAYS[d]}</text>
    {#each row as value, h (h)}
      {const s = $derived(step(value, max))}
      {const label = $derived(`${WEEKDAYS[d]} ${hour(h)}–${hour((h + 1) % 24)}: ${formatTokens(value)} tokens`)}
      <rect data-hover={label}
        class={["cell", { empty: s === 0, now: d === nowDay && h === nowHour }]}
        x={LEFT + h * cellW + 0.5}
        y={ROW_STRIP_H + d * cellH + 0.5}
        width={cellW - 1}
        height={cellH - 1}
        rx="1.5"
        fill-opacity={s === 0 ? 1 : STEP_OPACITY[s]}
      >
        <title>{label}</title>
      </rect>
    {/each}
  {/each}
  {#each [0, 6, 12, 18] as h (h)}
    <text class="axis" x={LEFT + h * cellW} y={ROW_STRIP_H - 3}>{String(h).padStart(2, "0")}</text>
  {/each}
</svg>

<style>
  .axis {
    font-size: 9px;
    fill: var(--muted);
    font-variant-numeric: tabular-nums;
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
