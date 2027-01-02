// Custom tooltips for the full widget, drawn by Tooltip.svelte (one per page).
import type { Attachment } from "svelte/attachments";
import type { Level } from "#lib/format.ts";

/** What a legend row's swatch looks like: a usage bar layer or a session dot. */
export type Swatch =
  | `fill ${Level}`
  | `trend ${Level}`
  | "session-rest"
  | "pace"
  | "lost"
  | "dot busy"
  | "dot waiting"
  | "dot idle"
  /** Chart marks, in the row's `color`; "none" keeps the column empty. */
  | "block"
  | "line"
  | "none";

export interface TipRow {
  swatch: Swatch;
  color?: string;
  label: string;
  value: string;
}

export interface Tip {
  heading?: string;
  rows?: TipRow[];
  /** Plain text; under the rows, it's a muted footnote. `\n` breaks lines. */
  text?: string;
}

interface Target {
  anchor: Element;
  content: () => Tip | null;
  /** A chart mark: opens at once, above it if there's room. */
  mark: boolean;
  /** Stays below, growing the window if needed, so it doesn't cover what's above. */
  below: boolean;
}

/** Delay before the first tooltip, so passing over doesn't flash one. */
const OPEN_MS = 350;
/** Lingers this long, so the gaps between chart cells don't make it blink. */
const CLOSE_MS = 80;

/** Hovered elements with a tooltip, outermost first. */
let hovered: Target[] = [];
let shown = $state.raw<Target | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;

/** The tooltip to draw now: the innermost hovered element's, or the last
 *  one's just after leaving it. */
export const shownTip = () => shown;

function update() {
  clearTimeout(timer);
  const next = hovered.at(-1) ?? null;
  // Moving between elements while one is open switches at once.
  if (next && (shown || next.mark)) show(next);
  else if (next || shown) timer = setTimeout(() => show(next), next ? OPEN_MS : CLOSE_MS);
}

/** Opens `next`'s tooltip and marks its element, which app.css highlights. */
function show(next: Target | null) {
  shown?.anchor.removeAttribute("data-tip-open");
  if (next?.content()) next.anchor.setAttribute("data-tip-open", "");
  shown = next;
}

/** Hides the tooltip until the pointer enters another element (click, drag). */
function dismiss() {
  hovered = [];
  clearTimeout(timer);
  show(null);
}

/** Shows a tooltip while the element is hovered: `{@attach tip(() => …)}`.
 *  The content is read while it's open, so it stays current; null shows none. */
export function tip(content: () => Tip | null, { mark = false, below = false } = {}): Attachment {
  return (anchor) => {
    const target = { anchor, content, mark, below };
    const leave = () => {
      if (!hovered.includes(target)) return;
      hovered = hovered.filter((t) => t !== target);
      update();
    };
    const enter = () => {
      hovered = [...hovered.filter((t) => t !== target), target];
      update();
    };
    anchor.addEventListener("pointerenter", enter);
    anchor.addEventListener("pointerleave", leave);
    anchor.addEventListener("pointerdown", dismiss);
    return () => {
      anchor.removeEventListener("pointerenter", enter);
      anchor.removeEventListener("pointerleave", leave);
      anchor.removeEventListener("pointerdown", dismiss);
      leave();
      // Gone from the page: nothing to linger on.
      if (shown === target) show(hovered.at(-1) ?? null);
    };
  };
}
