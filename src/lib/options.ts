// Choices shared by the widget's menus and the Settings window.

/** Auto-refresh intervals (Rust clamps to 30 s – 30 min). */
export const INTERVALS = [
  { secs: 30, label: "30 seconds" },
  { secs: 60, label: "1 minute" },
  { secs: 120, label: "2 minutes" },
  { secs: 300, label: "5 minutes" },
  { secs: 600, label: "10 minutes" },
  { secs: 1800, label: "30 minutes" },
];
