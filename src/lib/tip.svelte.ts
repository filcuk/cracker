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
  | "dot idle";

export interface TipRow {
  swatch: Swatch;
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
}

/** Delay before the first tooltip, so passing over doesn't flash one. */
const OPEN_MS = 350;

/** Hovered elements with a tooltip, outermost first. */
let hovered: Target[] = [];
let shown = $state.raw<Target | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;

/** The tooltip to draw now: the innermost hovered element's. */
export const shownTip = () => shown;

function update() {
  clearTimeout(timer);
  const next = hovered.at(-1) ?? null;
  // Moving between elements while one is open switches at once.
  if (shown || !next) show(next);
  else timer = setTimeout(() => show(next), OPEN_MS);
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
  update();
}

/** Shows a tooltip while the element is hovered: `{@attach tip(() => …)}`.
 *  The content is read while it's open, so it stays current; null shows none. */
export function tip(content: () => Tip | null): Attachment {
  return (anchor) => {
    const target = { anchor, content };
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
    };
  };
}
