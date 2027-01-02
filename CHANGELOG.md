# Changelog

Notable changes per release, newest first. Keep entries short: the app's Settings window shows the newest release's list as-is (older releases stay here only).

Format: a `## [x.y.z] - YYYY-MM-DD` heading per release, then `- ` bullets in plain text (the app shows them as-is, without Markdown). An `## [Unreleased]` section is allowed and is skipped by the app.

## [1.0.1] - 2027-01-02

- Tooltips in the widget have a new look: hovering a usage bar shows a legend of its colours and marks with their values, and highlights the bar it describes
- The Week bar shows, as a light segment, how much of the week using up the current session would take (an estimate; needs Track usage)
- Charts use the same tooltips, next to the bar, cell or dot you hover, instead of text in the title row
- Account warnings are shorter and always fit on one line; a login without a token just says Not authenticated
- Figures only fade once they're over 30 minutes old, not as soon as a refresh fails or is rate limited, and the note says when they were updated (Rate limited · updated 3 minutes ago)

## [1.0.0] - 2027-01-01

- The Week bar marks, with chevrons, the weekly usage you can't reach before it resets (an estimate from your history, allowing 8 hours of sleep a day; needs Track usage)
- Charts: click a chart's pill to keep it, hover values show at once in the title row, and legends highlight their line
- New charts: tokens per day by account with a 7-day average, tokens by model, and tokens per 1% by account and by model, with markers where it jumped (e.g. a limit change)
- The cache misses chart is gone; chart margins fit their labels, and the heatmap lines up with the calendar
- Figures from a refresh over 30 minutes ago fade and say how old they are (e.g. with auto-refresh off)
- A found account that logs out stays listed as Not logged in instead of disappearing
- Quit from the widget: hover the close button (for desktops without a tray icon)
- Accounts refresh at the same time, so several offline accounts no longer take turns timing out
- Clearer messages and timing: a refused login (HTTP 403) says No access to usage, and server wait times given as dates are honoured
- More reliable session counts on Windows, and transcripts rewritten by Claude Code are read again
- Demo mode shows sample charts

## [0.3.2] - 2026-12-27

- New logo: a cracked doughnut chart shaped like a C, in the app, the tray and the widget title

## [0.3.1] - 2026-12-27

- Keep on top no longer stops working after a while on Windows (Windows could drop it without telling the app; the widget now puts itself back on top within a few seconds)

## [0.3.0] - 2026-12-27

- Uses the usage figures Claude Code already saves, so Cracker asks the server less often and gets rate limited less
- The refresh ring shows a gap where each other account is refreshed, and fills up quickly when Claude Code brings new figures
- New 3-minute refresh interval, now the default for new installs (saved settings are kept)
- Usage rows say how early a limit runs out (out ~3 days early); the exact time is in the tooltip
- The Settings window opens centred on the widget's screen
- Expired or rejected logins now just say "Not authenticated"
- A working session's blue outline now always wins over a waiting one's orange
- Much lower CPU use while idle (the refresh ring redrew the widget every frame)

## [0.2.0] - 2026-12-14

- Charts under the accounts (chart button next to the pin): tokens per day, a daily activity grid, busiest hours, weekly limit peaks, working and waiting time, top projects, tokens per 1% of the session limit and cache misses
- Sessions waiting for your input (permission prompt or question) are counted separately, get an orange outline and their own alert: Claude needs input
- Keep on top can be set to only while a Claude Code session is working
- Hover menus on the pin, minimise and refresh buttons: keep-on-top mode, minimise now, auto-minimise level, refresh interval or auto-refresh off
- Settings has a tab per section, button rows for short choices, animated previews of the window modes and an anchor picker
- After a rate limit, refreshes stay spaced out for a while; the shortest refresh interval is now 1 minute
- New defaults for new installs (saved settings are kept); usage and session history are now opt-in
- Fixed some Settings not saving on Windows ("invalid args"); a failed save now names the setting

## [0.1.0] - 2026-12-09

- Initial
