# cracker

A small desktop widget and tray app that shows your **Claude plan usage** for one or more accounts:

- **Session**: the current 5-hour period, as a bar and %, with the time it resets.
- **Week**: the 7-day limit, as a bar and %, with the time left until it resets (e.g. `3d 4h left`).

Runs on **Linux** and **Windows**.

> Status: early development. See [DEVELOPMENT.md](DEVELOPMENT.md) to build from source.

## How it works

cracker reads the login that Claude Code already stores on your machine (`.credentials.json` in each Claude config folder). With it, cracker asks Anthropic for the same figures Claude Code's `/usage` command shows. It never logs in or refreshes tokens itself.

- If a token has expired, that account shows as **stale**. Open Claude Code with that account once and the widget picks up the new token automatically.
- This relies on an **undocumented** Anthropic endpoint and may break if it changes.

## Multiple accounts

Each Claude account lives in its own config folder:

| Account | How to use it with Claude Code |
|---|---|
| Default | `~/.claude` (no setup needed) |
| Extra | `CLAUDE_CONFIG_DIR=~/.claude-work claude` |

cracker detects `~/.claude` and any `~/.claude-*` folders automatically. You can add other folders, set a label for each, or hide one in **Settings**. Accounts are shown stacked in the widget.

## Usage

- **Widget:** drag it anywhere. Use the pin button to keep it **always on top**. Closing it hides it to the tray.
- **Tray icon:**
  - **Right click:** shows each account's usage, plus *Refresh*, *Show/Hide widget*, *Always on top*, *Settings* and *Quit*.
  - **Left click:** shows or hides the widget (Windows). On Linux, use *Show/Hide widget* in the menu.

## Troubleshooting

| Problem | Fix |
|---|---|
| No tray icon on GNOME | Install and enable the *AppIndicator and KStatusNotifierItem Support* extension. |
| Account shows **stale** | Run Claude Code with that account (`CLAUDE_CONFIG_DIR=… claude`) so it refreshes its login. |
| Account missing | Add its config folder in Settings. The folder must contain `.credentials.json`. |
| Widget background missing or text smeared (Linux) | cracker sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` by default. If you've set it to `0` yourself, unset it. |
| Widget won't stay on top or keep its position (Linux, Wayland) | Wayland limits window placement. Try an X11 session. |
