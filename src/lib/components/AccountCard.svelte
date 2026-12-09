<script lang="ts">
  import type { AccountUsage } from "$lib/api";
  import { asOf, asOfExact, formatResetTime, formatTimeLeft, SESSION_MS, WEEK_MS } from "$lib/format";
  import UsageBar from "./UsageBar.svelte";

  interface Props {
    account: AccountUsage;
    now: Date;
  }
  let { account, now }: Props = $props();

  const session = $derived(account.usage?.session ?? null);
  const week = $derived(account.usage?.week ?? null);
  const hasData = $derived(account.usage !== null);
  const age = $derived(asOf(account, now));
  const note = $derived([account.message, age].filter(Boolean).join(" · "));
</script>

<section class="card" class:dim={age !== null} class:busy={account.sessions.active > 0}>
  <header>
    <span class="name">
      <span class="label" title={account.dir}>{account.label}</span>
      {#if account.plan}<span class="plan">· {account.plan}</span>{/if}
    </span>
    <span
      class="sessions"
      class:busy={account.sessions.active > 0}
      title="Claude Code sessions on this computer: {account.sessions.active} working, {account.sessions.idle} idle"
      >sessions {account.sessions.active} / {account.sessions.idle}</span
    >
  </header>

  {#if hasData}
    <div class="bars">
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
        barAbove
      />
    </div>
  {:else if account.status === "loading"}
    <p class="note">Loading…</p>
  {/if}

  {#if note}
    <p class="note {account.status}" title={age ? asOfExact(account) : undefined}>{note}</p>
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
    /* Inset ring rather than a border, so it doesn't shift the layout. */
    box-shadow: inset 0 0 0 1px transparent;
    transition: box-shadow 0.2s linear;
  }
  /* A Claude Code session is working on this account. */
  .card.busy {
    box-shadow: inset 0 0 0 1px var(--ok);
  }
  /* The two bars sit together mid-card, closer than the card's other rows. */
  .bars {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  header {
    display: flex;
    gap: 8px;
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
  }
  /* Label truncates first; the plan always stays visible. */
  .name {
    flex: 1;
    min-width: 0;
    display: flex;
    gap: 4px;
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .plan {
    flex: none;
  }
  .sessions {
    font-variant-numeric: tabular-nums;
  }
  .sessions.busy {
    color: var(--ok);
  }
  /* Figures not from the latest poll: washed-out bars and values. */
  .dim :global(.track),
  .dim :global(.value) {
    opacity: 0.5;
    filter: saturate(0.25);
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
