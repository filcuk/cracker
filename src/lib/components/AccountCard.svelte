<script lang="ts">
  import type { AccountUsage } from "#lib/api.ts";
  import {
    asOf,
    asOfExact,
    formatPercent,
    formatResetTime,
    formatTimeLeft,
    formatTimeUntil,
    isOutdated,
    SESSION_MS,
    sessionReach,
    weeklyReach,
    WEEK_MS,
  } from "#lib/format.ts";
  import RollingText from "#lib/components/RollingText.svelte";
  import UsageBar from "#lib/components/UsageBar.svelte";
  import { tip } from "#lib/tip.svelte.ts";

  interface Props {
    account: AccountUsage;
    now: Date;
    /** How long figures count as live (`liveFor`). */
    liveForMs?: number;
    /** Just the name, time to session reset and % (no session counts, bars or note; the note moves to the tooltip). */
    compact?: boolean;
    /** Makes the card clickable (expand/collapse it). */
    onToggle?: () => void;
  }
  let { account, now, liveForMs, compact = false, onToggle }: Props = $props();

  function key(e: KeyboardEvent) {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      onToggle?.();
    }
  }

  const session = $derived(account.usage?.session ?? null);
  const week = $derived(account.usage?.week ?? null);
  const hasData = $derived(account.usage !== null);
  const age = $derived(asOf(account, now, liveForMs));
  const note = $derived([account.message, age].filter(Boolean).join(" · "));
  const noteId = $props.id();
  /** The whole note (it's cut to one line on the card) and the exact time. */
  const noteTitle = $derived([note, age && asOfExact(account)].filter(Boolean).join("\n"));
  let noteEl = $state<HTMLElement>();
  /** The note's own tooltip: only what the card doesn't already show. */
  function noteTip() {
    const cut = noteEl && noteEl.scrollWidth > noteEl.clientWidth;
    const text = cut ? noteTitle : age && asOfExact(account);
    return text ? { text } : null;
  }
  /** One outline at a time: working wins over waiting. */
  const outline = $derived(
    account.sessions.active > 0 ? "busy" : account.sessions.waiting > 0 ? "waiting" : null,
  );
</script>

<!-- The role is set to "button" whenever tabindex is (clickable cards); the check can't see that. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<section
  class={["card", outline, { dim: isOutdated(account, now, liveForMs), compact, clickable: !!onToggle }]}
  role={onToggle ? "button" : undefined}
  tabindex={onToggle ? 0 : undefined}
  aria-expanded={onToggle ? !compact : undefined}
  onclick={onToggle}
  onkeydown={onToggle ? key : undefined}
  aria-describedby={compact && note ? noteId : undefined}
  {@attach tip(() => (compact && note ? { text: noteTitle } : null))}
>
  <header>
    <span class="name">
      <span class="label" {@attach tip(() => ({ text: account.dir }))}>{account.label}</span>
      {#if account.plan}<span class="plan">· {account.plan}</span>{/if}
    </span>
    {#if compact}
      {#if session?.resetsAt}<span class="reset" {@attach tip(() => ({ text: formatResetTime(session.resetsAt, now) }))}
          >{formatTimeUntil(session.resetsAt, now) || "resetting"}</span
        >{/if}
      <span class="value"><RollingText text={session ? formatPercent(session.percent) : "n/a"} /></span>
    {:else}
      <span
        class="sessions"
        {@attach tip(() => ({
          heading: "Claude Code sessions on this computer",
          rows: [
            { swatch: "dot busy", label: "Working", value: `${account.sessions.active}` },
            { swatch: "dot waiting", label: "Waiting for your input", value: `${account.sessions.waiting}` },
            { swatch: "dot idle", label: "Idle", value: `${account.sessions.idle}` },
          ],
        }))}
        >sessions <span class={{ busy: account.sessions.active > 0 }}>{account.sessions.active}</span>
        · <span class={{ waiting: account.sessions.waiting > 0 }}>{account.sessions.waiting}</span>
        · {account.sessions.idle}</span
      >
    {/if}
  </header>

  {#if compact}
    <!-- Header line only; the note is in the tooltip, and here for screen readers. -->
    {#if note}<span id={noteId} hidden>{noteTitle}</span>{/if}
  {:else if hasData}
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
        reach={weeklyReach(account.usage, account.weekPerSession, now)}
        sessionReach={sessionReach(account.usage, account.weekPerSession, now)}
        barAbove
      />
    </div>
  {:else if account.status === "loading"}
    <p class="note">Loading…</p>
  {/if}

  {#if note && !compact}
    <p class="note {account.status}" bind:this={noteEl} {@attach tip(noteTip)}>{note}</p>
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
  /* A session is waiting for the user and none is working. */
  .card.waiting {
    box-shadow: inset 0 0 0 1px var(--warn);
  }
  /* A Claude Code session is working on this account. After .waiting, so it wins if both apply. */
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
    align-items: baseline;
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
  .card.compact {
    padding-block: 8px;
  }
  .card.clickable {
    cursor: pointer;
  }
  .card.clickable:hover {
    background: rgba(255, 255, 255, 0.08);
  }
  .card.clickable:focus-visible {
    outline: 1px solid var(--ok);
    outline-offset: -1px;
  }
  /* Session % on a compact card, lined up with the full rows' %. */
  header .value {
    min-width: 4ch;
    text-align: right;
    font-size: 12px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--text);
  }
  /* Time to session reset on a compact card, before the % (exact time on hover). */
  header .reset {
    flex: none;
  }
  .sessions .busy {
    color: var(--ok);
  }
  /* A session is blocked on a permission prompt or question. */
  .sessions .waiting {
    color: var(--warn);
  }
  /* Outdated figures (`isOutdated`): washed-out bars and values. */
  .dim :global(.track),
  .dim :global(.value) {
    opacity: var(--not-live-opacity);
    filter: saturate(var(--not-live-saturate));
  }
  .note {
    margin: 0;
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .note.error,
  .note.stale {
    color: var(--warn);
  }
</style>
