<script lang="ts">
  // The widget: one stacked card per account. The window is frameless, dragged
  // from anywhere but the buttons, and resized to fit its content.
  import { onMount } from "svelte";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { LogicalSize } from "@tauri-apps/api/dpi";
  import {
    getAlwaysOnTop,
    getSnapshot,
    onAlwaysOnTopChanged,
    onUsageUpdated,
    openSettings,
    refreshNow,
    setAlwaysOnTop,
    type Snapshot,
  } from "$lib/api";
  import AccountCard from "$lib/components/AccountCard.svelte";

  const WIDTH = 300;
  const appWindow = getCurrentWindow();

  let snapshot = $state<Snapshot | null>(null);
  let onTop = $state(false);
  let now = $state(new Date());
  let refreshing = $state(false);
  let root: HTMLElement;

  onMount(() => {
    getSnapshot().then((s) => (snapshot = s));
    getAlwaysOnTop().then((v) => (onTop = v));
    const unlisten = [
      onUsageUpdated((s) => {
        snapshot = s;
        refreshing = false;
      }),
      onAlwaysOnTopChanged((v) => (onTop = v)),
    ];

    const tick = setInterval(() => (now = new Date()), 30_000);

    // Fit the window height to the content.
    const fit = new ResizeObserver(() => {
      const height = Math.ceil(root.getBoundingClientRect().height);
      if (height > 0) appWindow.setSize(new LogicalSize(WIDTH, height));
    });
    fit.observe(root);

    return () => {
      clearInterval(tick);
      fit.disconnect();
      unlisten.forEach((p) => p.then((f) => f()));
    };
  });

  function drag(e: MouseEvent) {
    if (e.button !== 0 || (e.target as HTMLElement).closest("button")) return;
    appWindow.startDragging();
  }

  function refresh() {
    refreshing = true;
    refreshNow();
  }
</script>

<!-- Dragging is a mouse-only affordance; all actions are real buttons. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<main bind:this={root} onmousedown={drag}>
  <header>
    <span class="title">Claude usage</span>
    <button
      class="pill"
      class:active={onTop}
      title="Keep the widget above other windows"
      aria-pressed={onTop}
      onclick={() => setAlwaysOnTop(!onTop)}>On top</button
    >
    <button class="icon" class:spin={refreshing} title="Refresh now" aria-label="Refresh now" onclick={refresh}
      >↻</button
    >
    <button class="icon" title="Settings" aria-label="Settings" onclick={openSettings}>⚙</button>
    <button class="icon" title="Close" aria-label="Close" onclick={() => appWindow.close()}>✕</button>
  </header>

  {#if snapshot === null}
    <p class="empty">Loading…</p>
  {:else if snapshot.accounts.length === 0}
    <p class="empty">No Claude accounts found. Log in with Claude Code first.</p>
  {:else}
    {#each snapshot.accounts as account (account.id)}
      <AccountCard {account} {now} />
    {/each}
  {/if}
</main>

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
  }
  header {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 2px 0 4px;
  }
  .title {
    flex: 1;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--muted);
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
    width: 22px;
    height: 22px;
    padding: 0;
    font-size: 13px;
    line-height: 22px;
  }
  .pill {
    font-size: 11px;
    padding: 2px 8px;
    color: var(--muted);
    border: 1px solid var(--track);
  }
  .pill.active {
    color: var(--text);
    background: rgba(79, 163, 247, 0.25);
    border-color: var(--ok);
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
  }
</style>
