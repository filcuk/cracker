<script lang="ts">
  // Mini-mode view of one account: its session usage as a ring with the % in
  // the middle, or the time to reset (3h, 26m) once the session is used up.
  import type { AccountUsage } from "#lib/api.ts";
  import RollingText from "#lib/components/RollingText.svelte";
  import {
    asOf,
    asOfExact,
    describeProjection,
    formatPercent,
    formatResetTime,
    formatTimeUntil,
    level,
    projection,
    SESSION_MS,
  } from "#lib/format.ts";

  interface Props {
    account: AccountUsage;
    now: Date;
    /** How long figures from the latest poll count as live (`liveFor`). */
    liveForMs?: number;
  }
  let { account, now, liveForMs }: Props = $props();

  const SIZE = 34;
  const STROKE = 3.5;
  const R = (SIZE - STROKE) / 2;
  const C = 2 * Math.PI * R;

  const session = $derived(account.usage?.session ?? null);
  const pct = $derived(session ? Math.min(100, Math.max(0, session.percent)) : null);
  const trend = $derived(projection(session, SESSION_MS, now));
  const spent = $derived(pct !== null && pct >= 100);
  const age = $derived(asOf(account, now, liveForMs));

  const text = $derived.by(() => {
    if (pct === null) return account.usage === null && account.status === "loading" ? "…" : "n/a";
    if (spent) return formatTimeUntil(session?.resetsAt ?? null, now) || formatPercent(pct);
    return formatPercent(pct);
  });

  const title = $derived(
    [
      account.label,
      pct === null
        ? ""
        : `Session ${formatPercent(pct)} · ${formatResetTime(session?.resetsAt ?? null, now)}`,
      describeProjection(trend, now),
      [account.message, age && `${age} (${asOfExact(account)})`].filter(Boolean).join(" · "),
    ]
      .filter(Boolean)
      .join("\n"),
  );

  const dash = (p: number) => `${(C * p) / 100} ${C}`;
</script>

<!-- Focusable so keyboard and screen reader users reach the tooltip's details (aria-valuetext). -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
<div
  class={["ring", { dim: age !== null || account.status === "stale" || account.status === "error" }]}
  {title}
  tabindex="0"
  role="progressbar"
  aria-label="{account.label} session"
  aria-valuemin="0"
  aria-valuemax="100"
  aria-valuenow={pct ?? undefined}
  aria-valuetext={title.split("\n").slice(1).join(". ") || text}
>
  <svg width={SIZE} height={SIZE} viewBox="0 0 {SIZE} {SIZE}" aria-hidden="true">
    <g transform="rotate(-90 {SIZE / 2} {SIZE / 2})" fill="none" stroke-width={STROKE}>
      <circle class="track" cx={SIZE / 2} cy={SIZE / 2} r={R} />
      {#if trend}
        <circle class="trend {level(trend.percent)}" cx={SIZE / 2} cy={SIZE / 2} r={R} stroke-dasharray={dash(trend.percent)} />
      {/if}
      {#if pct !== null && pct > 0}
        <circle class="arc {level(pct)}" cx={SIZE / 2} cy={SIZE / 2} r={R} stroke-dasharray={dash(pct)} />
      {/if}
    </g>
  </svg>
  <span class="text"><RollingText {text} /></span>
</div>

<style>
  .ring {
    position: relative;
    width: 34px;
    height: 34px;
    flex: none;
  }
  .ring:focus-visible {
    outline: 1px solid var(--ok);
    outline-offset: 1px;
    border-radius: 50%;
  }
  .dim {
    opacity: var(--not-live-opacity);
    filter: saturate(var(--not-live-saturate));
  }
  .text {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 10px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .track {
    stroke: var(--track);
  }
  .arc,
  .trend {
    stroke-linecap: round;
    transition: stroke-dasharray 0.4s ease;
  }
  .trend {
    opacity: var(--trend-opacity);
  }
  .normal { stroke: var(--ok); }
  .warning { stroke: var(--warn); }
  .critical { stroke: var(--crit); }
</style>
