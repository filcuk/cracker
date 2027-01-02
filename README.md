# <img src="assets/icon.svg" alt="" width="40" align="top"> Cracker

A small desktop widget and tray app that shows your **Claude plan usage** for one or more accounts:

![The Cracker widget with two accounts](assets/screenshot.png)

Runs on **Linux** and **Windows**.

> Please report problems in [Issues](../../issues). See [DEVELOPMENT.md](DEVELOPMENT.md) to build from source.

## Install

Download from the [Releases](../../releases) page:

| OS | File |
|---|---|
| Windows | `.msi` or `-setup.exe` |
| Debian / Ubuntu / Mint | `.deb` (`sudo apt install ./<file>.deb`) |
| Fedora / openSUSE | `.rpm` (`sudo dnf install ./<file>.rpm`) |
| Other Linux | `.AppImage` (make it executable and run it; bundles its own WebKitGTK) |

## Multiple accounts

Each Claude account lives in its own config folder:

| Account | How to use it with Claude Code |
|---|---|
| Default | `~/.claude` (no setup needed) |
| Extra | `CLAUDE_CONFIG_DIR=~/.claude-work claude` |

Cracker detects `~/.claude` and any `~/.claude-*` folders automatically.

## Settings

> [!TIP]
> Turn on **Track usage** and **Track sessions** under *History* to get the charts and the Week bar's estimates. Both are off by default, and everything stays on your computer.

- **History:**
  - **Keep usage history for:** days of usage history to keep.
  - **Track usage:** record the usage figures from each refresh. Off by default.
  - **Track sessions:** record Claude Code session activity and token use per message, read from its local transcripts (`projects/*.jsonl` in each account folder; counts only, never message content). Off by default.

Settings live in `~/.config/net.*.cracker/` (Linux) or `%APPDATA%\net.*.cracker\` (Windows).

## Troubleshooting

| Problem | Fix |
|---|---|
| No tray icon on GNOME | Install and enable the *AppIndicator and KStatusNotifierItem Support* extension. Without it, quit from the widget: hover **✕** and choose *Quit Cracker* (don't hide the widget first, or you'll need to end the process). |
| A note like "Rate limited · updated 3 minutes ago" | The last refresh failed, so these are the figures from 3 minutes ago. They update on the next successful refresh. |
| Figures look faded with "updated 2 hours ago" | They're over 30 minutes old (or two refresh intervals, if longer): auto-refresh is off, or refreshes keep failing. Refresh to update them. |
| Account shows **Not authenticated** | Run Claude Code with that account (`CLAUDE_CONFIG_DIR=… claude`) so it refreshes its login. |
| Account shows **No access to usage** | The server accepted the login but refused the usage request (HTTP 403). Log in again with `claude` (`/login`); if it persists, the account or plan may not expose usage. |
| Account missing | Add its config folder in Settings. Folders are only found automatically once they contain `.credentials.json` (log in with Claude Code there); an added folder shows *Not logged in* until then. A found folder that later logs out stays listed as *Not logged in* (hide it in Settings if you don't need it). |
| Widget background missing or text smeared (Linux) | Cracker sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` by default. If you've set it to `0` yourself, unset it. |
| Notification not arriving | Use *Send test* in Settings; it shows the server's error. No desktop popups on Linux: a notification service (usually part of the desktop) must be running. Check the event's channel is ticked. Errors are also in the app log. No sound on Linux: WebKitGTK needs a GStreamer mp3 decoder (e.g. `gstreamer1.0-plugins-good`). |
| Widget won't stay on top, keep its position or follow its anchor (Linux, Wayland) | Wayland limits window placement. Try an X11 session. |

## Credits

UI icons from [Lucide](https://lucide.dev) (ISC license).
Notification sounds made with [ElevenLabs](https://elevenlabs.io) sound effects (royalty free).
