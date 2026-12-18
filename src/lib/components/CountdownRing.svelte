<script lang="ts">
  // A ring that fills clockwise around an icon button over `durationMs`,
  // starting `elapsedMs` in; `paused` holds it there. The parent button must
  // be `position: relative`; wrap in {#key} to restart it.
  // With `finishMs`, it instead fills quickly from where it is (`elapsedMs`)
  // to complete over `finishMs`, then calls `onfinish`.
  let {
    durationMs,
    elapsedMs = 0,
    paused = false,
    finishMs,
    onfinish,
  }: {
    durationMs: number;
    elapsedMs?: number;
    paused?: boolean;
    finishMs?: number;
    onfinish?: () => void;
  } = $props();

  // Remaining share of the ring at the start of a finish (100 = empty).
  const start = $derived(
    durationMs > 0 ? Math.min(100, Math.max(0, 100 * (1 - elapsedMs / durationMs))) : 0,
  );
</script>

<svg
  viewBox="0 0 22 22"
  aria-hidden="true"
  class:finish={finishMs !== undefined}
  style="--ms: {durationMs}ms; --delay: {-elapsedMs}ms; --state: {paused ? 'paused' : 'running'}; --finish: {finishMs ?? 0}ms; --start: {start}"
>
  <circle cx="11" cy="11" r="10" pathLength="100" onanimationend={() => onfinish?.()} />
</svg>

<style>
  svg {
    position: absolute;
    inset: 0;
    transform: rotate(-90deg);
    pointer-events: none;
  }
  circle {
    fill: none;
    stroke: currentColor;
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-dasharray: 100;
    stroke-dashoffset: 100;
    animation: fill var(--ms) linear var(--delay) forwards;
    animation-play-state: var(--state);
  }
  .finish circle {
    stroke-dashoffset: var(--start);
    animation: fill var(--finish) ease-out forwards;
  }
  @keyframes fill {
    to {
      stroke-dashoffset: 0;
    }
  }
  /* Still ends (and fires `onfinish`), just without the motion. */
  @media (prefers-reduced-motion: reduce) {
    .finish circle {
      animation-duration: 1ms;
    }
  }
</style>
