<script lang="ts" module>
  import type { Snippet } from "svelte";

  export interface SegmentOption<T extends string> {
    value: T;
    label: string;
    /** Hover/focus card under the option: an optional picture, then text. */
    preview?: Snippet;
    tip?: string;
  }
</script>

<script lang="ts" generics="T extends string">
  // A row of 2–5 choices (radio buttons) with a highlight that slides to the
  // chosen one. Options can show a small card on hover or keyboard focus.
  interface Props {
    options: SegmentOption<T>[];
    /** The chosen value; anything not in `options` highlights nothing. */
    value: T;
    onselect: (value: T) => void;
    /** Accessible name of the group. */
    label: string;
  }

  let { options, value, onselect, label }: Props = $props();

  const name = $props.id();
  let group: HTMLElement;

  /** The radios show `value` until the parent changes it (it may not,
   *  e.g. a cancelled file picker), not just the last click. */
  function pick(v: T) {
    onselect(v);
    group.querySelectorAll("input").forEach((el, j) => (el.checked = j === index));
  }
  const index = $derived(options.findIndex((o) => o.value === value));
</script>

<div
  class="segmented"
  role="radiogroup"
  aria-label={label}
  bind:this={group}
  style:--count={options.length}
  style:--index={Math.max(index, 0)}
>
  {#if index >= 0}<span class="thumb" aria-hidden="true"></span>{/if}
  {#each options as o, i (o.value)}
    <label class:selected={i === index}>
      <input type="radio" {name} value={o.value} checked={i === index} onchange={() => pick(o.value)} />
      {o.label}
      {#if o.preview || o.tip}
        <span
          class="tip"
          class:first={i === 0}
          class:last={i === options.length - 1 && i > 0}
          aria-hidden="true"
        >
          {#if o.preview}{@render o.preview()}{/if}
          {#if o.tip}<span class="tip-text">{o.tip}</span>{/if}
        </span>
      {/if}
    </label>
  {/each}
</div>

<style>
  .segmented {
    position: relative;
    display: grid;
    grid-template-columns: repeat(var(--count), 1fr);
    padding: 3px;
    border-radius: 8px;
    border: 1px solid var(--track);
    background: rgba(255, 255, 255, 0.04);
  }
  .thumb {
    position: absolute;
    top: 3px;
    bottom: 3px;
    left: 3px;
    width: calc((100% - 6px) / var(--count));
    border-radius: 6px;
    background: color-mix(in srgb, var(--ok) 22%, transparent);
    transform: translateX(calc(var(--index) * 100%));
    transition: transform 180ms ease;
  }
  label {
    position: relative; /* above the thumb; anchors the tip */
    padding: 5px 2px;
    text-align: center;
    font-size: 12px;
    white-space: nowrap;
    overflow: visible;
    color: var(--muted);
    cursor: pointer;
    border-radius: 6px;
    transition: color 120ms linear;
  }
  label:hover,
  label.selected {
    color: var(--text);
  }
  label:has(input:focus-visible) {
    outline: 2px solid var(--ok);
    outline-offset: -2px;
  }
  input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  /* Card under the option: fades and rises in as soon as it's hovered. */
  .tip {
    position: absolute;
    top: calc(100% + 6px);
    left: 50%;
    z-index: 20;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    width: max-content;
    max-width: 200px;
    padding: 8px 10px;
    border-radius: 8px;
    border: 1px solid rgba(255, 255, 255, 0.08);
    background: var(--bg-opaque);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.45);
    color: var(--muted);
    font-size: 11px;
    line-height: 1.35;
    white-space: normal;
    text-align: center;
    pointer-events: none;
    opacity: 0;
    visibility: hidden;
    transform: translate(-50%, -4px);
    transition:
      opacity 120ms ease,
      transform 120ms ease,
      visibility 0s linear 120ms;
  }
  /* Edge options: keep the card inside the window. */
  .tip.first {
    left: 0;
    transform: translate(0, -4px);
  }
  .tip.last {
    left: auto;
    right: 0;
    transform: translate(0, -4px);
  }
  label:hover .tip,
  label:has(input:focus-visible) .tip {
    opacity: 1;
    visibility: visible;
    transform: translate(-50%, 0);
    transition:
      opacity 120ms ease,
      transform 120ms ease,
      visibility 0s;
  }
  label:hover .tip.first,
  label:hover .tip.last,
  label:has(input:focus-visible) .tip.first,
  label:has(input:focus-visible) .tip.last {
    transform: translate(0, 0);
  }
  .tip-text {
    min-width: 140px;
  }
  @media (prefers-reduced-motion: reduce) {
    .thumb,
    label,
    .tip,
    label:hover .tip {
      transition: none;
    }
  }
</style>
