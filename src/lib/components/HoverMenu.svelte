<script lang="ts" module>
  import type { Component } from "svelte";

  export interface HoverMenuItem {
    label: string;
    icon?: Component<{ size?: number }>;
    /** Highlighted as the current choice; leave out for an action. */
    active?: boolean;
    onclick: () => void;
  }

  /** A headed group of items; a menu has one or more. */
  export interface HoverMenuSection {
    heading: string;
    /** Optional muted note under the heading (e.g. the next refresh); `\n` breaks lines. */
    note?: string;
    items: HoverMenuItem[];
  }
</script>

<script lang="ts">
  // A widget header button with a small menu that drops below it on hover
  // (after a short delay, so passing over doesn't flash it) or keyboard
  // focus. No native `title` on the trigger or items: native tooltips open
  // below the pointer, over the menu, and can't be moved.
  import { tick, type Snippet } from "svelte";

  interface Props {
    /** The header button; it keeps its own click action. */
    trigger: Snippet;
    sections: HoverMenuSection[];
    /** The window needs to reach `bottom` px (from the top of the window) to
     *  show the open menu, or 0 once it's closed. The window is sized to its
     *  content, so a short widget would clip the menu otherwise. */
    onroom?: (bottom: number) => void;
  }

  let { trigger, sections, onroom }: Props = $props();

  const id = $props.id();
  let wrapper: HTMLElement;
  let drop: HTMLElement;
  /** Px the menu is moved left from centred under the button, so it stays
   *  inside the window (buttons near the right edge). */
  let shift = $state(0);
  /** Gap kept to the window edges. */
  const EDGE = 4;

  async function open() {
    await tick(); // the note may have just changed (e.g. the next refresh time)
    const r = drop.getBoundingClientRect();
    const left = r.left + shift;
    const right = r.right + shift;
    const over = right - (document.documentElement.clientWidth - EDGE);
    shift = Math.max(0, Math.min(over, left - EDGE));
    onroom?.(Math.ceil(r.bottom + window.scrollY));
  }

  // Removed while open (e.g. its click switched to mini mode): give the room back.
  $effect(() => () => onroom?.(0));

  function close() {
    // Still hovered or keyboard-focused: stays open.
    if (wrapper.matches(":hover, :has(:focus-visible)")) return;
    onroom?.(0);
  }
</script>

<div
  class="hover-menu"
  role="presentation"
  bind:this={wrapper}
  onpointerenter={open}
  onpointerleave={close}
  onfocusin={() => wrapper.matches(":has(:focus-visible)") && open()}
  onfocusout={() => queueMicrotask(close)}
>
  {@render trigger()}
  <div class="drop" bind:this={drop} style:translate={shift ? `${-shift}px 0` : null}>
    <div class="pill">
      {#each sections as section, s (section.heading)}
        <div class="section" class:divided={s > 0} role="group" aria-labelledby="{id}-{s}">
          <span class="heading" id="{id}-{s}">{section.heading}</span>
          {#if section.note}<span class="sub">{section.note}</span>{/if}
          {#each section.items as item (item.label)}
            <button
              class="item"
              class:active={item.active}
              aria-pressed={item.active ?? undefined}
              onclick={item.onclick}
            >
              {#if item.icon}<item.icon size={14} />{/if}{item.label}
            </button>
          {/each}
        </div>
      {/each}
    </div>
  </div>
</div>

<style>
  .hover-menu {
    position: relative;
    display: inline-flex;
  }
  .drop {
    position: absolute;
    top: 100%;
    left: 50%;
    z-index: 10;
    transform: translateX(-50%);
    width: max-content;
    padding-top: 4px; /* hover bridge between the button and the pill */
    visibility: hidden;
    opacity: 0;
    /* Lingers briefly on leave so the pointer can reach it. */
    transition:
      opacity 80ms linear 120ms,
      visibility 0s linear 200ms;
  }
  .hover-menu:hover .drop,
  .hover-menu:has(:focus-visible) .drop {
    visibility: visible;
    opacity: 1;
    transition:
      opacity 80ms linear 150ms,
      visibility 0s linear 150ms;
  }
  .hover-menu:has(:focus-visible) .drop {
    transition: none; /* keyboard: open at once */
  }
  @media (prefers-reduced-motion: reduce) {
    .drop,
    .hover-menu:hover .drop {
      transition: visibility 0s linear 150ms;
    }
  }
  .pill {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 3px;
    border-radius: 14px;
    border: 1px solid rgba(255, 255, 255, 0.08);
    background: var(--bg-opaque);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.4);
  }
  .section {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  /* A later section: a thin rule and a little space above its heading. */
  .section.divided {
    margin-top: 2px;
    padding-top: 4px;
    border-top: 1px solid rgba(255, 255, 255, 0.08);
  }
  .heading {
    padding: 2px 8px 1px;
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    white-space: nowrap;
    color: var(--muted);
  }
  .sub {
    margin-top: -2px;
    padding: 0 8px 2px;
    font-size: 11px;
    white-space: pre;
    color: var(--muted);
  }
  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 10px 0 7px;
    border: none;
    border-radius: 12px;
    background: transparent;
    font-size: 12px;
    white-space: nowrap;
    color: inherit;
    cursor: pointer;
  }
  .item:hover {
    background: rgba(255, 255, 255, 0.1);
  }
  .item.active {
    color: var(--ok);
    background: color-mix(in srgb, var(--ok) 12%, transparent);
  }
</style>
