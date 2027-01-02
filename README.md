# <img src="assets/icon.svg" alt="" width="40" align="top"> Cracker

A small desktop widget and tray app that shows your **Claude plan usage** for one or more accounts:

![The Cracker widget with two accounts](assets/screenshot.png)

- **Session**: the current 5-hour period, as a bar and %, with the time it resets.
- **Week**: the 7-day limit, as a bar and %, with the time left until it resets (e.g. `3d 4h left`).
- **Sessions**: how many Claude Code sessions are running on this computer for the account, as `sessions <working> · <waiting> · <idle>` next to its name. *Waiting* sessions are blocked on you (a permission prompt or a question) and show in orange.

Runs on **Linux** and **Windows**.

> Status: v1.0.0. Please report problems in [Issues](https://github.com/filcuk/cracker/issues). See [DEVELOPMENT.md](DEVELOPMENT.md) to build from source.

## Install

Download from the [Releases](https://github.com/filcuk/cracker/releases) page:

| OS | File |
|---|---|
| Windows | `.msi` or `-setup.exe` |
| Debian / Ubuntu / Mint | `.deb` (`sudo apt install ./<file>.deb`) |
| Fedora / openSUSE | `.rpm` (`sudo dnf install ./<file>.rpm`) |
| Other Linux | `.AppImage` (make it executable and run it; it's large because it bundles its own WebKitGTK) |

Builds aren't code-signed yet, so Windows SmartScreen may warn on first run (*More info → Run anyway*).

## How it works

Cracker reads the login that Claude Code already stores on your machine (`.credentials.json` in each Claude config folder). With it, Cracker asks Anthropic for the same figures Claude Code's `/usage` command shows. While Claude Code is running it fetches these figures itself and saves them (in `.claude.json`); Cracker shows those instead of asking again, which keeps it clear of Anthropic's rate limit. It never logs in, refreshes tokens or changes Claude Code's files.

- If a token has expired, that account shows as **stale**. Open Claude Code with that account once and the widget picks up the new token automatically.
- This relies on an **undocumented** Anthropic endpoint and may break if it changes.

## Multiple accounts

Each Claude account lives in its own config folder:

| Account | How to use it with Claude Code |
|---|---|
| Default | `~/.claude` (no setup needed) |
| Extra | `CLAUDE_CONFIG_DIR=~/.claude-work claude` |

Cracker detects `~/.claude` and any `~/.claude-*` folders automatically. Accounts are shown stacked in the widget.

## Settings

Open from the widget's gear button or the tray menu. Changes apply immediately. The tabs at the top switch between pages:

- **Widget:** **Window mode** (hover an option for a picture of it): *Full*, *Mini*, *Auto-collapse* (idle accounts collapse, never goes mini) or *Auto-minimise* (goes mini while no session is working or waiting for you, and also collapses idle accounts; the default). It's the same setting as the widget's minimise button and its menu, so either one updates the other. **Minimise widget after** (Auto-minimise) and **Collapse idle accounts after** (both Auto options) appear under it (immediately to 5 minutes each, 30 and 15 seconds by default; a collapse delay not shorter than the minimise delay just isn't seen, as the widget goes mini first), **Keep on top** (*Off*, *Always* or *While a session is working*; always by default), **Anchor to** (click a dot on the outline of the widget: the point that stays put when the widget changes size, e.g. *Bottom right* to keep it docked in that corner when it minimises or an account collapses; top left by default; not on Wayland) and **Transparent background** (off by default; turn on for a translucent background).
- **Accounts:** rename (the label defaults to the account email), show or hide, add folders (type a path or *Browse…*), remove added folders.
- **Alerts:** send alerts to [ntfy](https://ntfy.sh) (server, topic, optional token) and/or an [Apprise API](https://github.com/caronc/apprise-api) server (`http://host:8000/notify/<key>`, or `/notify` plus your Apprise URLs), show a desktop popup and/or play a sound (three built in, or your own file, with a volume slider). Tick which channels each event uses: **Claude finished** (a Claude Code session stops working), **Claude needs input** (a session is waiting on a permission prompt or question), **Session reset** and **Weekly reset** (sent when the limit resets, if it reached the threshold, 90% by default). *Send test* checks a channel. Alerts include the account label, so set one if you don't want your email sent. ntfy.sh topics are public: pick a hard-to-guess topic.
- **General:** **Refresh every** (2, 3, 5, 10 or 30 minutes, default 3 minutes, or *Off* to refresh only when you click ↻), **Start at login**, then at the bottom **Check for updates** (on by default: once a day it asks GitHub for the latest release; when there's a newer one, the gear and the *General* tab show a "!" and *General* links to its release page. Nothing is downloaded or installed), and what's new in this version.
- **History:**
  - **Keep usage history for:** days of usage history to keep (default 90; 0 keeps it forever). Every refresh is logged locally to `history.sqlite3` in `~/.local/share/net.filcuk.cracker/` (Linux) or `%APPDATA%\net.filcuk.cracker\` (Windows), and the widget's charts are drawn from it. Delete the file to clear it.
  - **Track usage:** record the usage figures from each refresh (off by default).
  - **Track sessions:** record Claude Code session activity and token use per message, read from its local transcripts (`projects/*.jsonl` in each account folder; counts only, never message content). Off by default.

Settings live in `~/.config/net.filcuk.cracker/` (Linux) or `%APPDATA%\net.filcuk.cracker\` (Windows). Delete `settings.json` to reset them.

## Usage

- **Widget:** drag it anywhere; its position is remembered. Hover a usage bar for a legend of everything drawn on it, with the figures. Each usage bar has a burn trend: the faint bar behind it is where usage will be at reset at the current pace, and the thin tick marks an even pace (fill past the tick = burning too fast). When you're on pace to run out early, the reset time is replaced by how early, e.g. `out ~3 days early` (the exact time is in the tooltip). With *Track usage* on, a light segment after the Week bar's fill shows roughly where the week would be if you used the current session to 100% (figures in the tooltip), and chevrons (`›››`) at the right end of the Week bar mark a rough estimate of the weekly usage you can't reach before it resets: only so many 5-hour sessions fit in the time left, allowing for 8 hours of sleep a day. The **pin** keeps it above other windows; click it to turn that off or back on. Hover it to choose **Always** or **While working** (on top only while a Claude Code session is working or waiting for your input). The pin is green while the widget is on top, and dim green when it's waiting for a session to start working. The **minimise** button (inward arrows) shrinks it to one line of session rings (hover a ring for the account; a used-up session shows the time to its reset, e.g. `26m`); the outward arrows restore the full view. Hover the minimise button for its menu: **Minimise now** under *Mini mode* (the same as clicking the button), then the **Auto-minimise** level: **Off**, **Collapse accounts** or **Minimise**. **Minimise** switches to mini mode when no Claude Code session is working or waiting for your input (idle ones at the prompt don't count) after a short wait (30 seconds by default, shown as a ring filling around the button; change it in Settings; the wait pauses while the pointer is over the widget), and back to the full view as soon as one starts working or asks for input (you can still switch by hand in between). It also collapses accounts with no working session to one line (name, time to session reset, e.g. `3h` or `26m`, and %; hover it for the exact time). **Collapse accounts** only collapses idle accounts and never minimises. The button is green while auto-minimise is on (dimmer for *Collapse accounts*). Click any account to collapse or expand it, also with auto-minimise off; with it on, the account goes back to automatic when it starts or stops working (or when you change the level). The same choice is under *Auto-minimise* in Settings. The ring filling around the **refresh** button counts down to the next automatic refresh; it turns amber if the last refresh was rate limited and red if it failed. Clicking it refreshes now. Hover it for the time left and the clock time, and to change how often it refreshes or turn auto-refresh off (then it only refreshes when you click). The **gear** opens Settings. **✕** hides the widget to the tray; hover it for *Quit Cracker*.
- **Charts:** the **chart** button left of the pin shows charts under the accounts, one at a time. Hover the small pills under a chart (or use the arrow keys) to switch between them; click one to keep that chart (a ring marks it, and it's remembered after a restart), click it again to let go. Hovering a bar, cell or dot shows its value straight away in the chart's title row. The charts: **Tokens per day** (30 days, split by account when you have several, with a 7-day average line), **Daily activity** (a grid like GitHub's, as many weeks as fit), **Busiest hours** (weekday × hour), **Weekly limit peaks** (the highest weekly % per week, a line per account), **Working and waiting** (hours a session worked and minutes one waited for you, per day), **Top projects**, **Tokens by model** (each model's tokens and share over 30 days, split by account) and **Tokens/1%** by account and by model (an estimate of how many tokens 1% of the 5-hour limit buys; usage from other computers or claude.ai skews it. Dashed markers with ▲/▼ show days where it jumped and stayed, e.g. when limits change; a jump on one model but not another points at the model, a jump on all at the limits). They're drawn from the local history, so turn on **Track sessions** (token charts) and **Track usage** (limit charts) under *Settings › History* first. Token counts include cache writes but not cache reads. The charts hide while every account is collapsed.
- **Tray icon:**
  - **Right click:** shows each account's usage, plus *Refresh now*, *Show/Hide widget*, *Keep on top* (Off, Always, While working), *Mini mode*, *Settings…* and *Quit*.
  - **Left click:** shows or hides the widget (Windows). On Linux, use *Show/Hide widget* in the menu.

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
