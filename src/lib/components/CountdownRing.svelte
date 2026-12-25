<script lang="ts">
  // A ring that fills clockwise around an icon button over `durationMs`,
  // starting `elapsedMs` in; `paused` holds it there. The parent button must
  // be `position: relative`; wrap in {#key} to restart it.
  // With `finishMs`, it instead fills quickly from where it is (`elapsedMs`)
  // to complete over `finishMs`, then calls `onfinish` (a CSS animation; the
  // normal fill is stepped from a timer, see below).
  // `gaps` (0–1 around the ring) cut short breaks into it, over a faint track
  // so the ones ahead show too.
  let {
    durationMs,
    elapsedMs = 0,
    paused = false,
    finishMs,
    onfinish,
    gaps = [],
  }: {
    durationMs: number;
    elapsedMs?: number;
    paused?: boolean;
    finishMs?: number;
    onfinish?: () => void;
    gaps?: number[];
  } = $props();

  const id = $props.id();
  /** Gap length, in hundredths of the ring. */
  const GAP = 5;

  // The long fill is stepped from a timer, not a CSS animation: animating
  // `stroke-dashoffset` repaints (and, in the transparent window, recomposites)
  // every frame, ~5% CPU for a ring that moves a fraction of a pixel a second.
  // About 200 steps per fill, 50ms–1s apart: smooth at this size.
  const STEPS = 200;
  let shown = $state(0);
  $effect(() => {
    if (finishMs !== undefined) return;
    const from = performance.now() - elapsedMs;
    // A local copy: reading `shown` here would re-run the effect on every tick.
    let at = 0;
    const tick = () => (shown = at = Math.min(durationMs, performance.now() - from));
    tick();
    if (paused || at >= durationMs) return;
    const timer = setInterval(() => {
      tick();
      if (at >= durationMs) clearInterval(timer);
    }, Math.min(1000, Math.max(50, durationMs / STEPS)));
    return () => clearInterval(timer);
  });
  // Remaining share of the ring (100 = empty).
  const offset = $derived(durationMs > 0 ? 100 * (1 - Math.min(1, Math.max(0, shown / durationMs))) : 0);

  // Remaining share of the ring at the start of a finish (100 = empty).
  const start = $derived(
    durationMs > 0 ? Math.min(100, Math.max(0, 100 * (1 - elapsedMs / durationMs))) : 0,
  );
</script>

<svg
  viewBox="0 0 22 22"
  aria-hidden="true"
  class={{ finish: finishMs !== undefined }}
  style="--finish: {finishMs ?? 0}ms; --start: {start}"
>
  {#if gaps.length > 0}
    <mask id="gaps-{id}" maskUnits="userSpaceOnUse" x="0" y="0" width="22" height="22">
      <rect width="22" height="22" fill="white" />
      {#each gaps as g (g)}
        <circle
          class="cut"
          cx="11"
          cy="11"
          r="10"
          pathLength="100"
          stroke-dasharray="{GAP} {100 - GAP}"
          stroke-dashoffset={GAP / 2 - g * 100}
        />
      {/each}
    </mask>
  {/if}
  <g mask={gaps.length > 0 ? `url(#gaps-${id})` : undefined}>
    {#if gaps.length > 0}<circle class="track" cx="11" cy="11" r="10" />{/if}
    <circle
      class="fill"
      cx="11"
      cy="11"
      r="10"
      pathLength="100"
      style:stroke-dashoffset={finishMs === undefined ? offset : undefined}
      onanimationend={() => onfinish?.()}
    />
  </g>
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
    stroke-width: 1.5;
  }
  .track {
    stroke: currentColor;
    opacity: 0.2;
  }
  .cut {
    stroke: black;
    /* Wider than the ring, so the cut is clean. */
    stroke-width: 4;
  }
  .fill {
    stroke: currentColor;
    stroke-linecap: round;
    stroke-dasharray: 100;
    stroke-dashoffset: 100;
  }
  .finish .fill {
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
    .finish .fill {
      animation-duration: 1ms;
    }
  }
</style>
