# Structure

```
src/                     Frontend (SvelteKit 3 in SPA mode, Svelte 5 + TS)
  routes/
    +layout.ts           Disables SSR (Tauri has no server)
    +layout.svelte       Global styles (src/app.css)
    +page.svelte         Widget window (route `/`)
    settings/+page.svelte Settings window (route `/settings`)
  lib/                   Shared UI code
    components/          AccountCard, UsageBar, SessionRing (mini mode), CountdownRing (button timers), RollingText (odometer-style % changes)
    format.ts            Percent / reset-time formatting, bar colour levels
    api.ts               Typed wrappers for Tauri commands and events
    changelog.ts         Newest release notes from CHANGELOG.md (shown in Settings)
    sound.ts             Bundled alert sounds list + player (widget and Settings)
static/                  Static assets served as-is
  sounds/                Bundled alert sounds (maintainer-supplied)
vite.config.js           Vite + SvelteKit config (adapter, CSS injection, Tauri dev server)
assets/                  Maintainer-supplied artwork
  icon-design.svg        Inkscape source of the app icon; edit this, not used by the app
  icon.svg               Plain SVG export: source for src-tauri/icons/
src-tauri/               Rust backend (Tauri 2)
  src/
    main.rs              Binary entry; calls lib::run
    lib.rs               App setup: plugins, windows, commands
    accounts.rs          Account discovery + manual folders + labels
    credentials.rs       Read token + expiry from .credentials.json
    updates.rs           Update notification: newer GitHub release, opens its page
    usage.rs             Usage endpoint client + lenient types
    sessions.rs          Count live Claude Code sessions (busy/idle) per account
    poller.rs            Polling loop, backoff, state, events
    cache.rs             Last figures + backoff saved across restarts (usage.json)
    history.rs           Usage history log (SQLite, history.sqlite3) + retention
    transcripts.rs       Token usage read incrementally from Claude Code transcripts
    notify.rs            Alerts (Claude finished, limit resets) to ntfy / Apprise API / desktop popup / sound
    demo.rs              Demo mode: dummy accounts from a JSON file (CRACKER_DEMO)
    widget.rs            Widget window state: always on top, mini mode, show/hide/toggle
    tray.rs              Tray icon, per-account usage menu, click handling
    settings.rs          Persisted settings (JSON) + applying changes
    settings_ui.rs       Settings window + its commands (folder picker, autostart)
  capabilities/          Which windows may call which APIs (one file per window)
  icons/                 App and tray icons, generated from assets/icon.svg (see DEVELOPMENT.md)
  tauri.conf.json        Windows, bundling, app metadata
scripts/                 Dev environment setup (Linux / Windows), widget screenshot (Linux X11), demo launcher
demo/                    Example demo-mode files (see DEVELOPMENT.md)
.github/workflows/       CI checks + release builds (Linux + Windows)
rust-toolchain.toml      Pinned Rust version
.nvmrc                   Pinned Node major version
TODO.md                  Open work and unverified items (see AGENTS.md)
CHANGELOG.md             Release notes, newest first; Settings shows only the newest release
```

## Layout rules

- **Rust owns all I/O.** Reading files, making HTTP calls and holding tokens all happen in `src-tauri/`. The frontend only gets ready-to-display data (no tokens), through commands and the `usage-updated` event.
- **One route per window.** Each Tauri window loads its own SvelteKit route (widget `/`, settings `/settings`). Shared pieces go in `src/lib/`.
