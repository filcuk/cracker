<script lang="ts">
  import type { AccountUsage } from "$lib/api";
  import { formatResetTime, formatTimeLeft, SESSION_MS, WEEK_MS } from "$lib/format";
  import UsageBar from "./UsageBar.svelte";

  interface Props {
    account: AccountUsage;
    now: Date;
  }
  let { account, now }: Props = $props();

  const session = $derived(account.usage?.session ?? null);
  const week = $derived(account.usage?.week ?? null);
  const hasData = $derived(account.usage !== null);
</script>

<section class="card" class:dim={account.status === "stale"}>
  <header title={account.dir}>{account.label}</header>

  {#if hasData}
    <UsageBar
      label="Session"
      window={session}
      detail={formatResetTime(session?.resetsAt ?? null, now)}
      durationMs={SESSION_MS}
      {now}
    />
    <UsageBar
      label="Week"
      window={week}
      detail={formatTimeLeft(week?.resetsAt ?? null, now)}
      durationMs={WEEK_MS}
      {now}
    />
  {:else if account.status === "loading"}
    <p class="note">Loading…</p>
  {/if}

  {#if account.message}
    <p class="note {account.status}">{account.message}</p>
  {/if}
</section>

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px;
    border-radius: 10px;
    background: var(--card);
  }
  header {
    font-size: 11px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dim :global(.track) {
    opacity: 0.45;
  }
  .note {
    margin: 0;
    font-size: 11px;
    color: var(--muted);
  }
  .note.error,
  .note.stale {
    color: var(--warn);
  }
</style>
