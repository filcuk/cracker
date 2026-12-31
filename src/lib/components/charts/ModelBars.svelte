<script lang="ts">
  // Chart 7: tokens per model over 30 days, most first, with each model's
  // share of the total. Past 6 models, the rest are summed as "other".
  import type { Charts } from "#lib/api.ts";
  import { CHART_H, CHART_W, ellipsize, formatTokens, shortModel, textWidth, hoverOn, type Hover } from "#lib/chart.ts";

  let { models, onhover }: { models: Charts["models"]; onhover: Hover } = $props();

  const FONT_PX = 10;
  /** Widest name column; longer names are cut with "…". */
  const NAME_MAX = 100;
  const GAP = 6;
  const ROWS = 6;
  const rowH = CHART_H / ROWS;

  const total = $derived(models.reduce((n, m) => n + m.tokens, 0));
  const rows = $derived.by(() => {
    const named = models.map((m) => ({ name: shortModel(m.model), full: m.model, tokens: m.tokens }));
    if (named.length <= ROWS) return named;
    const rest = named.slice(ROWS - 1);
    return [
      ...named.slice(0, ROWS - 1),
      { name: "other", full: rest.map((r) => r.full).join(", "), tokens: rest.reduce((n, r) => n + r.tokens, 0) },
    ];
  });
  const share = (n: number) => `${Math.round((n / Math.max(1, total)) * 100)}%`;
  const value = (n: number) => `${formatTokens(n)} · ${share(n)}`;
  const max = $derived(Math.max(1, ...rows.map((r) => r.tokens)));
  // Columns as wide as their widest text, so short names leave no gap.
  const nameW = $derived(Math.min(NAME_MAX, Math.ceil(Math.max(0, ...rows.map((r) => textWidth(r.name, FONT_PX))))));
  const valueW = $derived(Math.ceil(Math.max(0, ...rows.map((r) => textWidth(value(r.tokens), FONT_PX)))) + GAP);
  const barX = $derived(nameW + GAP);
  const barW = $derived(CHART_W - barX - valueW);
</script>

<svg onpointerover={hoverOn(onhover)} onpointerleave={() => onhover(null)} width={CHART_W} height={CHART_H} viewBox="0 0 {CHART_W} {CHART_H}" role="img" aria-label="Tokens per model">
  {#each rows as r, i (r.full)}
    {const y = $derived(i * rowH)}
    {const short = $derived(`${r.name}: ${formatTokens(r.tokens)} tokens (${share(r.tokens)})`)}
    <g data-hover={short}>
      <title>{r.full}: {formatTokens(r.tokens)} tokens ({share(r.tokens)})</title>
      <rect class="hit" x="0" {y} width={CHART_W} height={rowH} />
      <text class="name" x={nameW} y={y + rowH / 2} text-anchor="end" dominant-baseline="middle">{ellipsize(r.name, nameW, FONT_PX)}</text>
      <rect class="track" x={barX} y={y + rowH / 2 - 4} width={barW} height="8" rx="2" />
      <rect class="bar" x={barX} y={y + rowH / 2 - 4} width={Math.max(2, (r.tokens / max) * barW)} height="8" rx="2" />
      <text class="value" x={CHART_W} y={y + rowH / 2} text-anchor="end" dominant-baseline="middle">{value(r.tokens)}</text>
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
