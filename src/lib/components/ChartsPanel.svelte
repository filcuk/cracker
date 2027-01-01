<script lang="ts" module>
  /** Chart last shown; kept while the app runs (not saved). */
  let lastIndex = 0;
</script>

<script lang="ts">
  // Charts panel under the accounts: one chart at a time, picked from a row
  // of pills (hover, focus or arrow keys). Clicking a pill locks its chart
  // (saved): hovering others still previews them, and leaving the pills goes
  // back to it. Data comes from the usage history (`get_charts`), reloaded
  // after a poll at most once a minute.
  import { onMount, untrack } from "svelte";
  import { getCharts, setChartLock, type Charts } from "#lib/api.ts";
  import { CALENDAR_COLS, CHART_H, SERIES, formatDay, formatTokens, shortAccount, shortModel } from "#lib/chart.ts";
  import type { PerPercentChange } from "#lib/api.ts";
  import TokenBars from "#lib/components/charts/TokenBars.svelte";
  import CalendarGrid from "#lib/components/charts/CalendarGrid.svelte";
  import HourHeatmap from "#lib/components/charts/HourHeatmap.svelte";
  import PeakTrend from "#lib/components/charts/PeakTrend.svelte";
  import ActivityCombo from "#lib/components/charts/ActivityCombo.svelte";
  import ProjectBars from "#lib/components/charts/ProjectBars.svelte";
  import ModelBars from "#lib/components/charts/ModelBars.svelte";
  import PerPercentLine from "#lib/components/charts/PerPercentLine.svelte";

  interface Props {
    /** Shown accounts, in widget order (labels and line colours). */
    accounts: { id: string; label: string }[];
    /** Changes after each poll pass; triggers a reload. */
    polledAt: string | null;
    /** Locked chart id from the settings (null: follows hover). */
    locked: string | null;
  }
  let { accounts, polledAt, locked }: Props = $props();

  const RELOAD_MS = 60_000;

  type Needs = "sessions" | "usage";
  const CHARTS: { id: string; title: string; needs: Needs }[] = [
    { id: "daily", title: "Tokens per day", needs: "sessions" },
    { id: "calendar", title: "Daily activity", needs: "sessions" },
    { id: "heatmap", title: "Busiest hours", needs: "sessions" },
    { id: "peaks", title: "Weekly limit peaks", needs: "usage" },
    { id: "activity", title: "Working and waiting", needs: "sessions" },
    { id: "projects", title: "Top projects", needs: "sessions" },
    { id: "models", title: "Tokens by model", needs: "sessions" },
    { id: "perPercent", title: "Tokens/1% by account", needs: "sessions" },
    { id: "perPercentModels", title: "Tokens/1% by model", needs: "sessions" },
  ];

  let charts = $state<Charts | null>(null);
  let index = $state(Math.min(lastIndex, CHARTS.length - 1));
  let tabs: HTMLButtonElement[] = $state([]);
  let loadedAt = 0;
  /** When the data was loaded (the heatmap's current-hour outline). */
  let loadedNow = $state(new Date());

  function load() {
    loadedAt = Date.now();
    loadedNow = new Date(loadedAt);
    getCharts()
      .then((c) => (charts = c))
      .catch((e) => console.warn("chart data failed:", e));
  }

  onMount(load);
  $effect(() => {
    void polledAt;
    untrack(() => {
      if (loadedAt && Date.now() - loadedAt >= RELOAD_MS) load();
    });
  });

  /** Set at once on click (the saved setting follows); an unknown id (e.g.
   *  a removed chart) counts as unlocked. */
  let lockId = $state<string | null>(untrack(() => locked));
  $effect(() => {
    lockId = locked;
  });
  const lockIndex = $derived(CHARTS.findIndex((c) => c.id === lockId));
  // Show the locked chart whenever the lock is set or moves.
  $effect(() => {
    if (lockIndex >= 0) untrack(() => (index = lockIndex));
  });

  /** Show a chart (hover, focus, keys); remembered only while unlocked. */
  function pick(i: number) {
    index = i;
    if (lockIndex < 0) lastIndex = i;
  }

  /** Lock `i`, or unlock it if it's the locked one. */
  function lock(i: number | null) {
    lockId = i === null ? null : CHARTS[i].id;
    if (i !== null) pick(i);
    setChartLock(lockId).catch((e) => console.warn("saving the chart lock failed:", e));
  }

  /** Back to the locked chart after a preview. */
  function release() {
    if (lockIndex >= 0) index = lockIndex;
  }

  function key(e: KeyboardEvent) {
    const move = { ArrowRight: 1, ArrowLeft: -1, Home: -index, End: CHARTS.length - 1 - index }[e.key];
    if (move === undefined) return;
    e.preventDefault();
    const next = (index + move + CHARTS.length) % CHARTS.length;
    if (lockIndex >= 0) lock(next);
    else pick(next);
    tabs[next]?.focus();
  }

  const chart = $derived(CHARTS[index]);
  /** Text of the mark under the pointer, shown instead of the subtitle. */
  let hovered = $state<string | null>(null);
  const onhover = (text: string | null) => (hovered = text);
  $effect(() => {
    void index;
    hovered = null;
  });
  /** The calendar's latest weeks that fit the width (it starts on a Monday). */
  const calendar = $derived.by(() => {
    const days = charts?.calendar ?? [];
    return days.slice(Math.max(0, Math.ceil(days.length / 7) - CALENDAR_COLS) * 7);
  });
  const sum = (xs: { tokens: number }[]) => xs.reduce((n, d) => n + d.tokens, 0);
  /** Lines of the per-1% charts: accounts in widget order, models biggest
   *  first (then any only seen in the estimate). */
  const accountLines = $derived(
    accounts.map((a, i) => ({ key: a.id, name: shortAccount(a.label), full: a.label, color: SERIES[i % SERIES.length] })),
  );
  const modelLines = $derived.by(() => {
    const ids = [...new Set([...(charts?.models ?? []).map((m) => m.model), ...(charts?.perPercentModels ?? []).map((p) => p.key)])];
    return ids.map((m, i) => ({ key: m, name: shortModel(m), full: m, color: SERIES[i % SERIES.length] }));
  });
  /** Per-1% subtitle: an estimate, and the latest change on a shown line in
   *  place of "30 days" (so the row still fits). Indexing, not `at(-1)`:
   *  older WebKitGTK lacks it. */
  function changeNote(changes: PerPercentChange[], lines: { key: string }[]): string {
    const shown = changes.filter((c) => lines.some((l) => l.key === c.key));
    const last = shown[shown.length - 1];
    if (!last) return "estimate · 30 days";
    return `estimate · ${last.factor >= 1 ? "▲" : "▼"}${last.factor.toFixed(1)}× ${formatDay(last.day)}`;
  }
  /** Right side of the chart's title row. */
  const subtitle = $derived.by(() => {
    if (!charts) return "";
    switch (chart.id) {
      case "daily":
        return `30 days · ${formatTokens(sum(charts.daily))} · line: 7d avg`;
      case "calendar":
        return `${calendar.length} days · ${formatTokens(sum(calendar))}`;
      case "heatmap":
        return "local time · 60 days";
      case "peaks":
        return "highest % each week";
      case "activity":
        return "14 days";
      case "projects":
        return `30 days · ${formatTokens(sum(charts.projects))}`;
      case "models":
        return `30 days · ${formatTokens(sum(charts.models))}`;
      case "perPercent":
        return changeNote(charts.changes, accountLines);
      case "perPercentModels":
        return changeNote(charts.modelChanges, modelLines);
      default:
        return "";
    }
  });
  const hasData = $derived.by(() => {
    if (!charts) return false;
    switch (chart.id) {
      case "daily":
        return charts.daily.some((d) => d.tokens > 0);
      case "calendar":
        return calendar.some((d) => d.tokens > 0);
      case "heatmap":
        return charts.heatmap.some((r) => r.some((v) => v > 0));
      case "peaks":
        // A trend needs two weeks for at least one account.
        return accounts.some((a) => charts!.weekPeaks.filter((p) => p.account === a.id).length > 1);
      case "activity":
        return charts.activity.some((d) => d.activeSecs > 0 || d.waitingSecs > 0);
      case "projects":
        return charts.projects.length > 0;
      case "models":
        return charts.models.length > 0;
      case "perPercent":
        return charts.perPercent.some((p) => accountLines.some((l) => l.key === p.key));
      case "perPercentModels":
        return charts.perPercentModels.length > 0;
      default:
        return false;
    }
  });
  /** Why there's no chart, if there isn't one. */
  const empty = $derived.by(() => {
    if (!charts) return "Loading…";
    if (hasData) return null;
    if (!charts.tracking[chart.needs])
      return `Turn on Track ${chart.needs} in Settings › History to collect this.`;
    // Needs both: tokens from transcripts and the session % from refreshes.
    if (chart.id.startsWith("perPercent") && !charts.tracking.usage)
      return "Turn on Track usage in Settings › History to collect this.";
    if (chart.id === "peaks") return "Not enough history yet: shows once a weekly limit has reset.";
    return "No data yet.";
  });
</script>

<section class="charts" aria-label="Charts">
  <header>
    {#if hovered}
      <!-- The hovered mark's text takes the whole row. -->
      <span class="readout">{hovered}</span>
    {:else}
      <span class="title">{chart.title}</span>
      <span class="sub">{subtitle}</span>
    {/if}
  </header>
  <div class="plot" id="chart-plot" role="tabpanel" aria-labelledby="chart-tab-{chart.id}" style:height="{CHART_H}px">
    {#if empty || !charts}
      <p class="empty">{empty}</p>
    {:else if chart.id === "daily"}
      <TokenBars {onhover} days={charts.daily} perAccount={charts.dailyAccounts} {accounts} />
    {:else if chart.id === "calendar"}
      <CalendarGrid {onhover} days={calendar} />
    {:else if chart.id === "heatmap"}
      <HourHeatmap {onhover} cells={charts.heatmap} now={loadedNow} />
    {:else if chart.id === "peaks"}
      <PeakTrend {onhover} peaks={charts.weekPeaks} {accounts} />
    {:else if chart.id === "activity"}
      <ActivityCombo {onhover} days={charts.activity} />
    {:else if chart.id === "projects"}
      <ProjectBars {onhover} projects={charts.projects} />
    {:else if chart.id === "models"}
      <ModelBars {onhover} models={charts.models} {accounts} />
    {:else if chart.id === "perPercent"}
      <PerPercentLine {onhover} points={charts.perPercent} changes={charts.changes} days={charts.daily.map((d) => d.day)} lines={accountLines} />
    {:else if chart.id === "perPercentModels"}
      <PerPercentLine
        {onhover}
        points={charts.perPercentModels}
        changes={charts.modelChanges}
        days={charts.daily.map((d) => d.day)}
        lines={modelLines}
      />
    {/if}
  </div>
  <div
    class="pills"
    role="tablist"
    aria-label="Charts"
    tabindex="-1"
    onpointerleave={release}
    onfocusout={(e) => {
      if (!(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node | null)) release();
    }}
  >
    {#each CHARTS as c, i (c.id)}
      <button
        bind:this={tabs[i]}
        role="tab"
        id="chart-tab-{c.id}"
        aria-label={i === lockIndex ? `${c.title} (locked)` : c.title}
        title={i === lockIndex ? "Locked: click to unlock" : "Click to keep this chart"}
        aria-selected={i === index}
        aria-controls="chart-plot"
        tabindex={i === index ? 0 : -1}
        class={{ selected: i === index, locked: i === lockIndex }}
        onpointerenter={() => pick(i)}
        onfocus={() => pick(i)}
        onclick={() => lock(i === lockIndex ? null : i)}
        onkeydown={key}
      >
        <span></span>
      </button>
    {/each}
  </div>
</section>

<style>
  .charts {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px 4px;
    border-radius: 10px;
    background: var(--card);
  }
  header {
    display: flex;
    align-items: baseline;
    gap: 8px;
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
  }
  .title {
    flex: 1;
    color: var(--text);
    font-weight: 600;
  }
  .sub {
    font-variant-numeric: tabular-nums;
  }
  .readout {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text);
    font-variant-numeric: tabular-nums;
  }
  .plot {
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .plot :global(svg) {
    display: block;
    overflow: visible;
  }
  .empty {
    margin: 0;
    padding: 0 12px;
    font-size: 11px;
    text-align: center;
    color: var(--muted);
  }
  .pills {
    display: flex;
    justify-content: center;
  }
  /* Tall hit area around a thin pill, so hovering along the row is easy. */
  .pills button {
    display: inline-flex;
    align-items: center;
    padding: 5px 3px;
    border: none;
    border-radius: 4px;
    background: transparent;
    cursor: pointer;
  }
  .pills span {
    display: block;
    width: 18px;
    height: 4px;
    border-radius: 2px;
    background: var(--track);
    transition: background 0.12s linear;
  }
  .pills button:hover span {
    background: var(--muted);
  }
  .pills button.selected span {
    background: var(--ok);
  }
  /* Locked: a ring around the pill, with a gap in the card colour. */
  .pills button.locked span {
    box-shadow:
      0 0 0 1px var(--card),
      0 0 0 2px var(--ok);
  }
  .pills button:focus-visible {
    outline: 1px solid var(--ok);
    outline-offset: -1px;
  }
</style>
