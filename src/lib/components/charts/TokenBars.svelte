<script lang="ts">
  // Chart 1: tokens per day as bars, oldest left, with a 0 / half / max axis
  // and a rolling 7-day average line on the total (from the 7th day; no
  // partial averages). With two or more accounts, each bar is stacked by
  // account (widget order, first at the bottom) with a legend on top.
  import type { Charts, DayTokens } from "#lib/api.ts";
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
    seriesOn,
  } from "#lib/chart.ts";
  import { tip, type Tip } from "#lib/tip.svelte.ts";

  interface Props {
    /** Totals, last 30 days, oldest first. */
    days: DayTokens[];
    /** The same days per account (days without tokens left out). */
    perAccount: Charts["dailyAccounts"];
    accounts: { id: string; label: string }[];
  }
  let { days, perAccount, accounts }: Props = $props();

  const BOTTOM = 14;
  const AVG_DAYS = 7;

  /** Accounts with tokens in the period, keeping their widget colour. */
  const series = $derived(
    accounts
      .map((a, i) => ({ ...a, short: shortAccount(a.label), color: SERIES[i % SERIES.length] }))
      .filter((a) => perAccount.some((p) => p.account === a.id)),
  );
  const stacked = $derived(series.length > 1);
  const byDay = $derived.by(() => {
    const m = new Map<string, Map<string, number>>();
    for (const p of perAccount) {
      if (!m.has(p.day)) m.set(p.day, new Map());
      m.get(p.day)!.set(p.account, p.tokens);
    }
    return m;
  });
  /** Each day's segments, bottom first: account, its tokens, and the running
   *  total below it. */
  const segments = $derived(
    days.map((d) => {
      let below = 0;
      return series.flatMap((s) => {
        const v = byDay.get(d.day)?.get(s.id) ?? 0;
        if (v <= 0) return [];
        const seg = { s, v, below };
        below += v;
        return [seg];
      });
    }),
  );

  const TOP = $derived(stacked ? 16 : 4);
  const plotH = $derived(CHART_H - TOP - BOTTOM);
  const max = $derived(niceMax(Math.max(0, ...days.map((d) => d.tokens))));
  const ticks = $derived([0, max / 2, max]);
  const LEFT = $derived(axisWidth(ticks.map(formatTokens)));
  const plotW = $derived(CHART_W - LEFT);
  const barW = $derived(plotW / Math.max(1, days.length));
  const y = (v: number) => TOP + plotH * (1 - v / max);
  /** Mean of the 7 days ending on each day; null before the 7th. */
  const avg = $derived(
    days.map((_, i) =>
      i < AVG_DAYS - 1 ? null : days.slice(i - AVG_DAYS + 1, i + 1).reduce((n, d) => n + d.tokens, 0) / AVG_DAYS,
    ),
  );
  const avgPoints = $derived(
    avg.flatMap((v, i) => (v === null ? [] : [`${LEFT + (i + 0.5) * barW},${y(v)}`])).join(" "),
  );
  /** A day's tooltip: each account (top of the stack first), total, average. */
  function dayTip(i: number): Tip {
    const total = formatTokens(days[i].tokens);
    return {
      heading: formatDay(days[i].day),
      rows: [
        ...(stacked
          ? [
              ...segments[i]
                .map((g) => ({ swatch: "block" as const, color: g.s.color, label: g.s.label, value: formatTokens(g.v) }))
                .reverse(),
              { swatch: "none" as const, label: "Total tokens", value: total },
            ]
          : [{ swatch: "block" as const, color: "var(--ok)", label: "Tokens", value: total }]),
        ...(avg[i] === null
          ? []
          : [{ swatch: "line" as const, color: "var(--text)", label: "7-day average", value: formatTokens(avg[i]!) }]),
      ],
    };
  }
  const slot = $derived((CHART_W - LEFT) / Math.max(1, series.length));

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
  aria-label="Tokens per day"
>
  {#if stacked}
    {#each series as s, i (s.id)}
      <g
        class={["legend-item", { dim: hot && hot !== s.id }]}
        data-series={s.id}
        {@attach tip(() => (s.label === s.short ? null : { text: s.label }), { mark: true })}
        transform="translate({LEFT + i * slot} 6)"
      >
        <rect x="0" y="-3" width="7" height="7" rx="1.5" fill={s.color} />
        <text class="legend" x="10" y="0" dominant-baseline="middle">{ellipsize(s.short, slot - 14)}</text>
      </g>
    {/each}
  {/if}
  {#each ticks as tick (tick)}
    <line class="grid" x1={LEFT} x2={CHART_W} y1={y(tick)} y2={y(tick)} />
    <text class="axis" x={LEFT - 4} y={y(tick)} text-anchor="end" dominant-baseline="middle">{formatTokens(tick)}</text>
  {/each}
  {#each days as d, i (d.day)}
    <g class="day" {@attach tip(() => dayTip(i), { mark: true })}>
      <rect class="hit" x={LEFT + i * barW} y={TOP} width={barW} height={plotH} />
      {#if stacked}
        {#each segments[i] as g (g.s.id)}
          {const top = $derived(y(g.below + g.v))}
          {const bottom = $derived(y(g.below))}
          <rect
            class={["seg", { dim: hot && hot !== g.s.id }]}
            data-series={g.s.id}
            x={LEFT + i * barW + 0.75}
            y={top}
            width={Math.max(1, barW - 1.5)}
            height={Math.max(1, bottom - top)}
            fill={g.s.color}
          />
        {/each}
      {:else if d.tokens > 0}
        {const top = $derived(Math.min(y(d.tokens), TOP + plotH - 1))}
        <rect class="bar" x={LEFT + i * barW + 0.75} y={top} width={Math.max(1, barW - 1.5)} height={TOP + plotH - top} rx="1" />
      {/if}
    </g>
    {#if (days.length - 1 - i) % 7 === 0}
      <text class="axis" x={fitLabel(LEFT + (i + 0.5) * barW, formatDay(d.day))} y={CHART_H - 2} text-anchor="middle">{formatDay(d.day)}</text>
    {/if}
  {/each}
  <!-- Above the bars; not a hover target. -->
  <polyline class="avg" points={avgPoints} fill="none" />
</svg>

<style>
  .avg {
    stroke: var(--text);
    stroke-opacity: 0.6;
    stroke-width: 1.25;
    stroke-linejoin: round;
    pointer-events: none;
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
  .legend-item {
    cursor: default;
  }
  .hit {
    fill: transparent;
  }
  .bar {
    fill: var(--ok);
  }
  .day:hover .bar {
    fill: var(--text);
  }
  .seg {
    transition: opacity 0.12s linear;
  }
  .day:hover .seg {
    opacity: 0.75;
  }
  .day:hover .seg:hover {
    opacity: 1;
  }
  .dim,
  .day:hover .seg.dim {
    opacity: 0.3;
    transition: opacity 0.12s linear;
  }
</style>
