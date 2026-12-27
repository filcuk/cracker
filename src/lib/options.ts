// Choices shared by the widget's menus and the Settings window.

/** Auto-refresh intervals offered (Rust accepts 1 – 30 min, so an older
 *  saved 1 min still works and shows as a custom value in Settings). */
export const INTERVALS = [
  { secs: 120, label: "2 minutes", short: "2 min" },
  { secs: 180, label: "3 minutes", short: "3 min" },
  { secs: 300, label: "5 minutes", short: "5 min" },
  { secs: 600, label: "10 minutes", short: "10 min" },
  { secs: 1800, label: "30 minutes", short: "30 min" },
];
