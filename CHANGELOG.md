# Changelog

Notable changes per release, newest first. Keep entries short: the app's Settings window shows the newest release's list as-is (older releases stay here only).

Format: a `## [x.y.z] - YYYY-MM-DD` heading per release, then `- ` bullets in plain text (the app shows them as-is, without Markdown). An `## [Unreleased]` section is allowed and is skipped by the app.

## [Unreleased]

- Settings that fail to save now say which setting was wrong
- Save errors float at the top of the Settings window
- New defaults for new installs: keep on top and auto-minimise on, refresh every 2 minutes, minimise after 30 seconds and collapse idle accounts after 15, solid background, usage and session history off (saved settings are kept)
- Auto-minimise moved from the wand button to a hover menu on the minimise button
- Hover the refresh button to change the refresh interval or turn auto-refresh off
- Keep on top can be set to only while a Claude Code session is working (pin hover menu, tray, Settings)
- Settings picks the window mode in one control (Full, Mini, Auto-collapse, Auto-minimise) with an animated preview on hover; keep on top, sound and refresh interval are button rows too, and the anchor is picked on an outline of the widget
- Settings has a tab per section and a fixed width; update checks and what's new are at the bottom of General
- Account cards count sessions waiting for your input (permission prompt or question) separately: working · waiting · idle
- New alert: Claude needs input, when a session is waiting on a permission prompt or question (no more "Claude finished" for those)
- Accounts with a session waiting for you get an orange outline and stay expanded, like working ones
- After a rate limit, refreshes stay spaced out for a while instead of going straight back to full speed; the shortest refresh interval is now 1 minute
- Charts under the accounts (chart button next to the pin): tokens per day, a daily activity grid, busiest hours, weekly limit peaks, working and waiting time, top projects, tokens per 1% of the session limit and cache misses, switched by hovering the pills below
- Fixed Settings checkboxes, text fields and the refresh interval not saving ("invalid args" on Windows)

## [0.1.0] - 2026-12-09

- Initial
