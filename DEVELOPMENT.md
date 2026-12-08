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

Open a new shell afterwards so the toolchains are on `PATH`.

## Commands

| Command | Purpose |
|---|---|
| `npm run tauri dev` | Run the app with hot reload |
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

## Notes

- `target/debug/cracker` loads its UI from the dev server (`localhost:1420`). Run it through `npm run tauri dev`, or build with `npm run tauri build -- --debug --no-bundle` to embed the frontend.
- *Start at login* registers the binary that's currently running. If you enable it from a dev build, turn it off again (or delete `~/.config/autostart/cracker.desktop`).
- `src-tauri/target/` grows with every build (tens of GB over time). If the disk fills up, linking fails with `ld terminated with signal 7 [Bus error]`; free space with one of the `cargo clean` commands above. The next build starts from scratch.
- Settings and the saved widget position are in `~/.config/net.filcuk.cracker/`. Delete them to start fresh.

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
| `.github/workflows/ci.yml` | push to `main`, PRs, manual | Type check, frontend build, `cargo fmt --check`, clippy, tests, on Ubuntu 22.04 and Windows |
| `.github/workflows/release.yml` | tag `v*`, manual | Builds installers with `tauri-action` on both OSes. A tag creates a **draft** GitHub release with the files; a manual run only uploads workflow artifacts |

### Releasing

1. Bump `version` in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `package.json`.
2. Commit, then tag and push: `git tag v0.2.0 && git push origin v0.2.0`.
3. Check the draft release on GitHub and publish it.

Linux builds run on Ubuntu 22.04 so the packages work on older distros (glibc compatibility).
