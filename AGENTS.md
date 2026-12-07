# AGENTS.md

Guidance for AI agents working on **cracker**, a Tauri 2 desktop app (Rust + SvelteKit/Svelte 5 + TS) that shows Claude plan usage (5-hour session + weekly) for multiple accounts. It has a desktop widget and a tray icon, and targets Linux and Windows.

## Read first

- [DESIGN.md](DESIGN.md): data source, the **never refresh tokens** rule, platform limits. Follow these decisions.
- [STRUCTURE.md](STRUCTURE.md): where code goes.
- [DEVELOPMENT.md](DEVELOPMENT.md): setup and commands.

## Hard rules

- **Never refresh OAuth tokens, and never write to Claude config files** (`.credentials.json`, `.claude.json`). Read only.
- **Tokens stay in Rust.** Don't pass them to the frontend, log them or save them.
- **Parse the usage endpoint leniently** (`Option` fields, `#[serde(default)]`, no `deny_unknown_fields`).
- **No generated or third-party artwork.** Ask the maintainer for icons and images.
- **Both platforms matter.** Anything tray- or window-related must work, or degrade gracefully, on Linux (AppIndicator: no click events; Wayland placement limits) and Windows.

## Conventions

- Rust: `cargo fmt` and `cargo clippy` clean; unit tests next to the code (`#[cfg(test)]`). Use temp dirs in tests, never real `~/.claude`.
- Frontend: Svelte 5 runes, TypeScript strict; `npm run check` clean. Shared code goes in `src/lib/`.
- The frontend talks to Rust through typed wrappers in `src/lib/api.ts`.
- When adding a plugin or API use, also add the matching permission in `src-tauri/capabilities/`.
- Pinned toolchains: `rust-toolchain.toml`, `.nvmrc`. Don't bump them casually.

## Workflow

- Work one plan step at a time. Stop after each step with a [Conventional Commits](https://www.conventionalcommits.org/) message for the maintainer to review and commit. Don't commit yourself.
- Keep README.md (users), DEVELOPMENT.md (developers) and STRUCTURE.md/DESIGN.md up to date when behaviour or layout changes.

## Verify before handing off

```bash
npm run check
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings
npm run tauri dev    # needs a desktop session
```
