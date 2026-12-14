<script lang="ts">
  // Pick the widget's anchor on an outline of the window: a dot at each
  // corner, edge centre and the middle (radio buttons, so arrow keys work).
  import type { Anchor } from "#lib/api.ts";

  interface Props {
    /** In row order: top left … bottom right (3 × 3). */
    options: { value: Anchor; label: string }[];
    value: Anchor;
    onselect: (value: Anchor) => void;
  }

  let { options, value, onselect }: Props = $props();

  const name = $props.id();
  let group: HTMLElement;
  /** Label of the hovered dot, shown instead of the chosen one. */
  let hovered = $state<string | null>(null);
  const current = $derived(options.find((o) => o.value === value)?.label ?? "");

  function pick(v: Anchor) {
    onselect(v);
    // Keep showing `value` until the parent changes it.
    group.querySelectorAll("input").forEach((el) => (el.checked = el.value === value));
  }
</script>

<div class="anchor-picker">
  <div class="window" role="radiogroup" aria-label="Anchor to" bind:this={group}>
    {#each options as o, i (o.value)}
      <label
        class="spot"
        class:selected={o.value === value}
        style:left="{(i % 3) * 50}%"
        style:top="{Math.floor(i / 3) * 50}%"
        title={o.label}
        onpointerenter={() => (hovered = o.label)}
        onpointerleave={() => (hovered = null)}
      >
        <input
          type="radio"
          {name}
          value={o.value}
          aria-label={o.label}
          checked={o.value === value}
          onchange={() => pick(o.value)}
        />
        <span class="dot"></span>
      </label>
    {/each}
  </div>
  <span class="caption" class:preview={hovered !== null}>{hovered ?? current}</span>
</div>

<style>
  .anchor-picker {
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 10px 12px;
  }
  /* The full widget's outline; dots sit on its edges like resize handles. */
  .window {
    position: relative;
    flex-shrink: 0;
    width: 120px;
    height: 72px;
    border: 1.5px solid var(--muted);
    border-radius: 8px;
    background: rgba(255, 255, 255, 0.03);
  }
  .spot {
    position: absolute;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    transform: translate(-50%, -50%);
    border-radius: 50%;
    cursor: pointer;
  }
  .spot input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--bg-opaque);
    border: 1.5px solid var(--muted);
    transition:
      width 120ms ease,
      height 120ms ease,
      background-color 120ms ease,
      border-color 120ms ease;
  }
  .spot:hover .dot {
    width: 10px;
    height: 10px;
    border-color: var(--text);
  }
  .spot.selected .dot {
    width: 12px;
    height: 12px;
    border-color: var(--ok);
    background: var(--ok);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--ok) 25%, transparent);
  }
  .spot:has(input:focus-visible) {
    outline: 2px solid var(--ok);
    outline-offset: -2px;
  }
  .caption {
    font-size: 12px;
    color: var(--text);
  }
  .caption.preview {
    color: var(--muted);
  }
  @media (prefers-reduced-motion: reduce) {
    .dot {
      transition: none;
    }
  }
</style>
