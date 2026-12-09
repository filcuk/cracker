# TODO

Open work and things that still need checking. See [AGENTS.md](AGENTS.md#todo) for how to use this file.

## Verify

- [ ] **Windows build:** the app has never been built on Windows. Check that the first `ci.yml` run passes on `windows-latest`.
- [ ] **Windows behaviour:** run an installer from `release.yml` and check:
  - [ ] tray: left click shows/hides the widget, right click opens the menu, tooltip
  - [ ] widget: frameless, transparent, no taskbar entry, dragging, auto-height
  - [ ] *Always on top* and widget position survive a restart
  - [ ] *Start at login* (registry entry), folder picker, single instance
- [ ] **Settings window controls** (so far only checked by loading a seeded settings file):
  - [ ] edit and clear a label
  - [ ] Show/Hide an account
  - [ ] add a folder by typed path (with `~`) and by *Browse…*; adding a duplicate is rejected
  - [ ] remove an added folder (its label and hidden flag go too)
  - [ ] change the refresh interval
  - [ ] *Track usage* / *Track sessions* checkboxes save and survive a restart; with *Track usage* off, refreshes add no rows to `history.sqlite3`
  - [ ] *Keep on top* and *Start at login* checkboxes
- [ ] **Demo mode:** run `npm run demo` and check both accounts show (first ahead of pace with `out ~HH:MM`, second slightly behind), the session counts, and that *Refresh now* reloads the file. Also check on Windows (`scripts/demo.mjs` uses `shell: true` for `npm`).
- [ ] **Not-live styling:** check the faded bars/rings and age note (`5 minutes ago`, exact time on hover) look right for a `cached` account (quit, wait past the next refresh with the network off, start) and a rate-limited one, in full and mini mode.
- [x] **Fetch timing across restarts:** checked from `history.sqlite3` and the log on Linux: across many dev restarts and an interval change (120s → 60s), no account was fetched sooner than the interval (smallest per-account gap = 60s at a 60s interval).
  - [ ] still to check: *Refresh now* fetches straight away, even while rate limited
- [ ] **Restart within an interval:** let a refresh happen, quit, restart within the interval and check the figures show live (not faded, no age note) and the ↻ ring carries on; restart after the next refresh was due and check they're faded until it's fetched. Also after a failed or rate-limited fetch: faded straight away.
- [ ] **Poll after resume:** with a 2-minute interval, suspend the computer for longer than that and wake it; check the log shows a fetch within ~5s of resume (and on Windows: sleep/hibernate). If the network isn't back yet, check the log shows `network error …; retrying in 15s` and a successful fetch on the retry. Easy test: turn networking off, wait for a fetch to fail, turn it back on.
- [ ] **Version and changelog:** check the widget title reads `CRACKER v0.1.0` (lowercase v, lighter) and the Settings window ends with "What's new in v0.1.0" listing "Initial".
- [ ] **Refresh button colours:** in demo mode give an account `"status": "error", "rateLimited": true` and check ↻ and its ring go amber with the matching tooltip; without `rateLimited` they go red; with both kinds, red. Ideally also see a real 429 turn it amber.
- [ ] **Refresh tooltip:** hover ↻ and check the second line reads `Next refresh in …s (HH:MM)` and is right when hovered again later (it's computed on mouse enter); `due now` while a fetch is overdue; no line before the first fetch. Check the line break shows on Linux and Windows.
- [ ] **Next-fetch ring:** check the ring around ↻ fills up to each automatic fetch and restarts after it; after a restart it starts part-filled; *Refresh now* restarts it; it doesn't jump when session counts change; with an account rate limited it spans the longer wait.
- [ ] **Full/mini switch animation:** toggle mini mode from the widget, tray and auto-minimise; check the quick fade looks smooth, the window resize isn't visible, the widget doesn't change size or jump position, and rapid toggling ends in the right mode. Check the ring % no longer flickers when the switch ends. Check on Windows too.
- [x] **Usage history (Linux):** `history.sqlite3` has exactly one row per successful fetch (109 rows = 109 fetch lines in the log since it was added), 2 accounts, schema version 1; pruning and retention 0 are covered by unit tests.
  - [ ] schema v2 on real data: after a run, `PRAGMA user_version` is 2, the log has `usage response has field …` lines, `usage_windows` has rows if the response has extra windows, and `window_peaks` gets a `session` row after a 5-hour reset; `fetches` has one row per fetch line in the log (plus `expired` once while a login is expired); `plans` has one row per account; `session_counts` gets a row when a Claude Code session starts, goes busy/idle or ends
    - [x] `tokens` on Linux: matches an independent count of `~/.claude` transcripts (671 messages, 496 327 output tokens); 21 files tracked in `transcript_files`
  - [ ] `usage_windows` stays empty on these Pro accounts (all per-model windows `null`); check it fills on a Max account or once one is non-null
  - [ ] first transcript backfill on a long Claude Code history: check it doesn't stall the app (scan runs on a blocking thread) and how long it takes
  - [ ] Windows: file location (`%APPDATA%\net.filcuk.cracker\`) and the bundled SQLite building in CI
- [ ] **Rolling numbers:** in demo mode (`npm run demo`), edit the demo file's percentages and press *Refresh now*; check changed digits roll up on a rise and down on a drop, unchanged ones stay, 9% → 10% and 100% look right, baselines line up in the usage rows, and the mini ring % stays centred. Nothing should roll right after switching full/mini.
- [ ] **Plan after the account name:** check `· Pro` (or your plan) shows after each real account's label right after start, that a long label truncates while the plan stays, and ideally check a Max account shows its tier (`Max 5x`/`Max 20x`; the `rateLimitTier` values are guessed from the one seen locally, `default_claude_ai` on Pro).
- [ ] **Collapsed idle accounts:** with *Auto-minimise* set to *Collapse idle accounts* (and again with *Collapse and minimise*) and several accounts, check idle ones show one line (name · plan … time to reset like `3h`/`26m` %, with `resets HH:MM` on hovering it), that a working one expands to the full card, the window refits, long names truncate before the plan, reset time and %, and hovering a collapsed card shows its note (e.g. rate limited, age). Click a collapsed card to expand it and again to collapse; check it stays expanded across refreshes until a session starts or stops on that account. With *Collapse idle accounts after* set to e.g. 5s (minimise 10s), check an account stays expanded for 5s after its session stops, then collapses. With *Collapse idle accounts* the widget never goes mini. With the collapse delay longer than *Minimise after*, the widget just goes mini (no collapse first). *Off* keeps all expanded. Check dragging the widget still works from anywhere, including from a card, and that a click doesn't start a drag (Linux and Windows).
- [ ] **Auto-minimise:** click the wand in the widget header and check it lights up and switches to mini at once with no working sessions (idle ones don't count; full with one working); then give a Claude Code session a prompt and let it finish, and check the widget restores/minimises within ~5s, that a manual toggle in between holds (including switching to full during the countdown: the ring stops and it stays full), and that the setting survives a restart.
  - [ ] with the default 10s delay, a ring fills around the wand after a session stops and the widget goes mini when it completes; a session starting during the countdown cancels it (ring gone, stays full)
  - [ ] the Settings window's *Auto-minimise* picker works (*Off* and *Collapse idle accounts* turn the wand dark, *Collapse and minimise* lights it); *Minimise after* is only enabled for *Collapse and minimise*, *Collapse idle accounts after* unless *Off*; *Immediately* skips the ring; choosing *Off* mid-countdown removes the ring
  - [ ] wand hover menu: no tooltip appears over it; the heading and labels fit on one line each and the pill isn't clipped at the window's right edge; hovering the wand opens the pill after a moment (not when just passing over), it stays open while moving down to it and closes shortly after leaving; the current level is highlighted, clicking an item selects it and clicking the highlighted one turns it off; the wand is dimmer for *Collapse accounts*; Tab to the wand opens it; with no accounts or one collapsed account the pill isn't clipped and the widget's background doesn't stretch (the window grows invisibly and shrinks back); also with *Transparent widget background* off. Linux and Windows.
  - [ ] hover pause: during the countdown, move the pointer onto the widget and check the ring freezes and it doesn't go mini; move off and check it carries on from where it stopped. A session stopping while the pointer is on the widget starts a frozen ring; with *Immediately* it goes mini once the pointer leaves. Hiding the widget from the tray while hovered lets the countdown finish. Check after it goes mini with the pointer left behind (window shrinks away) that the next countdown isn't stuck paused. Linux (X11 and Wayland) and Windows.
  - [ ] old settings: a `settings.json` with `"autoMini": true, "collapseIdleDelaySecs": null` opens as *Collapse and minimise* / *5 minutes*; `"autoMini": false` as *Off*
- [ ] **Widget anchor:** set *Anchor widget to* to *Bottom right*, then *Centre*, and check the chosen point stays put when switching full/mini (widget button, tray, auto-minimise), when an account collapses or expands, and when opening the wand menu with the widget short (the widget mustn't shift; the menu hangs below). Drag it, restart, and check it's in the same place and still anchored on the first switch (checked on Cinnamon X11 with *Bottom right*: corner stays put across 4 tray toggles and a restart). Docked at a screen edge, check growing doesn't push it off screen. Switching full/mini shows no jump (checked on Cinnamon X11 by screen recording: blank, then the new view fades in at its final spot); check how the brief blink on collapse/expand looks, and on Windows whether the old content jumps (no hiding there yet; could hide via the window's layered alpha if so). *Top left* behaves as before. Linux (X11; Wayland: just no anchoring) and Windows, incl. a scaled display.
- [ ] **Widget not resizable:** check the widget's edges can't be dragged to resize it (Linux and Windows), while it still fits its content when accounts change and when switching full/mini (`widget::fit` pins min = max size).
- [ ] **Session counts on Windows:** check Claude Code writes `<dir>/sessions/<pid>.json` there and that `sessions::is_alive` (Win32 `OpenProcess`) counts running sessions and skips closed ones. Not compiled locally; `windows-sys` is a Windows-only dependency.
- [ ] **Other Linux desktops:** only tested on Cinnamon (X11). Check GNOME (needs the AppIndicator extension), KDE and a Wayland session.
- [ ] **New icon in place:** check the tray shows the new icon (Linux panel and Windows notification area); check it stays legible at tray size.
- [ ] **Release workflow:** push a test tag and check the draft release has the `.msi`, `-setup.exe`, `.deb`, `.rpm` and `.AppImage`.
- [ ] **Notifications:** only unit-tested; nothing has been sent, shown or played yet. Check:
  - [ ] the Settings *Notifications* section looks right (field alignment, events table, threshold inputs), saves on change and survives a restart; an invalid % (0, 101, blank) puts the saved value back
  - [ ] *Send test* shows *Sent.* or the server's error for each channel, and is disabled until a topic / URL is set
  - [ ] *Claude finished* reaches ntfy and an apprise-api server (`docker run -p 8000:8000 caronc/apprise`) once per finished turn
  - [ ] a reset reminder fires once at the reset time (demo mode: `"session": { "percent": 95, "resetsInMins": 1 }`) and not below the threshold; *Claude finished* in demo mode by lowering `sessions.active` and pressing *Refresh now*
  - [ ] a bad server/topic logs a warning without the URL or token
  - [ ] sound: *Play* in Settings plays each bundled sound and a custom file (mp3/wav/ogg) at the set volume; a real alert plays from the widget while it's shown and while hidden; *Custom file…* opens the picker and cancelling keeps the old choice. Windows: plays without a click (`--autoplay-policy` flag in `tauri.conf.json`)
  - [ ] desktop popups: *Send test* and real events show one on Linux (Cinnamon; also GNOME/KDE) and Windows (installed build: toast shows the app name/icon; `tauri dev` may show it as PowerShell)

## To do

- [ ] **Sound credits:** maintainer to confirm the README wording for the ElevenLabs sounds (licence/attribution) in `static/sounds/`.

- [x] **SvelteKit advisories:** upgraded to SvelteKit 3.5.2 / adapter-static 4.0.1 (`npx sv migrate sveltekit-3`); `npm audit` now reports 0 vulnerabilities; `npm run check`, `npm run build` and the dev server (`/`, `/settings`) work.
- [x] **SvelteKit 3 in the app:** run `npm run tauri dev` and click through both windows once (styles, settings save, mini switch) to confirm nothing regressed; CI builds it on Windows.
