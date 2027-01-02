# Development

## Environment

Project dependencies are installed inside the repo: npm packages go in `node_modules/` and Rust crates build into `src-tauri/target/`. The toolchains are installed per user and their versions are pinned in the repo:

| What | Pinned by | Installed to |
|---|---|---|
| Rust | `rust-toolchain.toml` (picked up automatically by rustup) | `~/.cargo`, `~/.rustup` |
| Node | `.nvmrc` (nvm on Linux, fnm on Windows) | `~/.nvm` / fnm dir |
| System libraries (Linux) | `scripts/setup-linux.sh` | system (`apt`) |

### Setup

The setup scripts are idempotent, so they're safe to re-run.

**Linux (Debian/Ubuntu/Mint):**

```bash
scripts/setup-linux.sh                 # full setup; apt step asks for sudo
scripts/setup-linux.sh --skip-system   # user-local parts only
```

**Windows 10/11 (PowerShell):**

```powershell
.\scripts\setup-windows.ps1   # VS Build Tools, rustup, fnm + Node, npm deps
```

Open a new shell afterwards so the toolchains are on `PATH`. An editor's built-in terminal (Zed, VS Code) inherits the editor's `PATH`, so restart the editor itself. Otherwise `cargo` (`program not found` from `cargo metadata`) or `fnm` isn't found.

### Project dependencies only

If the toolchains are already installed (e.g. on a fresh clone, or after `package-lock.json` changes), install just the npm packages:

```bash
npm ci
```

If `npm run tauri dev` fails with `'tauri' is not recognized` (Windows) or `tauri: not found` (Linux), `node_modules/` is missing or incomplete; run `npm ci`.

## Commands

| Command | Purpose |
|---|---|
| `npm ci` | Install npm dependencies exactly as locked (`node_modules/`) |
| `npm run tauri dev` | Run the app with hot reload |
| `npm run demo [-- file.json]` | Run with dummy accounts instead of real ones (see [Demo mode](#demo-mode)) |
| `npm run tauri build` | Release build + installers (`src-tauri/target/release/bundle/`) |
| `npm run check` | Svelte/TS type check |
| `npm run build` | Build the frontend only (`build/`) |
| `cargo test --manifest-path src-tauri/Cargo.toml` | Rust unit tests |
| `cargo clippy --manifest-path src-tauri/Cargo.toml` | Rust lints |
| `cargo fmt --manifest-path src-tauri/Cargo.toml` | Format Rust |
| `scripts/screenshot-linux.sh [dir]` | Screenshot the running widget with its transparency and rounded corners, saved as `cracker-YYYYMMDD-HHMMSS.png` (X11 only; needs `xwd`, `xwininfo`) |
| `cargo clean --manifest-path src-tauri/Cargo.toml` | Delete all Rust build output (`src-tauri/target/`) |
| `cargo clean --manifest-path src-tauri/Cargo.toml --profile dev` | Delete debug build output only; keeps release builds |

## Testing with multiple accounts

```bash
CLAUDE_CONFIG_DIR=~/.claude-work claude   # log in a second account once
```

The new folder is detected automatically. Compare the widget's figures with `/usage` inside each Claude Code session.

## Demo mode

For UI testing and product screenshots with consistent dummy values. Set `CRACKER_DEMO` to a JSON file and the app shows its accounts instead of real ones: no credentials are read, nothing is fetched, and the saved figures cache isn't touched.

```bash
npm run demo                            # demo/two-accounts.json: one ahead of pace, one slightly behind
npm run demo -- demo/my-values.json     # your own file
scripts/screenshot-linux.sh             # then take the screenshot
```

The charts show made-up history for the first two accounts (26 weeks of tokens, usage, week peaks and session activity, with a model switch and a limit change 10 days ago), generated in memory from a fixed seed; the real history isn't read or written.

Quit any running Cracker first; a second instance only shows the first one's widget. Settings (mini mode, transparency, position) still apply and are saved as usual.

File format (every field optional; times in minutes relative to launch, so the burn trend looks the same every time):

```json
{
  "accounts": [
    {
      "label": "alex@example.com",
      "plan": "Max 5x",
      "status": "ok",
      "message": null,
      "sessions": { "active": 2, "idle": 1 },
      "session": { "percent": 68, "resetsInMins": 150 },
      "week": { "percent": 62, "resetsInMins": 5040 },
      "updatedMinsAgo": 0
    }
  ]
}
```

- `rateLimited`: with `"status": "error"`, marks the account as rate limited (amber refresh button); an `error` without it shows red.
- `plan`: shown after the label (default `"Pro"`; `null` hides it).
- `status`: `ok` (default), `cached`, `loading`, `stale`, `loggedOut` or `error`. `message` is the status note, e.g. `"Rate limited"`, shown with the figures' age (`updated 5 minutes ago`; set it with `updatedMinsAgo`). Figures over 30 minutes old are faded, whatever the status.
- Pace: the session window is 300 min and the week 10080 min. With `resetsInMins: 150` half the session has gone, so above 50% is ahead of pace.
- *Refresh now* reloads the file (and re-anchors the times), so you can edit values while it runs. A broken file shows as an error account.
- Notifications work in demo mode, for testing them: `"session": { "percent": 95, "resetsInMins": 1 }` fires a *Session reset* alert a minute after launch (if that event has a channel ticked in Settings), and lowering `sessions.active` then pressing *Refresh now* fires *Claude finished*. Real ntfy/Apprise servers are used if configured.

## Notes

- `target/debug/cracker` loads its UI from the dev server (`localhost:1420`). Run it through `npm run tauri dev`, or build with `npm run tauri build -- --debug --no-bundle` to embed the frontend.
- *Start at login* registers the binary that's currently running, so debug builds can't turn it on (the checkbox is disabled). An entry left by an older dev build can still be removed by unticking it there, or by deleting `~/.config/autostart/cracker.desktop` (Linux) or the `Cracker` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (Windows).
- `src-tauri/target/` grows with every build (tens of GB over time). If the disk fills up, linking fails with `ld terminated with signal 7 [Bus error]`; free space with one of the `cargo clean` commands above. The next build starts from scratch.
- Settings and the saved widget position (`widget.json`) are in `~/.config/net.filcuk.cracker/`. Delete them to start fresh.
- The dev server sends `Cache-Control: no-store` on every response (`noStoreInDev` in `vite.config.js`), so the widget's webview can't reuse a stale page or component. If the widget ever shows a blank or half-styled page after a dependency upgrade anyway, quit the app and delete its webview cache: `rm -rf ~/.local/share/net.filcuk.cracker/WebKitCache` (only the cache; history and logs live next to it).
- Usage history is in `~/.local/share/net.filcuk.cracker/history.sqlite3`. Inspect it with e.g. `sqlite3 ~/.local/share/net.filcuk.cracker/history.sqlite3 "SELECT * FROM usage ORDER BY fetched_at DESC LIMIT 10"`. Schema and rules: DESIGN.md. Python works if `sqlite3` isn't installed: `python3 -c "import sqlite3,os; print(sqlite3.connect(os.path.expanduser('~/.local/share/net.filcuk.cracker/history.sqlite3')).execute('SELECT model, SUM(output) FROM tokens GROUP BY model').fetchall())"`.

## App icon

The icon artwork is in `assets/` (see STRUCTURE.md). To change it:

1. The logo is drawn in code in `assets/logo-concepts.html` (open it in a browser to preview every size). The shipped design is the `softLight` concept; edit its `doughnutSoft` function.
2. Export it: `node scripts/export-logo.mjs` writes `assets/icon.svg` (shaded) and `assets/icon-small.svg` (flat, for small UI sizes such as the widget header).
3. Regenerate the app and tray icons from it, then delete the mobile icons (the app is desktop only):

   ```bash
   npm run tauri icon assets/icon.svg
   rm -rf src-tauri/icons/android src-tauri/icons/ios src-tauri/icons/64x64.png
   ```

   The tray has its own flat icon (the shaded one's shadow looks like a dark halo at tray size). Regenerate it from the small logo:

   ```bash
   npm run tauri -- icon assets/icon-small.svg -p 64 -o tray-tmp
   mv tray-tmp/64x64.png src-tauri/icons/tray.png && rm -rf tray-tmp
   ```

4. The icon is embedded at compile time; `build.rs` watches `src-tauri/icons/`, so `npm run tauri dev` rebuilds on its own. If a Linux panel still shows the old tray icon, restart the app (some panels cache it).

## Builds and CI

Build Windows installers on Windows and Linux packages on Linux. Cross-compiling isn't supported in practice.

```bash
npm run tauri build                          # all bundles for this OS
npm run tauri build -- --bundles deb         # just the .deb
npm run tauri build -- --debug --no-bundle   # quick build with embedded UI
```

Output: `src-tauri/target/release/bundle/`. On Linux, AppImageLauncher intercepts AppImages; run with `APPIMAGELAUNCHER_DISABLE=1` to skip its dialog.

| Workflow | Trigger | What it does |
|---|---|---|
| `.github/workflows/ci.yml` | push to `main`, PRs, manual | Type check, frontend build, `cargo fmt --check`, clippy, tests and a debug `tauri build --no-bundle` (catches config errors before a release tag), on Ubuntu 22.04 and Windows |
| `.github/workflows/release.yml` | tag `v*`, manual | Builds installers with `tauri-action` on both OSes. A tag creates a **draft** GitHub release with the files; a manual run only uploads workflow artifacts |

### Releasing

1. Bump `version` in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `package.json`. The widget title shows the `tauri.conf.json` one.
2. Add a `## [x.y.z] - YYYY-MM-DD` section at the top of `CHANGELOG.md` with a few short bullets (rename `[Unreleased]` if you kept one). Settings shows only this newest section, so keep it brief.
3. Commit, then tag and push: `git tag v0.2.0 && git push origin v0.2.0`.
4. Check the draft release on GitHub and publish it.

Linux builds run on Ubuntu 22.04 so the packages work on older distros (glibc compatibility).
