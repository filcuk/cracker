<script lang="ts">
  // The widget: one stacked card per account, or in mini mode one line of
  // session rings. The window is frameless, dragged from anywhere but the
  // buttons, and resized to fit its content.
  import { onMount, tick, untrack } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import { getVersion } from "@tauri-apps/api/app";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import {
    fitWidget,
    getAlwaysOnTop,
    getMiniMode,
    getSettings,
    getSnapshot,
    getUpdate,
    onUpdateAvailable,
    type Update,
    onAlwaysOnTopChanged,
    onAutoMiniPending,
    onMiniModeChanged,
    onPlaySound,
    onSettingsChanged,
    onUsageUpdated,
    openSettings,
    quitApp,
    refreshNow,
    setKeepOnTop,
    type OnTop,
    setAutoMode,
    setHovered,
    type AutoMiniPending,
    type AutoMode,
    setMiniMode,
    setPollInterval,
    setShowCharts,
    type SessionCounts,
    type Settings,
    type Snapshot,
  } from "#lib/api.ts";
  import { playSound } from "#lib/sound.ts";
  // Deep imports: the package index pulls every icon into the build.
  import ChartColumn from "@lucide/svelte/icons/chart-column";
  import Maximize2 from "@lucide/svelte/icons/maximize-2";
  import Minimize2 from "@lucide/svelte/icons/minimize-2";
  import Pin from "@lucide/svelte/icons/pin";
  import RefreshCw from "@lucide/svelte/icons/refresh-cw";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import X from "@lucide/svelte/icons/x";
  import HoverMenu from "#lib/components/HoverMenu.svelte";
  import { INTERVALS } from "#lib/options.ts";
  import { formatCountdown, liveFor, time } from "#lib/format.ts";
  import CountdownRing from "#lib/components/CountdownRing.svelte";
  import {
    type Cycle,
    effectiveEnd,
    endedByClaude,
    type FetchWait,
    gaps as cycleGaps,
    newCycle,
    update as updateCycle,
  } from "#lib/fetchCycle.ts";
  import AccountCard from "#lib/components/AccountCard.svelte";
  import ChartsPanel from "#lib/components/ChartsPanel.svelte";
  import SessionRing from "#lib/components/SessionRing.svelte";
  import Tooltip from "#lib/components/Tooltip.svelte";
  import { tip } from "#lib/tip.svelte.ts";
  // Simplified logo (flat colours) for small sizes like the header.
  import logo from "../../assets/icon-small.svg";

  const appWindow = getCurrentWindow();
  /** Each half of the full/mini switch (keep in sync with the CSS). */
  const SWITCH_MS = 80;

  let snapshot = $state<Snapshot | null>(null);
  /** On top right now (Rust applies the mode). */
  let onTop = $state(false);
  let keepOnTop = $state<OnTop>("always");
  /** What a click on the pin turns back on (the last mode that wasn't off). */
  let lastOnTop = $state<Exclude<OnTop, "off">>("always");
  /** Mode on screen; lags the requested mode during the switch animation. */
  let mini = $state(false);
  /** The view is faded out mid-switch (see `showMode`). */
  let switching = $state(false);
  let switchTimer: ReturnType<typeof setTimeout> | undefined;
  let transparent = $state(false);
  let showCharts = $state(false);
  let chartLock = $state<string | null>(null);
  let autoMode = $state<AutoMode>("off");
  let autoRefresh = $state(true);
  let pollIntervalSecs = $state(0);
  /** Older figures get an "updated … ago" note and fade, even without an error. */
  const liveForMs = $derived(liveFor(autoRefresh, pollIntervalSecs));
  /** Collapse idle accounts this long after they stop working. */
  let collapseDelaySecs = $state(0);
  let version = $state("");
  /** Auto-minimise countdown; `id` restarts the ring animation. */
  let pending = $state<(AutoMiniPending & { id: number }) | null>(null);
  let now = $state(new Date());
  let refreshing = $state(false);
  /** A newer release (badge on the Settings button). */
  let update = $state<Update | null>(null);
  // Each account's next automatic fetch. Keyed by the JSON so it only changes
  // when the schedule does, not on every session-count update.
  const waitsKey = $derived(JSON.stringify(snapshot?.nextFetches ?? []));
  const waits = $derived<FetchWait[]>(
    (JSON.parse(waitsKey) as Snapshot["nextFetches"]).map((w) => ({
      from: Date.parse(w.from),
      at: Date.parse(w.at),
      fromClaude: w.fromClaude,
    })),
  );
  const nextAt = $derived(waits.length > 0 ? Math.min(...waits.map((w) => w.at)) : null);
  // Refresh button colour from the last fetches: red if any failed, amber if
  // any was rate limited (and none failed), otherwise normal.
  const fetchTone = $derived.by(() => {
    const errors = (snapshot?.accounts ?? []).filter((a) => a.status === "error");
    if (errors.some((a) => !a.rateLimited)) return "crit";
    if (errors.length > 0) return "warn";
    return null;
  });
  const refreshTitle = $derived(
    fetchTone === "crit"
      ? "Refresh now (the last fetch failed)"
      : fetchTone === "warn"
        ? "Refresh now (the last fetch was rate limited)"
        : "Refresh now",
  );
  // The refresh menu's note: the next automatic refresh. Timed from when the
  // pointer enters ↻ (menu opening).
  let refreshHoverAt = $state(Date.now());
  const refreshNote = $derived.by(() => {
    if (!autoRefresh) return "Off: click to refresh";
    if (nextAt === null) return "";
    const left = nextAt - refreshHoverAt;
    return left > 0 ? `Next in ${formatCountdown(left)} (${time(new Date(nextAt))})` : "Next due now";
  });
  // The refresh ring: one cycle up to the last account's next fetch, with a
  // gap where each other account is fetched (see `fetchCycle.ts`).
  /** How long the ring takes to fill up when Claude Code ends a cycle early. */
  const FINISH_MS = 400;
  /** Slack for "due now": the fetch's new schedule arrives a moment later. */
  const DUE_SLACK_MS = 1000;
  let cycle = $state<Cycle | null>(null);
  let cycleId = $state(0);
  let finishing = $state<{ key: string; durationMs: number; elapsedMs: number } | null>(null);
  /** The cycle has ended; the next starts once the due fetches are rescheduled. */
  let awaitingNext = false;
  let endTimer: ReturnType<typeof setTimeout> | undefined;
  let finishTimer: ReturnType<typeof setTimeout> | undefined;

  function startCycle(start?: number) {
    clearTimeout(endTimer);
    awaitingNext = false;
    cycle = newCycle(waits, start);
    cycleId++;
    if (!cycle) return;
    const now = Date.now();
    endTimer = setTimeout(cycleEnded, Math.max(0, effectiveEnd(cycle, waits, now) - now));
  }
  /** The fill reached the end, or the last account still due in this cycle. */
  function cycleEnded() {
    if (!cycle) return;
    const now = Date.now();
    if (now < cycle.end - DUE_SLACK_MS) finish(now);
    else nextCycle();
  }
  /** Fill the rest of the ring quickly, then start the next cycle. */
  function finish(now: number) {
    if (!cycle) return;
    clearTimeout(endTimer);
    const key = `finish-${cycleId}`;
    finishing = { key, durationMs: cycle.end - cycle.start, elapsedMs: now - cycle.start };
    // In case `animationend` never fires (e.g. the window is hidden).
    finishTimer = setTimeout(() => {
      if (finishing?.key === key) finished();
    }, FINISH_MS + 300);
  }
  function finished() {
    clearTimeout(finishTimer);
    finishing = null;
    nextCycle();
  }
  /** Start from empty, unless a fetch is due right now: then wait (the ring
   *  stays full) for its new schedule. */
  function nextCycle() {
    if (waits.some((w) => w.at <= Date.now() + DUE_SLACK_MS)) awaitingNext = true;
    else startCycle(Date.now());
  }
  $effect(() => {
    const w = waits;
    untrack(() => {
      const now = Date.now();
      if (w.length === 0) {
        clearTimeout(endTimer);
        clearTimeout(finishTimer);
        cycle = null;
        finishing = null;
        awaitingNext = false;
        return;
      }
      if (!cycle) return startCycle();
      if (finishing) return;
      if (awaitingNext) {
        if (w.every((x) => x.at > now + DUE_SLACK_MS)) startCycle(now);
        return;
      }
      const end = effectiveEnd(cycle, w, now);
      if (end <= now) {
        // Nothing of this cycle is still due: it ran out (the end account
        // was just fetched), Claude Code ended it early, or *Refresh now* /
        // a settings change rescheduled everything.
        if (cycle.end <= now + DUE_SLACK_MS) startCycle(now);
        else if (endedByClaude(cycle, w)) finish(now);
        else startCycle();
        return;
      }
      cycle = updateCycle(cycle, w, now);
      clearTimeout(endTimer);
      endTimer = setTimeout(cycleEnded, end - now);
    });
  });
  $effect(() => () => {
    clearTimeout(endTimer);
    clearTimeout(finishTimer);
  });
  let root = $state<HTMLElement>()!;
  /** Transparent box around `main` that the window is sized to; taller than
   *  `main` only while a header menu or tooltip needs the room. */
  let frame: HTMLElement;
  /** Height the frame needs while a header menu is open (0: none open). */
  let menuRoom = $state(0);
  /** The same for an open tooltip. */
  let tipRoom = $state(0);
  const room = $derived(Math.max(menuRoom, tipRoom));

  onMount(() => {
    getSnapshot().then((s) => (snapshot = s));
    getAlwaysOnTop().then((v) => (onTop = v));
    getMiniMode().then((v) => showMode(v, false));
    getSettings().then(applySettings);
    getVersion().then((v) => (version = v));
    getUpdate().then((u) => (update = u));
    const unlisten = [
      onUsageUpdated((s) => {
        // A poll pass sets `polledAt`; session-count updates in between
        // don't, and mustn't stop the spinner while a fetch still runs.
        if (s.polledAt !== snapshot?.polledAt) refreshing = false;
        snapshot = s;
      }),
      onAlwaysOnTopChanged((v) => (onTop = v)),
      onMiniModeChanged((v) => showMode(v)),
      onAutoMiniPending((p) => (pending = p && { ...p, id: Date.now() })),
      onSettingsChanged(applySettings),
      onUpdateAvailable((u) => (update = u)),
      onPlaySound((s) => playSound(s).catch((e) => console.warn("alert sound failed:", e))),
    ];

    const clock = setInterval(() => (now = new Date()), 30_000);

    // Fit the window to the content (fixed width normally, both in mini mode).
    // Both boxes: the anchor follows `main`, which can change while the
    // frame doesn't (menu open).
    const fit = new ResizeObserver(() => fitWindow().catch(() => {}));
    fit.observe(frame);
    fit.observe(root);

    return () => {
      clearInterval(clock);
      clearTimeout(switchTimer);
      fit.disconnect();
      hover(false);
      unlisten.forEach((p) => p.then((f) => f()));
    };
  });

  function applySettings(s: Settings) {
    transparent = s.transparent;
    showCharts = s.showCharts;
    chartLock = s.chartLock;
    keepOnTop = s.keepOnTop;
    if (s.keepOnTop !== "off") lastOnTop = s.keepOnTop;
    autoRefresh = s.autoRefresh;
    pollIntervalSecs = s.pollIntervalSecs;
    autoMode = s.autoMode;
    collapseDelaySecs = s.collapseIdleDelaySecs;
  }

  /** Resize the window to the frame and keep the anchor from Settings in
   *  place (Rust pins the size so the user can't resize it; see DESIGN.md). */
  function fitWindow() {
    const box = frame.getBoundingClientRect();
    const content = root.getBoundingClientRect();
    if (!box.width || !box.height) return Promise.resolve();
    // Chained, so overlapping fits run in order.
    const run = fitQueue.then(() =>
      fitWidget({
        width: box.width,
        height: box.height,
        contentWidth: content.width,
        contentHeight: content.height,
      }),
    );
    fitQueue = run.catch(() => {});
    return run;
  }
  let fitQueue: Promise<void> = Promise.resolve();

  /** Bumped per switch, so an older switch's async steps don't finish a newer one. */
  let switchId = 0;

  /** Switch full/mini: fade the view out, swap it (the window resizes while
   *  it's invisible), fade the new one in. Skipped for reduced motion. */
  function showMode(target: boolean, animate = true) {
    clearTimeout(switchTimer);
    const id = ++switchId;
    if (!animate || matchMedia("(prefers-reduced-motion: reduce)").matches) {
      mini = target;
      switching = false;
      return;
    }
    if (target === mini && !switching) return;
    switching = true;
    switchTimer = setTimeout(async () => {
      mini = target;
      // Resize the window to the new view and wait for it before fading in,
      // so the window doesn't repaint mid-fade.
      await tick();
      await fitWindow().catch(() => {});
      // The window shrank or grew under the pointer, which may not send
      // mouseenter/mouseleave.
      hover(root.matches(":hover"));
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (id === switchId) switching = false;
        }),
      );
    }, SWITCH_MS);
  }

  // Pointer over the widget: Rust pauses the auto-minimise countdown. Only
  // changes are sent; `mousemove` also counts, in case an enter was missed.
  let hovered = false;
  function hover(on: boolean) {
    if (on === hovered) return;
    hovered = on;
    setHovered(on);
  }

  // Drag the window once the mouse moves a few px with the button held, so a
  // plain click still reaches the cards (expanding collapsed accounts).
  const DRAG_THRESHOLD = 4;
  let pressAt: { x: number; y: number } | null = null;

  function press(e: MouseEvent) {
    if (e.button !== 0 || (e.target as HTMLElement).closest("button")) return;
    pressAt = { x: e.screenX, y: e.screenY };
  }

  function move(e: MouseEvent) {
    hover(true);
    if (!pressAt) return;
    if (!(e.buttons & 1)) {
      pressAt = null; // released outside the window
      return;
    }
    if (Math.hypot(e.screenX - pressAt.x, e.screenY - pressAt.y) >= DRAG_THRESHOLD) {
      pressAt = null;
      appWindow.startDragging();
    }
  }

  // Accounts the user collapsed (true) or expanded (false) by clicking, over
  // what auto-minimise would show. With auto-minimise on, cleared for an
  // account when it starts or stops working (or waiting for the user); all cleared when the level changes.
  const manual = new SvelteMap<string, boolean>();
  $effect(() => {
    void autoMode;
    untrack(() => manual.clear());
  });
  // Accounts that just stopped working or waiting and stay expanded until the collapse
  // delay runs out (one timer each).
  const settling = new SvelteSet<string>();
  const settleTimers = new Map<string, ReturnType<typeof setTimeout>>();
  const wasWorking = new Map<string, boolean>();
  $effect(() => {
    const accounts = snapshot?.accounts ?? [];
    untrack(() => {
      for (const a of accounts) {
        const working = a.sessions.active + a.sessions.waiting > 0;
        const before = wasWorking.get(a.id);
        if (before !== undefined && before !== working) {
          if (autoMode !== "off") manual.delete(a.id);
          clearTimeout(settleTimers.get(a.id));
          settling.delete(a.id);
          if (!working && collapseDelaySecs) {
            settling.add(a.id);
            settleTimers.set(
              a.id,
              setTimeout(() => settling.delete(a.id), collapseDelaySecs * 1000),
            );
          }
        }
        wasWorking.set(a.id, working);
      }
      // Forget accounts that are gone (hidden or removed).
      const ids = new Set(accounts.map((a) => a.id));
      for (const id of [...wasWorking.keys()].filter((id) => !ids.has(id))) {
        wasWorking.delete(id);
        clearTimeout(settleTimers.get(id));
        settleTimers.delete(id);
        settling.delete(id);
        manual.delete(id);
      }
    });
  });
  $effect(() => () => settleTimers.forEach(clearTimeout));

  /** Whether auto-minimise shows an account as one line: not off, and idle
   *  for longer than the collapse delay. */
  function autoCompact(a: { id: string; sessions: SessionCounts }) {
    return autoMode !== "off" && a.sessions.active + a.sessions.waiting === 0 && !settling.has(a.id);
  }

  /** Show an account as one line: as clicked, else as auto-minimise has it. */
  function isCompact(a: { id: string; sessions: SessionCounts }) {
    return manual.get(a.id) ?? autoCompact(a);
  }

  /** Click on a card: flip it; back to automatic when that matches auto-minimise. */
  function toggleCompact(a: { id: string; sessions: SessionCounts }) {
    const compact = !isCompact(a);
    if (compact === autoCompact(a)) manual.delete(a.id);
    else manual.set(a.id, compact);
  }

  function refresh() {
    refreshing = true;
    refreshNow().catch(() => (refreshing = false));
  }

  const ON_TOP: { mode: OnTop; label: string }[] = [
    { mode: "off", label: "Off" },
    { mode: "always", label: "Always" },
    { mode: "working", label: "While working" },
  ];

  const AUTO_LEVEL: Record<AutoMode, string> = {
    off: "off",
    collapse: "collapse accounts",
    mini: "minimise",
  };
</script>

<div class="frame" bind:this={frame} style:min-height={room ? `${room}px` : null}>
  <!-- Dragging is a mouse-only affordance; all actions are real buttons. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <main
    bind:this={root}
    class={{ mini, switching, opaque: !transparent }}
    onmousedown={press}
    onmousemove={move}
    onmouseup={() => (pressAt = null)}
    onmouseenter={() => hover(true)}
    onmouseleave={() => hover(false)}
  >
    {#if mini}
      {#if snapshot === null}
        <span class="empty">…</span>
      {:else if snapshot.accounts.length === 0}
        <span class="empty">No accounts</span>
      {:else}
        {#each snapshot.accounts as account (account.id)}
          <SessionRing {account} {now} {liveForMs} />
        {/each}
      {/if}
      <button class="icon" title="Full view" aria-label="Leave mini mode" onclick={() => setMiniMode(false)}>
        <Maximize2 size={14} />
      </button>
    {:else}
      <header>
        <span class="title"><img class="logo" src={logo} alt="" />Cracker{#if version} <span class="version">v{version}</span>{/if}</span>
        <!-- Charts panel under the accounts (hidden while every account is collapsed). -->
        <button
          class={["icon", { active: showCharts }]}
          {@attach tip(() => ({ text: showCharts ? "Hide charts" : "Show charts" }))}
          aria-label="Charts"
          aria-pressed={showCharts}
          onclick={() => setShowCharts(!showCharts)}
        >
          <ChartColumn size={14} />
        </button>
        <!-- Click: keep on top off, or back to the last mode. Hover: pick the mode.
             Green while on top; dim green for "while working" with nothing working. -->
        <HoverMenu
          onroom={(px) => (menuRoom = px)}
          sections={[
            {
              heading: "Keep on top",
              items: ON_TOP.map((o) => ({
                label: o.label,
                active: keepOnTop === o.mode,
                onclick: () => setKeepOnTop(o.mode),
              })),
            },
          ]}
        >
          {#snippet trigger()}
            <button
              class={["icon", { active: onTop, partial: !onTop && keepOnTop === "working" }]}
              aria-label="Keep on top ({ON_TOP.find((o) => o.mode === keepOnTop)?.label.toLowerCase()})"
              aria-pressed={keepOnTop !== "off"}
              onclick={() => setKeepOnTop(keepOnTop === "off" ? lastOnTop : "off")}
            >
              <Pin size={14} />
            </button>
          {/snippet}
        </HoverMenu>
        <!-- Click: mini mode now. Hover (or keyboard focus): the same action at the top,
             then the auto-minimise level; the tint shows the level (dimmer for
             collapse only), the ring its countdown. -->
        <HoverMenu
          onroom={(px) => (menuRoom = px)}
          sections={[
            {
              heading: "Mini mode",
              items: [{ label: "Minimise now", onclick: () => setMiniMode(true) }],
            },
            {
              heading: "Auto-minimise",
              items: [
                { label: "Off", active: autoMode === "off", onclick: () => setAutoMode("off") },
                {
                  label: "Collapse accounts",
                  active: autoMode === "collapse",
                  onclick: () => setAutoMode("collapse"),
                },
                { label: "Minimise", active: autoMode === "mini", onclick: () => setAutoMode("mini") },
              ],
            },
          ]}
        >
          {#snippet trigger()}
            <button
              class={["icon", { active: autoMode === "mini", partial: autoMode === "collapse" }]}
              aria-label="Mini mode (auto-minimise {AUTO_LEVEL[autoMode]})"
              onclick={() => setMiniMode(true)}
            >
              <Minimize2 size={14} />
              {#if pending}
                {#key pending.id}<CountdownRing
                    durationMs={pending.ms}
                    elapsedMs={pending.elapsedMs}
                    paused={pending.paused}
                  />{/key}
              {/if}
            </button>
          {/snippet}
        </HoverMenu>
        <!-- Click: refresh now. Hover: the auto-refresh interval, or off. -->
        <HoverMenu
          onroom={(px) => (menuRoom = px)}
          sections={[
            {
              heading: "Auto-refresh",
              note: refreshNote,
              items: [
                { label: "Off", active: !autoRefresh, onclick: () => setPollInterval(null) },
                ...INTERVALS.map((o) => ({
                  label: o.label,
                  active: autoRefresh && pollIntervalSecs === o.secs,
                  onclick: () => setPollInterval(o.secs),
                })),
              ],
            },
          ]}
        >
          {#snippet trigger()}
            <button
              class="icon tone {fetchTone ?? ''}"
              aria-label={refreshTitle}
              onpointerenter={() => (refreshHoverAt = Date.now())}
              onclick={refresh}
            >
              <span class={["glyph", { spin: refreshing }]}><RefreshCw size={14} /></span>
              {#if finishing && cycle && !refreshing}
                {#key finishing.key}<CountdownRing
                    durationMs={finishing.durationMs}
                    elapsedMs={finishing.elapsedMs}
                    finishMs={FINISH_MS}
                    onfinish={finished}
                    gaps={cycleGaps(cycle)}
                  />{/key}
              {:else if cycle && !refreshing}
                {#key cycleId}<CountdownRing
                    durationMs={cycle.end - cycle.start}
                    elapsedMs={Date.now() - cycle.start}
                    gaps={cycleGaps(cycle)}
                  />{/key}
              {/if}
            </button>
          {/snippet}
        </HoverMenu>
        <button
          class="icon"
          {@attach tip(() => ({
            text: update ? `Settings · Cracker v${update.version} is available` : "Settings",
          }))}
          aria-label={update ? `Settings (update to v${update.version} available)` : "Settings"}
          onclick={openSettings}
        >
          <SettingsIcon size={14} />
          {#if update}<span class="badge" aria-hidden="true">!</span>{/if}
        </button>
        <!-- Click: hide to the tray. Hover: also Quit (the only way out without a tray). -->
        <HoverMenu
          onroom={(px) => (menuRoom = px)}
          sections={[
            {
              heading: "Window",
              items: [
                { label: "Hide to tray", onclick: () => appWindow.close() },
                { label: "Quit Cracker", onclick: () => quitApp() },
              ],
            },
          ]}
        >
          {#snippet trigger()}
            <button class="icon" aria-label="Hide to tray" onclick={() => appWindow.close()}>
              <X size={14} />
            </button>
          {/snippet}
        </HoverMenu>
      </header>

      {#if snapshot === null}
        <p class="empty">Loading…</p>
      {:else if snapshot.accounts.length === 0}
        <p class="empty">No accounts: log in with Claude Code</p>
      {:else}
        {#each snapshot.accounts as account (account.id)}
          <!-- Unless auto-minimise is off, idle accounts collapse to one line; click any card to collapse or expand it. -->
          <AccountCard
            {account}
            {now}
            {liveForMs}
            compact={isCompact(account)}
            onToggle={() => toggleCompact(account)}
          />
        {/each}
        <!-- Hidden along with the accounts when auto-minimise has collapsed them all. -->
        {#if showCharts && snapshot.accounts.some((a) => !isCompact(a))}
          <ChartsPanel accounts={snapshot.accounts} polledAt={snapshot.polledAt} locked={chartLock} />
        {/if}
      {/if}
    {/if}
  </main>
  <Tooltip content={root} onroom={(px) => (tipRoom = px)} />
</div>

<style>
  main {
    width: 300px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px;
    border-radius: 12px;
    background: var(--bg);
    /* Fade only: a scale made text re-rasterise when it finished (a visible
       "shutter" over the ring %). The layer is kept permanently for the same
       reason. */
    transition: opacity 80ms linear;
    will-change: opacity;
  }
  main.switching {
    opacity: 0;
  }
  @media (prefers-reduced-motion: reduce) {
    main {
      transition: none;
    }
  }
  main.opaque {
    background: var(--bg-opaque);
  }
  main.mini {
    width: max-content;
    flex-direction: row;
    align-items: center;
    gap: 6px;
    padding: 6px 4px 6px 8px;
    border-radius: 23px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 2px 0 4px;
  }
  .title {
    flex: 1;
    display: flex;
    align-items: center;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .logo {
    width: 14px;
    height: 14px;
    margin-right: 5px;
  }
  .version {
    margin-left: 4px;
    font-weight: 400;
    letter-spacing: normal;
    text-transform: none;
    opacity: 0.7;
  }
  button {
    border: none;
    background: transparent;
    border-radius: 6px;
    cursor: pointer;
  }
  button:hover {
    background: rgba(255, 255, 255, 0.1);
  }
  .icon {
    position: relative; /* for CountdownRing */
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    padding: 0;
    font-size: 13px;
    line-height: 22px;
  }
  .icon.active {
    color: var(--ok);
  }
  /* A header button at a partial level (e.g. collapse-only auto-minimise). */
  .icon.partial {
    color: var(--ok);
    opacity: 0.55;
  }
  /* The window fits the frame: while a header menu is open, the frame (not
     `main`, so the background doesn't stretch) grows to make room for it
     when the content is shorter (no accounts, or one collapsed); see
     `menuRoom`. */
  .frame {
    width: max-content;
  }
  /* Refresh button (↻ and its countdown ring) after a problem fetch. */
  .tone.warn {
    color: var(--warn);
  }
  .tone.crit {
    color: var(--crit);
  }
  /* Update available: "!" over the Settings button's top-right corner. */
  .badge {
    position: absolute;
    top: -2px;
    right: -3px;
    min-width: 10px;
    height: 10px;
    border-radius: 5px;
    font-size: 8px;
    font-weight: 700;
    line-height: 10px;
    text-align: center;
    color: var(--bg-opaque);
    background: var(--warn);
    pointer-events: none;
  }
  .glyph {
    display: inline-flex;
  }
  .spin {
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .empty {
    margin: 4px;
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
</style>
