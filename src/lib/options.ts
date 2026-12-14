// Choices shared by the widget's menus and the Settings window.

/** Auto-refresh intervals offered (Rust accepts 30 s – 30 min, so an older
 *  saved 30 s or 1 min still works and shows as a custom value in Settings). */
export const INTERVALS = [
  { secs: 120, label: "2 minutes" },
  { secs: 300, label: "5 minutes" },
  { secs: 600, label: "10 minutes" },
  { secs: 1800, label: "30 minutes" },
];
