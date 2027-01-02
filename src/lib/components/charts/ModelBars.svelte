<script lang="ts">
  // Chart 7: tokens per model over 30 days, most first, with each model's
  // share of the total. Past the rows that fit, the rest are summed as
  // "other". With two or more accounts, each bar is split by account
  // (widget order, `SERIES` colours) with a legend on top.
  import type { Charts } from "#lib/api.ts";
  import {
    CHART_H,
    CHART_W,
    SERIES,
    ellipsize,
    formatTokens,
    shortAccount,
    shortModel,
    textWidth,
    seriesOn,
  } from "#lib/chart.ts";
  import { tip, type Tip } from "#lib/tip.svelte.ts";

  interface Props {
    /** Per model and account, biggest model first. */
    models: Charts["models"];
    accounts: { id: string; label: string }[];
  }
  let { models, accounts }: Props = $props();

  const FONT_PX = 10;
  /** Widest name column; longer names are cut with "…". */
  const NAME_MAX = 100;
  const GAP = 6;
  const LEGEND_H = 14;

  /** Accounts with tokens, keeping their widget colour. */
  const series = $derived(
    accounts
      .map((a, i) => ({ ...a, short: shortAccount(a.label), color: SERIES[i % SERIES.length] }))
      .filter((a) => models.some((m) => m.account === a.id)),
  );
  const stacked = $derived(series.length > 1);
  const top = $derived(stacked ? LEGEND_H : 0);
  const maxRows = $derived(stacked ? 5 : 6);
  const rowH = $derived((CHART_H - top) / maxRows);

  type Row = { name: string; full: string; tokens: number; parts: Map<string, number> };
  const rows = $derived.by(() => {
    const byModel = new Map<string, Row>();
    for (const m of models) {
      let r = byModel.get(m.model);
      if (!r) byModel.set(m.model, (r = { name: shortModel(m.model), full: m.model, tokens: 0, parts: new Map() }));
      r.tokens += m.tokens;
      r.parts.set(m.account, (r.parts.get(m.account) ?? 0) + m.tokens);
    }
    const all = [...byModel.values()].sort((a, b) => b.tokens - a.tokens);
    if (all.length <= maxRows) return all;
    const rest = all.slice(maxRows - 1);
    const other: Row = { name: "other", full: rest.map((r) => r.full).join(", "), tokens: 0, parts: new Map() };
    for (const r of rest) {
      other.tokens += r.tokens;
      for (const [a, n] of r.parts) other.parts.set(a, (other.parts.get(a) ?? 0) + n);
    }
    return [...all.slice(0, maxRows - 1), other];
  });
  const total = $derived(rows.reduce((n, r) => n + r.tokens, 0));
  const share = (n: number) => `${Math.round((n / Math.max(1, total)) * 100)}%`;
  const value = (n: number) => `${formatTokens(n)} · ${share(n)}`;
  const max = $derived(Math.max(1, ...rows.map((r) => r.tokens)));
  // Columns as wide as their widest text, so short names leave no gap.
  const nameW = $derived(Math.min(NAME_MAX, Math.ceil(Math.max(0, ...rows.map((r) => textWidth(r.name, FONT_PX))))));
  const valueW = $derived(Math.ceil(Math.max(0, ...rows.map((r) => textWidth(value(r.tokens), FONT_PX)))) + GAP);
  const barX = $derived(nameW + GAP);
  const barW = $derived(CHART_W - barX - valueW);
  /** A row's bar segments, left to right in account order. */
  const segments = (r: Row) => {
    let left = 0;
    return series.flatMap((s) => {
      const v = r.parts.get(s.id) ?? 0;
      if (v <= 0) return [];
      const seg = { s, v, x: barX + (left / max) * barW, w: (v / max) * barW };
      left += v;
      return [seg];
    });
  };
  /** What the row doesn't show: the account split, and the full model id(s)
   *  when the name is cut or stands for several. */
  function rowTip(r: Row, shownName: string): Tip | null {
    const rest = r.name === "other";
    if (!stacked && !rest && shownName === r.name) return null;
    return {
      heading: rest ? "Other models" : r.full,
      rows: stacked
        ? segments(r).map((g) => ({ swatch: "block", color: g.s.color, label: g.s.label, value: formatTokens(g.v) }))
        : undefined,
      text: rest ? r.full : undefined,
    };
  }
  const slot = $derived(CHART_W / Math.max(1, series.length));
  /** Account of the hovered segment or legend entry; the others dim. */
  let hot = $state<string | null>(null);
</script>

<svg
  onpointerover={seriesOn((id) => (hot = id))}
  onpointerleave={() => (hot = null)}
  width={CHART_W}
  height={CHART_H}
  viewBox="0 0 {CHART_W} {CHART_H}"
  role="img"
  aria-label="Tokens per model"
>
  {#if stacked}
    {#each series as s, i (s.id)}
      <g
        class={["legend-item", { dim: hot && hot !== s.id }]}
        data-series={s.id}
        {@attach tip(() => (s.label === s.short ? null : { text: s.label }), { mark: true })}
        transform="translate({i * slot} 5)"
      >
        <rect x="0" y="-3" width="7" height="7" rx="1.5" fill={s.color} />
        <text class="legend" x="10" y="0" dominant-baseline="middle">{ellipsize(s.short, slot - 14)}</text>
      </g>
    {/each}
  {/if}
  {#each rows as r, i (r.full)}
    {const y = $derived(top + i * rowH)}
    {const name = $derived(ellipsize(r.name, nameW, FONT_PX))}
    <g class="row" {@attach tip(() => rowTip(r, name), { mark: true })}>
      <rect class="hit" x="0" {y} width={CHART_W} height={rowH} />
      <text class="name" x={nameW} y={y + rowH / 2} text-anchor="end" dominant-baseline="middle">{name}</text>
      <rect class="track" x={barX} y={y + rowH / 2 - 4} width={barW} height="8" rx="2" />
      {#if stacked}
        {#each segments(r) as g (g.s.id)}
          <rect
            class={["seg", { dim: hot && hot !== g.s.id }]}
            data-series={g.s.id}
            x={g.x}
            y={y + rowH / 2 - 4}
            width={Math.max(1, g.w)}
            height="8"
            fill={g.s.color}
          />
        {/each}
      {:else}
        <rect class="bar" x={barX} y={y + rowH / 2 - 4} width={Math.max(2, (r.tokens / max) * barW)} height="8" rx="2" />
      {/if}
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
  .legend {
    font-size: 9px;
    fill: var(--muted);
  }
  .legend-item {
    cursor: default;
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
  .row:hover .bar {
    fill: var(--text);
  }
  .row:hover .name {
    fill: var(--text);
  }
  .dim {
    opacity: 0.3;
    transition: opacity 0.12s linear;
  }
</style>
