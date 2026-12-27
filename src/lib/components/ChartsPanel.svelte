<script lang="ts" module>
  /** Chart last shown; kept while the app runs (not saved). */
  let lastIndex = 0;
</script>

<script lang="ts">
  // Charts panel under the accounts: one chart at a time, picked from a row
  // of pills (hover, focus, click or arrow keys). Data comes from the usage
  // history (`get_charts`), reloaded after a poll at most once a minute.
  import { onMount, untrack } from "svelte";
  import { getCharts, type Charts } from "#lib/api.ts";
  import { CALENDAR_COLS, CHART_H, formatDay, formatTokens } from "#lib/chart.ts";
  import TokenBars from "#lib/components/charts/TokenBars.svelte";
  import CalendarGrid from "#lib/components/charts/CalendarGrid.svelte";
  import HourHeatmap from "#lib/components/charts/HourHeatmap.svelte";
  import PeakTrend from "#lib/components/charts/PeakTrend.svelte";
  import ActivityCombo from "#lib/components/charts/ActivityCombo.svelte";
  import ProjectBars from "#lib/components/charts/ProjectBars.svelte";
  import PerPercentLine from "#lib/components/charts/PerPercentLine.svelte";
  import CacheShare from "#lib/components/charts/CacheShare.svelte";

  interface Props {
    /** Shown accounts, in widget order (labels and line colours). */
    accounts: { id: string; label: string }[];
    /** Changes after each poll pass; triggers a reload. */
    polledAt: string | null;
  }
  let { accounts, polledAt }: Props = $props();

  const RELOAD_MS = 60_000;

  type Needs = "sessions" | "usage";
  const CHARTS: { id: string; title: string; needs: Needs }[] = [
    { id: "daily", title: "Tokens per day", needs: "sessions" },
    { id: "calendar", title: "Daily activity", needs: "sessions" },
    { id: "heatmap", title: "Busiest hours", needs: "sessions" },
    { id: "peaks", title: "Weekly limit peaks", needs: "usage" },
    { id: "activity", title: "Working and waiting", needs: "sessions" },
    { id: "projects", title: "Top projects", needs: "sessions" },
    { id: "perPercent", title: "Tokens per 1% of session", needs: "sessions" },
    { id: "cache", title: "Cache misses", needs: "sessions" },
  ];

  let charts = $state<Charts | null>(null);
  let index = $state(Math.min(lastIndex, CHARTS.length - 1));
  let tabs: HTMLButtonElement[] = $state([]);
  let loadedAt = 0;

  function load() {
    loadedAt = Date.now();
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

  function pick(i: number) {
    index = i;
    lastIndex = i;
  }

  function key(e: KeyboardEvent) {
    const move = { ArrowRight: 1, ArrowLeft: -1, Home: -index, End: CHARTS.length - 1 - index }[e.key];
    if (move === undefined) return;
    e.preventDefault();
    const next = (index + move + CHARTS.length) % CHARTS.length;
    pick(next);
    tabs[next]?.focus();
  }

  const chart = $derived(CHARTS[index]);
  /** The calendar's latest weeks that fit the width (it starts on a Monday). */
  const calendar = $derived.by(() => {
    const days = charts?.calendar ?? [];
    return days.slice(Math.max(0, Math.ceil(days.length / 7) - CALENDAR_COLS) * 7);
  });
  const sum = (xs: { tokens: number }[]) => xs.reduce((n, d) => n + d.tokens, 0);
  /** Right side of the chart's title row. */
  const subtitle = $derived.by(() => {
    if (!charts) return "";
    switch (chart.id) {
      case "daily":
        return `30 days · ${formatTokens(sum(charts.daily))}`;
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
      case "perPercent":
        return "estimate · 30 days";
      case "cache": {
        // Latest day with any input (not `findLast`: older WebKitGTK lacks it).
        const last = [...charts.cache].reverse().find((d) => d.read + d.write + d.input > 0);
        if (!last) return "";
        const when = last === charts.cache[charts.cache.length - 1] ? "today" : formatDay(last.day);
        return `${Math.round((last.read / (last.read + last.write + last.input)) * 100)}% hits ${when}`;
      }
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
      case "perPercent":
        return charts.perPercent.some((p) => accounts.some((a) => a.id === p.account));
      case "cache":
        return charts.cache.some((d) => d.write + d.input > 0);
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
    if (chart.id === "perPercent" && !charts.tracking.usage)
      return "Turn on Track usage in Settings › History to collect this.";
    if (chart.id === "peaks") return "Not enough history yet: shows once a weekly limit has reset.";
    return "No data yet.";
  });
</script>

<section class="charts" aria-label="Charts">
  <header>
    <span class="title">{chart.title}</span>
    <span class="sub">{subtitle}</span>
  </header>
  <div class="plot" id="chart-plot" role="tabpanel" aria-labelledby="chart-tab-{chart.id}" style:height="{CHART_H}px">
    {#if empty || !charts}
      <p class="empty">{empty}</p>
    {:else if chart.id === "daily"}
      <TokenBars days={charts.daily} />
    {:else if chart.id === "calendar"}
      <CalendarGrid days={calendar} />
    {:else if chart.id === "heatmap"}
      <HourHeatmap cells={charts.heatmap} />
    {:else if chart.id === "peaks"}
      <PeakTrend peaks={charts.weekPeaks} {accounts} />
    {:else if chart.id === "activity"}
      <ActivityCombo days={charts.activity} />
    {:else if chart.id === "projects"}
      <ProjectBars projects={charts.projects} />
    {:else if chart.id === "perPercent"}
      <PerPercentLine points={charts.perPercent} days={charts.daily.map((d) => d.day)} {accounts} />
    {:else if chart.id === "cache"}
      <CacheShare days={charts.cache} />
    {/if}
  </div>
  <div class="pills" role="tablist" aria-label="Charts">
    {#each CHARTS as c, i (c.id)}
      <button
        bind:this={tabs[i]}
        role="tab"
        id="chart-tab-{c.id}"
        aria-label={c.title}
        aria-selected={i === index}
        aria-controls="chart-plot"
        tabindex={i === index ? 0 : -1}
        class={{ selected: i === index }}
        onpointerenter={() => pick(i)}
        onfocus={() => pick(i)}
        onclick={() => pick(i)}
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
  .pills button:focus-visible {
    outline: 1px solid var(--ok);
    outline-offset: -1px;
  }
</style>
