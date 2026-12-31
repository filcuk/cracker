// Helpers shared by the widget's charts (hand-drawn SVG, see ChartsPanel).

/** Plot size inside the panel (the card's inner width). */
export const CHART_W = 260;
export const CHART_H = 112;

/** Weekday rows, shared by the calendar grid and the hour heatmap so their
 *  labels line up: label column width, the strip for hour/month labels,
 *  and the row height. */
export const ROW_LABEL_W = 26;
export const ROW_STRIP_H = 12;
export const ROW_H = (CHART_H - ROW_STRIP_H) / 7;
/** Calendar weeks (square cells, same pitch as the rows) that fit the width. */
export const CALENDAR_COLS = Math.floor((CHART_W - ROW_LABEL_W + 1) / ROW_H);

/** Axis label size (`.axis` in the charts) and the gap to the plot. */
const AXIS_PX = 9;
const AXIS_GAP = 4;

let measure: CanvasRenderingContext2D | null | undefined;

/** Rendered width of an axis label, measured with the widget's font
 *  (an estimate per character if there's no canvas). */
export function textWidth(text: string): number {
  if (measure === undefined) {
    measure = document.createElement("canvas").getContext("2d");
    if (measure) measure.font = `${AXIS_PX}px ${getComputedStyle(document.body).fontFamily}`;
  }
  return measure ? measure.measureText(text).width : text.length * AXIS_PX * 0.6;
}

/** Margin for a y axis: its widest label plus the gap (and 1px slack for
 *  tabular digits, which the canvas measures proportionally). */
export const axisWidth = (labels: string[]) =>
  Math.ceil(Math.max(0, ...labels.map(textWidth))) + AXIS_GAP + 1;

/** Centre for an x-axis label at `x`, moved in so it stays within `lo`–`hi`. */
export function fitLabel(x: number, text: string, lo = 0, hi = CHART_W): number {
  const half = textWidth(text) / 2;
  return Math.min(hi - half, Math.max(lo + half, x));
}

/** Line colours for per-account series, in snapshot order. */
export const SERIES = ["#4fa3f7", "#c08cf2", "#4fc9a8", "#f07fb0", "#e8d45a"];

export const WEEKDAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/** "950", "12k", "1.2M", "3.4B". */
export function formatTokens(n: number): string {
  const units: [number, string][] = [
    [1e9, "B"],
    [1e6, "M"],
    [1e3, "k"],
  ];
  for (const [size, unit] of units) {
    if (Math.abs(n) >= size) {
      const v = n / size;
      return `${v >= 10 ? Math.round(v) : Math.round(v * 10) / 10}${unit}`;
    }
  }
  return String(Math.round(n));
}

/** A round axis maximum at or above `max` (1, 2 or 5 × 10ⁿ). */
export function niceMax(max: number): number {
  if (!(max > 0)) return 1;
  const exp = 10 ** Math.floor(Math.log10(max));
  const f = max / exp;
  return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * exp;
}

/** A local `YYYY-MM-DD` as a Date at local midnight. */
export function parseDay(day: string): Date {
  const [y, m, d] = day.split("-").map(Number);
  return new Date(y, m - 1, d);
}

/** "14 Dec". */
export const formatDay = (day: string | Date) =>
  (typeof day === "string" ? parseDay(day) : day).toLocaleDateString(undefined, {
    day: "numeric",
    month: "short",
  });

/** Intensity step for heatmap cells: 0 for none, else 1–4 by share of `max`. */
export function step(value: number, max: number): number {
  if (value <= 0 || max <= 0) return 0;
  return Math.min(4, Math.max(1, Math.ceil((value / max) * 4)));
}

/** Fill opacity per `step`. */
export const STEP_OPACITY = [0, 0.3, 0.5, 0.75, 1];
