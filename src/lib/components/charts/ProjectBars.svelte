<script lang="ts">
  // Chart 6: tokens per project (top 6), longest bar first.
  import type { Charts } from "#lib/api.ts";
  import { CHART_H, CHART_W, formatTokens } from "#lib/chart.ts";

  let { projects }: { projects: Charts["projects"] } = $props();

  const NAME_W = 88;
  const VALUE_W = 34;
  const ROWS = 6;
  const rowH = CHART_H / ROWS;
  const barX = NAME_W + 6;
  const barW = CHART_W - barX - VALUE_W;
  /** SVG text doesn't ellipsise; cut long names by length. */
  const short = (s: string) => (s.length > 15 ? `${s.slice(0, 14)}…` : s);

  const max = $derived(Math.max(1, ...projects.map((p) => p.tokens)));
</script>

<svg width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Tokens per project">
  {#each projects as p, i (p.folder)}
    {const y = $derived(i * rowH)}
    <g>
      <title>{p.folder}: {formatTokens(p.tokens)} tokens</title>
      <rect class="hit" x="0" {y} width={CHART_W} height={rowH} />
      <text class="name" x={NAME_W} y={y + rowH / 2} text-anchor="end" dominant-baseline="middle">{short(p.name)}</text>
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
