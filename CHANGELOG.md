# Changelog

Notable changes per release, newest first. Keep entries short: the app's Settings window shows the newest release's list as-is (older releases stay here only).

Format: a `## [x.y.z] - YYYY-MM-DD` heading per release, then `- ` bullets in plain text (the app shows them as-is, without Markdown). An `## [Unreleased]` section is allowed and is skipped by the app.

## [0.1.0] - 2026-12-09

- Widget showing each account's 5-hour session and weekly usage, with a burn trend and an estimate of when you'd run out
- Multiple accounts: detected from ~/.claude and ~/.claude-*, or added as folders; labels and hiding in Settings
- Live Claude Code session counts per account (working / idle)
- Mini mode and auto-minimise (collapse idle accounts or minimise the widget when no session is working; paused while hovered)
- Tray icon with per-account usage, always on top and start at login
- Notifications when Claude finishes or a limit resets: ntfy, Apprise, desktop popups and sounds
- Local usage history (SQLite)
- Update notification for new GitHub releases
