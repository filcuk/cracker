# Structure

```
src/                     Frontend (SvelteKit 3 in SPA mode, Svelte 5 + TS)
  app.html               Page shell for both windows
  app.css                Global styles and colour variables
  routes/
    +layout.ts           Disables SSR (Tauri has no server)
    +layout.svelte       Global styles (src/app.css)
    +page.svelte         Widget window (route `/`)
    settings/+page.svelte Settings window (route `/settings`)
  lib/                   Shared UI code
    components/          ChartsPanel (charts under the accounts; the charts themselves are in charts/), AccountCard, UsageBar, SessionRing (mini mode), CountdownRing (button timers), RollingText (odometer-style % changes), Tooltip (the widget's tooltips and bar legend), HoverMenu (header button with a drop-down menu), Segmented (Settings choice row with hover cards), ViewPreview (animated window-mode outline), AnchorPicker (anchor dots on a window outline)
    chart.ts             Chart sizes, colours, token and day formatting, axis and shading helpers
    format.ts            Percent / reset-time / countdown formatting, bar colour levels, burn trend and run-out estimate
    tip.svelte.ts        Which element's tooltip is open, and its content (`{@attach tip(…)}`)
    fetchCycle.ts        Refresh ring cycle: per-account fetch times as gaps, no backward jumps
    api.ts               Typed wrappers for Tauri commands and events
    changelog.ts         Newest release notes from CHANGELOG.md (shown in Settings)
    sound.ts             Bundled alert sounds list + player (widget and Settings)
static/                  Static assets served as-is
  sounds/                Bundled alert sounds (maintainer-supplied)
  favicon.png            Page icon
vite.config.js           Vite + SvelteKit config (adapter, CSS injection, Tauri dev server)
assets/                  Maintainer-supplied artwork
  logo-concepts.html     Logo source and design notebook: draws every concept at all sizes (open in a browser)
  icon.svg               Shaded logo exported from logo-concepts.html: source for src-tauri/icons/, shown in README.md
  icon-small.svg         Flat logo for small UI sizes (widget header)
  screenshot.png         Widget screenshot shown in README.md
src-tauri/               Rust backend (Tauri 2)
  src/
    main.rs              Binary entry; calls lib::run
    lib.rs               App setup: plugins, windows, commands
    accounts.rs          Account discovery + manual folders + labels
    credentials.rs       Read token + expiry from .credentials.json
    claude_cache.rs      Read Claude Code's saved usage reading from .claude.json
    updates.rs           Update notification: newer GitHub release, opens its page
    usage.rs             Usage endpoint client + lenient types
    sessions.rs          Count live Claude Code sessions (busy/waiting/idle) per account
    poller.rs            Polling loop, backoff, state, events
    cache.rs             Last figures + backoff saved across restarts (usage.json)
    history.rs           Usage history log (SQLite, history.sqlite3) + retention
    transcripts.rs       Token usage read incrementally from Claude Code transcripts
    charts.rs            Chart data for the widget (aggregates from the history)
    estimate.rs          Weekly % per session % from the history (for the unreachable-usage hatch)
    notify.rs            Alerts (Claude finished, limit resets) to ntfy / Apprise API / desktop popup / sound
    demo.rs              Demo mode: dummy accounts from a JSON file (CRACKER_DEMO), made-up chart history
    widget.rs            Widget window: always on top, mini mode, show/hide/toggle, auto-minimise countdown (paused on hover), fit to content around the anchor, saved placement (widget.json)
    tray.rs              Tray icon, per-account usage menu, click handling
    settings.rs          Persisted settings (JSON) + applying changes
    settings_ui.rs       Settings window + its commands (folder picker, autostart)
  capabilities/          Which windows may call which APIs (one file per window)
  icons/                 App icons generated from assets/icon.svg; tray.png from assets/icon-small.svg (see DEVELOPMENT.md)
  build.rs               Tauri build script
  Cargo.toml             Rust dependencies and package metadata
  tauri.conf.json        Windows, bundling, app metadata, CSP
scripts/                 Dev environment setup (Linux / Windows), widget screenshot (Linux X11), demo launcher, logo export
demo/                    Example demo-mode files (see DEVELOPMENT.md)
.github/workflows/       CI checks + release builds (Linux + Windows)
package.json             Frontend dependencies and npm scripts
rust-toolchain.toml      Pinned Rust version
.nvmrc                   Pinned Node major version
TODO.md                  Open work and unverified items (see AGENTS.md)
CHANGELOG.md             Release notes, newest first; Settings shows only the newest release
AGENTS.md                Instructions for AI agents (CLAUDE.md just includes it)
LICENSE                  MIT licence, bundled with the installers
```

## Layout rules

- **Rust owns all I/O.** Reading files, making HTTP calls and holding tokens all happen in `src-tauri/`. The frontend only gets ready-to-display data (no tokens), through commands and events (`usage-updated`, `settings-changed`, `update-available`, the widget's mini/on-top/countdown events and `play-sound`).
- **One route per window.** Each Tauri window loads its own SvelteKit route (widget `/`, settings `/settings`). Shared pieces go in `src/lib/`.
