# Design

## Data source

- Usage figures come from `GET https://api.anthropic.com/api/oauth/usage`, with headers `Authorization: Bearer <accessToken>` and `anthropic-beta: oauth-2025-04-20`.
  - This endpoint is **undocumented**, so parsing is **lenient**: every field is optional and unknown fields are ignored. A missing figure shows as "n/a" and never crashes the app.
  - Fields used: `five_hour` and `seven_day`, each `{ utilization, resets_at }`.
  - Any other top-level field shaped like a window (e.g. `seven_day_opus`) is kept as an *extra window* for the history only (not shown or cached). Each top-level field we don't show is logged once per run, by name only, so new fields get noticed.
- **An account is a Claude config folder.** The default is `~/.claude`; others are set via `CLAUDE_CONFIG_DIR`.
  - Token: `<dir>/.credentials.json` → `claudeAiOauth.accessToken`, `claudeAiOauth.expiresAt` (ms epoch).
  - Plan: same file, `claudeAiOauth.subscriptionType` (`pro`, `max`, …) plus the Max tier from `rateLimitTier` (`…_max_5x`/`…_max_20x`), shown as e.g. "Pro" or "Max 5x" after the account label (`· Pro`). Undocumented, so unknown values are shown capitalised and a missing one shows nothing. Read every poll pass (not only when a fetch is due), so it shows right after start.
  - Label: `oauthAccount.emailAddress` from `.claude.json`. For the default folder that file is `~/.claude.json`; for other folders it's `<dir>/.claude.json`. The user can override the label.
  - Live sessions: `<dir>/sessions/<pid>.json`, written by Claude Code per running session (undocumented; parsed leniently). `status` `busy` counts as working, anything else as idle. Files of dead processes are skipped: on Linux `/proc/<pid>/stat` must exist and its start time must match `procStart` (guards against PID reuse); on Windows the process must be running. Counted on every poll and re-counted every 5s in between (`poller::tick`), which emits `usage-updated` only when a count changed. Not in demo mode.
  - Transcripts: `<dir>/projects/<project>/**/*.jsonl`, one JSON object per line, written by Claude Code (undocumented; parsed leniently). Read only, for token usage in the history (see *Usage history*); only counts and a few labels are kept, never message content.
  - Discovery: `~/.claude` and `~/.claude-*` folders that contain `.credentials.json`, plus folders the user adds.

## Demo mode

`CRACKER_DEMO=<file.json>` replaces real accounts with dummy ones, for UI testing and screenshots (format in DEVELOPMENT.md). It's handled entirely in the poller (`demo.rs`): no credentials, network or cache, so it can't leak or overwrite real data. The frontend doesn't know about it. Times are relative to load so screenshots are reproducible.

## Never refresh tokens

The refresh token is single-use: refreshing it ourselves would log Claude Code out. So cracker only ever **reads** the credentials:

- Re-read `.credentials.json` on every poll, to pick up tokens Claude Code has refreshed.
- If `expiresAt` is in the past or the API returns 401, mark the account **stale** and skip the call.
- Never write to any Claude config file.

## Polling

- The default interval is 60s and can be changed in Settings.
- Back off exponentially on 429 or other errors (capped). **Network errors** (DNS, connection, timeout; typical right after waking from sleep) first retry after 15s, twice, before the normal backoff starts; they don't reach the server, so this can't add to rate limiting. While an account is backing off, its next fetch is when the backoff ends, even if that's sooner than an interval. Show the last good figures with a "last updated" hint rather than blanking them.
- **One fetch per interval per account.** Each account remembers its last request to the endpoint (`fetched_at`, successful or not). It's fetched again only once that's an interval old and any backoff has ended. This holds for every automatic poll: the timer, startup, and settings changes (which re-poll but only fetch accounts that are due or new). The poll loop sleeps until the next account is due (at most one interval). Due times are wall-clock, and the loop's timer doesn't count suspended time (Linux), so the shared 5s background tick (which also re-counts sessions) checks the wall clock too and wakes the loop when its pass is due. After a resume, a due poll runs within 5s instead of finishing the rest of its timer.
- **Next-fetch ring:** each snapshot carries `nextFetch` (`from`: last fetch of the account due first, `at`: when it's due; `null` if none was fetched yet). The widget's ↻ button shows a `CountdownRing` filling over that window (started part-way in, so it's right after a restart), hidden while a refresh is spinning. Same component as the auto-minimise ring. The ↻ glyph and ring turn amber (`--warn`) when any account's last fetch was rate limited (`rateLimited`, set by the poller and restored from the cache) and red (`--crit`) when any failed otherwise (network, server, bad response or unreadable credentials; `status: error` without `rateLimited`); red wins. The tooltip says which, and adds the time to the next fetch (`Next refresh in 1m 20s (14:32)`, or `due now` once `at` has passed), computed on `mouseenter` since native tooltips read `title` when they open. Stale logins and logged-out accounts don't colour it.
- **Manual *Refresh* always fetches**, ignoring the interval and any backoff (including a 429's `Retry-After`). It's the only exception; it's a deliberate user action.
- **Cache across restarts:** the last good figures and fetch timing (`fetched_at`, `retry_at`, failures, rate limited) are saved per account to `<app cache dir>/usage.json` (Linux `~/.cache/net.filcuk.cracker/`, Windows `%LOCALAPPDATA%\net.filcuk.cracker\`), only when they change. No tokens.
  - On start they're shown straight away with status `cached`, and the timing rules above carry over, so restarting (e.g. during development) doesn't fetch again before an interval has passed and can't skip a rate-limit wait. Cache files from before `fetched_at` use `updatedAt` instead.

## Usage history

- **SQLite** (`rusqlite`, bundled so there's no system dependency) at `<app data dir>/history.sqlite3`. Owned by `history.rs`; nothing reads it yet, it's collected for future charts.
- **One row per successful fetch per account** (recorded by the poll loop for accounts that reached `ok` in that pass): `account` (id = folder path), `fetched_at`, `session_percent`, `session_resets_at`, `week_percent`, `week_resets_at`. Times are Unix ms UTC; a missing window is `NULL`. No tokens, labels or emails (the account id is a local folder path).
- **Extra windows:** `usage_windows` gets one row per extra window per fetch: `account`, `fetched_at`, `kind` (the response field name), `percent`, `resets_at`.
- **Window peaks:** `window_peaks` gets the highest % a window reached once it has reset: `account`, `kind` (`session`, `week` or an extra window's name), `resets_at` (when that window ended), `peak_percent`, `recorded_at`. A window has reset when its `resets_at` moves on by more than 60s (the endpoint's reset times jitter by fractions of a second). The open window per account and kind is kept in memory and, after a restart, picked up again from the last recorded rows. It only knows the % seen at fetches, so a peak between two fetches can be missed.
- **Fetch outcomes:** `fetches` gets one row per request to the usage endpoint: `account`, `at`, `outcome` (`ok`, `rate_limited`, `unauthorized`, `http`, `network`, `parse`), `http_status` (429 or the error status), `retry_after_secs` (the server's `Retry-After`). A request skipped because the token's `expiresAt` has passed is `expired`, written once until another outcome follows (not every pass).
- **Plan changes:** `plans` gets the raw `subscriptionType` and `rateLimitTier` from the credentials (`account`, `at`, `subscription_type`, `rate_limit_tier`), read every pass and written only when they differ from the account's last row (also across restarts). A logged-out account writes nothing.
- **Session activity:** `session_counts` gets an account's working and idle Claude Code sessions (`account`, `at`, `active`, `idle`) whenever they change, from the poll loop and the 5s tick (never in demo mode). The last counts are kept in memory, so the first counts after a start (or after turning *Track sessions* back on) are always written, which also marks the gap.
- **Token usage:** `tokens` gets one row per API message from each shown account's transcripts: `account`, `message_id`, `at`, `session_id`, `project` (folder name under `projects/`), `model`, `sidechain` (subagent), `input`, `output`, `thinking`, `cache_read`, `cache_write_5m`, `cache_write_1h` (without the 5m/1h split, all cache writes count as 5m), `web_search`, `web_fetch`, `service_tier`, `speed`. Undocumented format, so every field is optional (counts default to 0) and lines without an `assistant` type, message id, timestamp or `usage` are skipped.
  - One message is split over several lines (one per content block) that repeat its usage, so rows are keyed by `(account, message_id)` and an upsert keeps the larger of each count.
  - Read incrementally: `transcript_files` stores the byte offset read per file, and only complete lines are read (a line still being written waits for the next scan). A file smaller than its offset was replaced and is read again from the start; the upsert makes re-reading harmless. Rows and the new offset are written in one transaction per file.
  - Scanned on a blocking thread after each poll pass (not in demo mode), one scan at a time. The first scan backfills existing transcripts within the retention period; lines older than that are skipped.
- **Tracking toggles:** `trackUsage` (figures from the usage endpoint and credentials: `usage`, `usage_windows`, `window_peaks`, `fetches`, `plans`) and `trackSessions` (local Claude Code session data: `session_counts`, `tokens`), both on by default. Turning one off stops recording that group; what's already recorded stays until retention prunes it. `History::set_tracking` applies them at start and on change.
- **Retention:** `historyRetentionDays` (default 90, max 36 500; 0 = forever). Rows older than that are deleted on start, after every insert and when the setting changes (`window_peaks` by `resets_at`, `fetches`, `plans`, `session_counts` and `tokens` by `at`, the others by `fetched_at`). Each account's latest `plans` row is kept, since it's still the current plan.
- **Schema changes:** current version 2 (v2 only added tables, which are created on an older file). Bump `SCHEMA_VERSION` (stored in `PRAGMA user_version`) and migrate from the old version in `open_db`. Add columns rather than changing meaning, so old rows stay readable.
- If the database can't be opened, history is skipped with a warning; the app works as normal.

## Settings

- Stored as JSON at `<app config dir>/settings.json`. On Linux that's `~/.config/net.filcuk.cracker/`; on Windows, `%APPDATA%\net.filcuk.cracker\`.
  - Written by Rust only, through a temp file plus rename so a crash can't leave a half-written file.
  - A missing or invalid file means defaults; unknown fields are ignored.
  - We use a plain file rather than `tauri-plugin-store`: the frontend never touches it directly, so the plugin adds nothing.
- **All changes go through `settings::update`**: it cleans up the values, saves, applies only what changed (always on top, mini mode, poll config) and emits `settings-changed`. The widget's **pin** button and the tray item use it too, so they persist.
- Saved: manual folders, label overrides, hidden accounts (by folder path), poll interval (30s–1h), always on top, mini mode, auto-minimise level and its two delays, history retention, the two history tracking toggles, background transparency, and notifications (channels, per-event choices, thresholds).
- **Start at login** isn't stored. It's read from and written to the OS by `tauri-plugin-autostart` (Linux `~/.config/autostart`, Windows registry), and it registers whichever binary is running.
- Widget **position** is saved by `tauri-plugin-window-state` (position only; its size follows the content). It's saved 0.5s after the widget stops moving (so a killed process, e.g. a dev restart or logout, keeps it), when the widget is hidden, and on exit.
- The settings window opens on demand (`settings_ui::open`). Commands that create windows are `async`, because creating a window from a sync command can deadlock on Windows.

## Notifications

Owned by `notify.rs`; settings under `notifications` in `settings.json`.

- **Events:**
  - **Claude finished:** an account's working session count (`sessions.active`) drops, i.e. a Claude Code turn ended (session went idle or closed). One alert per account per drop. Not on the first snapshot after start.
  - **Session reset / Weekly reset:** when a window reaches its threshold (`sessionResetPercent` / `weekResetPercent`, default 90, 1–100), a reminder is armed for its `resets_at` and fires once when that time passes, with the highest % seen. Reset times within 60s are the same window (jitter, as in the history). A 5s wall-clock check fires it, so a reset during sleep is announced right after resume. If the threshold is raised before the reset, the reminder is dropped. Armed reminders are kept in memory only: they're re-armed from the cached figures after a restart, but a reset that passed while the app wasn't running isn't announced.
- **Detection** hooks into `poller::publish` (every published snapshot, demo mode included) and is pure logic (`Tracker`), unit-tested without I/O.
- **Channels**, chosen per event (all off by default; an unconfigured channel is skipped):
  - **ntfy:** JSON publish to the server root (`{ topic, title, message }`, so labels can be any UTF-8), optional `Authorization: Bearer <token>`. Server defaults to `https://ntfy.sh`.
  - **Apprise API:** `POST <url>` with `{ title, body, type }` (`info` for finished, `success` for resets), plus `urls` when set (stateless `/notify`). The URL can be a saved-config endpoint (`/notify/<key>`).
  - **Desktop:** native popup via `tauri-plugin-notification`, called from Rust only (no webview capability). Linux: D-Bus notification service; Windows: toast. The plugin shows it in the background and drops display errors, so *Send test* can't tell if no notification service is running.
  - **Sound:** Rust emits `play-sound` (payload: the sound settings) to the widget window, which plays it with HTML `Audio` (the widget exists while hidden). One sound per batch of events. Bundled sounds are `static/sounds/<id>.mp3`, listed in `#lib/sound.ts` (supplied by the maintainer). A custom file is read by `read_custom_sound`, which only returns the file saved in settings (max 10 MB), so the webview can't read arbitrary files and no asset protocol is needed. Settings' *Play* plays it in the Settings window, so errors show there. Volume 0–100. Playing in the webview avoids a native audio dependency (ALSA headers on Linux); on Linux it relies on WebKitGTK's GStreamer having an mp3 decoder. The widget window passes `--autoplay-policy=no-user-gesture-required` to WebView2 (with Tauri's default flags) so Windows doesn't block audio without a click.
- Sending is spawned and never blocks polling. Failures are logged by channel, without URLs or tokens (`reqwest::Error::without_url`). *Send test* (`test_notification`: ntfy, Apprise, desktop) returns the error to Settings.
- **Privacy:** messages carry the account label, which defaults to the email address, to whichever server is configured. ntfy.sh topics are public: use a hard-to-guess topic or a token. The ntfy token and Apprise URLs are stored in `settings.json` in plain text (they're the user's own, not Claude credentials).

## Security

- Tokens stay in Rust. They're never sent to the webview, logged or saved anywhere by cracker.
- Webview capabilities are kept to what each window needs.

## Platform behaviour

- **Linux tray** (AppIndicator) doesn't send click events, only the menu. So:
  - All usage figures are shown as text items in the menu.
  - *Show/Hide widget* is a menu item.
  - Left click toggles the widget only where the platform supports it (Windows).
- The tray tooltip is reliable only on Windows. Don't rely on it for information.
- **Tray menu updates:**
  - The menu is rebuilt after each poll, but only when its content changed, because rebuilding closes an open menu on some platforms.
  - Updates always run on the main thread (`tray::refresh`). This avoids a deadlock between the tray lock and menu building.
  - Widget visibility and *always on top* are tracked in `WidgetState`, not queried from the window, because the platform reports stale values right after show/hide.
- **Single instance:** launching the app again shows the existing widget instead of starting a second copy.
- **Widget window:** frameless, transparent, hidden from the taskbar, draggable from anywhere except its buttons (the drag starts after the mouse moves 4px with the button held, so plain clicks still reach clickable cards), and its height fits its content. Closing it hides it; the app quits only from the tray.
  - The window is `resizable: true` on purpose: on Linux, a non-resizable window has its size locked, which stops the content-fit resize from working. Instead, after each content fit the widget sets its min and max size to the new size, so it can't be resized by the user.
  - On Linux, `main.rs` sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` (unless you've set it yourself), because WebKitGTK's DMA-BUF renderer draws transparent windows wrongly.
- Window position, *always on top* and *mini mode* persist across restarts. On Wayland, placement may be ignored by the compositor; that's accepted.

## UI

- Widget card per account, stacked vertically:
  - **Header:** label on the left, `sessions <working> / <idle>` right-aligned (highlighted while any session is working; tooltip explains). Only sessions on this computer.
  - **Session:** bar + % + reset time (local `HH:MM`, plus the date if it isn't today).
  - **Week:** bar + % + time left (`3d 4h left`, then `5h left` / `40m left`).
- **Not live:** figures that didn't come from the latest poll (`cached`, rate limited/error, stale) are washed out (lower opacity and saturation on bars, % values and mini rings) and get a relative age note such as `5 minutes ago` (`timeAgo`: just now / minutes / hours / days, refreshed with the widget's 30s clock), with the exact time in its tooltip (the ring tooltip shows both). The tray menu keeps `as of HH:MM`: it's only rebuilt on each poll, so a relative age there could be stale by an interval. Accounts with no data yet show only their status message.
- Times refresh every 30s without waiting for a poll.
- **Transparency** (Settings only, default on): when off, the widget's background is opaque. The window itself stays transparent, so the rounded corners still work. The widget reads it via `get_settings` and follows `settings-changed`.
- **Mini mode:** one line with a ring per account showing session usage only (plus its burn trend), % in the middle, or the reset time once the session is at 100%. The account label is in the tooltip only. The window fits both width and height to its content. Toggled like *always on top* (widget button, tray, settings) and tracked in `WidgetState`. Switching animates in the widget only: the view fades out (80ms linear), swaps while invisible, the window is resized to the new view and the fade-in (80ms linear) waits for that resize, so the window never repaints mid-fade. Animating the native window size isn't smooth on Linux. It's a pure fade: a scale made small text (the ring %) re-rasterise when it finished, which showed as a shutter-like flicker; `main` also keeps `will-change: opacity` so its layer isn't dropped at the end. Respects `prefers-reduced-motion`.
- **Collapse delay vs auto-minimise delay:** independent (both 0–300s). With `mini`, a collapse delay not shorter than the minimise delay is simply never seen: the widget goes mini first. Older settings files are migrated on read: `autoMini: true/false` → `autoMode: mini/off`, `collapseIdleDelaySecs: null` ("never") → 300.
- **Auto-minimise** (`autoMode`: `off`, `collapse` = collapse idle accounts only, `mini` = collapse and minimise; in Settings an *Auto-minimise* picker plus *Minimise after* and *Collapse idle accounts after*). Clicking the widget's wand toggles `mini` ↔ `off` (from `collapse` it goes to `mini`); hovering it (or keyboard focus, `:focus-visible` so a mouse click doesn't pin it open) drops a vertical pill headed *Auto-minimise* with labelled *Collapse accounts* and *Minimise* items (current level highlighted, clicking it again sets `off`). The wand and the items have no `title`: native tooltips open below the pointer, covering the menu, and their position can't be set (an HTML tooltip above the wand would be clipped by the window edge), so the labels carry the explanation. The pill opens after 150ms and lingers ~200ms on leave; the window is fitted to a transparent `.frame` around `main` (not `main` itself), and while the menu is open the frame gets a `min-height` (118px) so the menu isn't clipped when the content is short; the extra window area is transparent, so the widget's background doesn't stretch. The rest of this entry is about `mini`: every published snapshot reports whether any shown account has a working session (`active > 0`; idle ones don't count) to `widget::on_sessions`. Only changes act: the last working session going idle or ending switches to mini, one starting work switches to full, so a manual toggle holds until the next change. Turning it on applies the current state right away. Lives in Rust so it works while the widget is hidden.
  - **Delay** (`autoMiniDelaySecs`, 0–300s, default 10s): going mini waits this long after a working session stops; going full is immediate. It doesn't apply on the first count after start or when the toggle is turned on (no session just ended). Any session change, toggle or mini-mode change (widget button, tray or Settings, via `settings::apply_changes`) cancels a pending minimise, so switching to the full view by hand during the countdown sticks (generation counter, like the position save). While it's pending, Rust emits `auto-mini-pending` (`{ ms, elapsedMs, paused }`, then `null`) and the wand shows a ring that fills over that time.
  - **Paused while hovered:** the widget reports pointer enter/leave (`set_hovered`; also on `mousemove`, after each full/mini resize via `:hover`, and reset when the widget is hidden) and `widget::Countdown` keeps the time left: entering pauses it (the running timer is dropped by bumping the generation, the ring freezes), leaving resumes it with the rest. A countdown that starts while hovered starts paused, and with an *Immediately* delay the switch waits until the pointer leaves. Going full is never delayed.
- Bar colour thresholds: normal < 70% ≤ warning < 90% ≤ critical.
- **Version and changelog:** the widget title shows `Cracker v<version>` from `getVersion()` (`tauri.conf.json`). The Settings window ends with "What's new in v<version>": the bullets of the newest `## [x.y.z]` section of `CHANGELOG.md`, bundled at build time (`#lib/changelog.ts`). Older releases stay in the file and aren't shown in the app.
- **Collapsed idle accounts:** with `autoMode` `collapse` or `mini`, the full view collapses each account with no working session (`sessions.active === 0`), after the *Collapse idle accounts after* delay (`collapseIdleDelaySecs`, default 0 = immediately; per-account timer in the widget that starts when the account stops working, not on startup), to one line: label · plan, the session reset time (`resets 14:30`, muted, as on the full rows; omitted when unknown) and the session % (rolling). The label truncates first. Session counts, bars and the note are hidden; the note (status, age, exact time) moves to the card's tooltip and not-live dimming still applies. Working accounts show in full. Clicking (or Enter/Space on) a collapsed card expands it and clicking again collapses it; that choice holds until the account starts or stops working, when the automatic state takes over again (kept in the widget only, not saved). The window refits to the content as accounts expand and collapse.
- **Working sessions:** an account card gets a 1px `--ok` (blue) outline while any of its Claude Code sessions is working (`sessions.active > 0`), matching the blue session count. Drawn as an inset `box-shadow` so it doesn't shift the layout. Full view only.
- **Usage row:** label on the left; the detail text (reset time, time left or `out ~HH:MM`) right-aligned next to the % at the far right. The % has a fixed width so values line up across rows. The session bar sits below its row and the week bar above its row (`barAbove`), so the two bars sit together in the middle of the card, 4px apart (closer than the card's 8px row gap).
- **Rolling numbers:** percentages (usage rows and mini rings) use `RollingText`: each changed character slides out and its replacement slides in (300ms ease-out), upwards when the value rises and downwards when it falls; unchanged characters stay still. Characters are keyed by position from the right so 9% → 10% keeps the units in place. No animation on first render (e.g. after a mode switch) or with `prefers-reduced-motion`. A visually hidden copy of the text is what screen readers get.
- **Burn trend:** a translucent layer under each bar shows the usage projected at reset at the current average rate.
  - The API gives only the reset time, so window lengths are fixed: 5h (session) and 7d (week). Elapsed share = `1 − (resetsAt − now) / length`; projection = `percent / elapsed`, capped at 100%.
  - Hidden for the first 10% of a window (too noisy) and at 0% usage. Coloured by the projected level.
  - Because the projection is capped at 100%, it can't show *how far* ahead of pace you are. Two extras cover that:
    - An **even-pace tick** at the elapsed share of the window. Fill past it = burning faster than the window allows; the gap shows by how much. Always shown when the reset time is known.
    - When the projection runs out before the reset, the row's detail text becomes `out ~HH:MM` (warning colour) instead of the reset time / time left; the reset time stays in the tooltip.
- Icons and images: supplied by the maintainer only. Never generate or borrow artwork.
  - App icon: `assets/icon.svg` is the single source for the window/app icon and the tray icon (the tray uses the default window icon). The widget itself doesn't show it. Don't edit the generated PNGs or the plain SVG by hand; change `assets/icon-design.svg` and re-export (DEVELOPMENT.md).
  - Exception: small UI icons come from [Lucide](https://lucide.dev) (`@lucide/svelte`, ISC, credited in README), approved by the maintainer. Ask before adding another icon source.
