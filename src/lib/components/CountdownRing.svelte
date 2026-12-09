<script lang="ts">
  // A ring that fills clockwise around an icon button over `durationMs`,
  // starting `elapsedMs` in; `paused` holds it there. The parent button must
  // be `position: relative`; wrap in {#key} to restart it.
  let {
    durationMs,
    elapsedMs = 0,
    paused = false,
  }: { durationMs: number; elapsedMs?: number; paused?: boolean } = $props();
</script>

<svg
  viewBox="0 0 22 22"
  aria-hidden="true"
  style="--ms: {durationMs}ms; --delay: {-elapsedMs}ms; --state: {paused ? 'paused' : 'running'}"
>
  <circle cx="11" cy="11" r="10" pathLength="100" />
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
  @keyframes fill {
    to {
      stroke-dashoffset: 0;
    }
  }
</style>
