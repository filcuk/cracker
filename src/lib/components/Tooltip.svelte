<script lang="ts">
  // Draws the open tooltip (see tip.svelte.ts) inside the widget's window:
  // under the hovered element, or above it where there's no room (chart
  // marks: the other way round). Purely
  // visual: it never takes the pointer, and screen readers get the same
  // details from the elements themselves.
  import { shownTip } from "#lib/tip.svelte.ts";

  interface Props {
    /** The widget's content, which the tooltip stays inside if it can. */
    content: HTMLElement | undefined;
    /** The window needs to reach `bottom` px to show the tooltip, or 0 (as in HoverMenu). */
    onroom: (bottom: number) => void;
  }
  let { content, onroom }: Props = $props();

  const target = $derived(shownTip());
  const body = $derived(target?.content() ?? null);

  let box = $state<HTMLElement>();
  let place = $state<{ x: number; y: number } | null>(null);
  /** Gap kept to the window edges and the hovered element. */
  const EDGE = 4;

  // Runs after the content is in the DOM, and again when it changes.
  $effect(() => {
    if (!target || !body || !box || !content) {
      place = null;
      onroom(0);
      return;
    }
    const at = target.anchor.getBoundingClientRect();
    const area = content.getBoundingClientRect();
    const { offsetWidth: width, offsetHeight: height } = box;
    const x = at.left + at.width / 2 - width / 2;
    const below = at.bottom + EDGE;
    const above = at.top - EDGE - height;
    const lowest = area.bottom - EDGE - height;
    let y = below;
    if (target.mark && above >= EDGE) y = above;
    else if (below > lowest) {
      if (above >= EDGE && !(target.below && !pastScreen(below + height))) y = above;
      // Room below the widget is no use past the bottom of the screen:
      // cover part of the widget instead.
      else if (pastScreen(below + height) && area.height >= height) y = Math.max(0, lowest);
    }
    place = {
      x: Math.round(Math.max(EDGE, Math.min(x, area.right - EDGE - width))),
      y: Math.round(y),
    };
    onroom(y > lowest ? Math.ceil(y + height + EDGE) : 0);
  });

  function pastScreen(bottom: number) {
    const top = (screen as Screen & { availTop?: number }).availTop ?? 0;
    return window.screenY + bottom > top + screen.availHeight;
  }

  // Gone with the page's view: give the room back.
  $effect(() => () => onroom(0));
</script>

{#if body}
  <div
    class="tooltip"
    aria-hidden="true"
    bind:this={box}
    style:left="{place?.x ?? 0}px"
    style:top="{place?.y ?? 0}px"
    style:visibility={place ? null : "hidden"}
  >
    {#if body.heading}
      <div class="heading">{body.heading}</div>
    {/if}
    {#if body.rows}
      <div class="rows">
        {#each body.rows as row, i (i)}
          <span class={["swatch", row.swatch]} style:background={row.color}></span>
          <span class="label">{row.label}</span>
          <span class="value">{row.value}</span>
        {/each}
      </div>
    {/if}
    {#if body.text}<div class={["text", { muted: body.rows }]}>{body.text}</div>{/if}
  </div>
{/if}

<style>
  .tooltip {
    position: fixed;
    z-index: 20;
    box-sizing: border-box;
    width: max-content;
    max-width: 284px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 6px 9px;
    border-radius: 8px;
    border: 1px solid rgba(255, 255, 255, 0.12);
    background: var(--bg-opaque);
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.4);
    font-size: 11px;
    line-height: 1.35;
    pointer-events: none;
  }
  .heading {
    font-weight: 600;
    white-space: nowrap;
  }
  .muted {
    color: var(--muted);
  }
  .rows {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    align-items: center;
    gap: 3px 7px;
    white-space: nowrap;
  }
  .label {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .value {
    padding-left: 8px;
    text-align: right;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .text {
    white-space: pre-line;
    overflow-wrap: anywhere;
  }
  /* A tooltip with rows is as wide as its rows; the footnote wraps to that. */
  .rows + .text {
    width: 0;
    min-width: 100%;
  }

  /* Swatches: a piece of the usage bar each, drawn as in UsageBar. */
  .swatch {
    position: relative;
    width: 15px;
    height: 6px;
    border-radius: 2px;
    overflow: hidden;
  }
  .normal { background: var(--ok); }
  .warning { background: var(--warn); }
  .critical { background: var(--crit); }
  .trend {
    opacity: var(--trend-opacity);
  }
  .session-rest {
    background: var(--text);
    opacity: var(--session-rest-opacity);
  }
  .lost {
    background: var(--lost-hatch);
    opacity: 0.7;
  }
  .pace {
    width: 2px;
    height: 8px;
    border-radius: 0;
    justify-self: center;
    background: var(--text);
    opacity: 0.7;
  }
  .line {
    height: 2px;
    border-radius: 1px;
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--muted);
  }
  .dot.busy { background: var(--ok); }
  .dot.waiting { background: var(--warn); }
</style>
