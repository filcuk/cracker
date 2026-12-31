<script lang="ts">
  // Chart 6: tokens per project (top 6), longest bar first.
  import type { Charts } from "#lib/api.ts";
  import { CHART_H, CHART_W, ellipsize, formatTokens, textWidth, hoverOn, type Hover } from "#lib/chart.ts";

  let { projects, onhover }: { projects: Charts["projects"]; onhover: Hover } = $props();

  const FONT_PX = 10;
  /** Widest name column; longer names are cut with "…". */
  const NAME_MAX = 100;
  const GAP = 6;
  const ROWS = 6;
  const rowH = CHART_H / ROWS;

  const max = $derived(Math.max(1, ...projects.map((p) => p.tokens)));
  // Columns as wide as their widest text, so short names leave no gap.
  const nameW = $derived(Math.min(NAME_MAX, Math.ceil(Math.max(0, ...projects.map((p) => textWidth(p.name, FONT_PX))))));
  const valueW = $derived(Math.ceil(Math.max(0, ...projects.map((p) => textWidth(formatTokens(p.tokens), FONT_PX)))) + GAP);
  const barX = $derived(nameW + GAP);
  const barW = $derived(CHART_W - barX - valueW);
</script>

<svg onpointerover={hoverOn(onhover)} onpointerleave={() => onhover(null)} width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Tokens per project">
  {#each projects as p, i (p.folder)}
    {const y = $derived(i * rowH)}
    {const label = $derived(`${p.folder}: ${formatTokens(p.tokens)} tokens`)}
    {const short = $derived(`${p.name}: ${formatTokens(p.tokens)} tokens`)}
    <g data-hover={short}>
      <title>{label}</title>
      <rect class="hit" x="0" {y} width={CHART_W} height={rowH} />
      <text class="name" x={nameW} y={y + rowH / 2} text-anchor="end" dominant-baseline="middle">{ellipsize(p.name, nameW, FONT_PX)}</text>
      <rect class="track" x={barX} y={y + rowH / 2 - 4} width={barW} height="8" rx="2" />
      <rect class="bar" x={barX} y={y + rowH / 2 - 4} width={Math.max(2, (p.tokens / max) * barW)} height="8" rx="2" />
      <text class="value" x={CHART_W} y={y + rowH / 2} text-anchor="end" dominant-baseline="middle">{formatTokens(p.tokens)}</text>
    </g>
  {/each}
</svg>

<style>
  .name,
  .value {
    font-size: 10px;
    fill: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .value {
    fill: var(--text);
  }
  .hit {
    fill: transparent;
  }
  .track {
    fill: var(--track);
  }
  .bar {
    fill: var(--ok);
  }
  g:hover .bar {
    fill: var(--text);
  }
  g:hover .name {
    fill: var(--text);
  }
</style>
