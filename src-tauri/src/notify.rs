//! Alerts: a Claude Code turn finished, a session needs the user's input, or
//! a session/weekly limit reset after
//! reaching a threshold. Sent to ntfy, an Apprise API server, a native
//! desktop popup and/or a sound (played by the widget webview); each event
//! picks its channels. See DESIGN.md ("Notifications").

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::poller::Snapshot;
use crate::sessions::SessionCounts;
use crate::settings::SettingsStore;

/// How often armed reset reminders are checked against the wall clock
/// (tokio timers pause while the computer is suspended on Linux).
const TICK: Duration = Duration::from_secs(5);
/// A reset time this close to an armed one is the same window (the
/// endpoint's reset times jitter by fractions of a second).
const SAME_WINDOW: TimeDelta = TimeDelta::seconds(60);
const DEFAULT_NTFY_SERVER: &str = "https://ntfy.sh";
const TITLE: &str = "Cracker";
/// Tells the widget window to play the alert sound (payload: `SoundSettings`).
pub const PLAY_SOUND_EVENT: &str = "play-sound";
/// Bundled sound used when none (or an unknown one) is chosen; the list
/// lives in the frontend (`src/lib/sound.ts`, files in `static/sounds/`).
const DEFAULT_SOUND: &str = "soft-chime";
/// Largest custom sound file read for the webview.
const MAX_SOUND_BYTES: u64 = 10 * 1024 * 1024;
/// `SoundSettings::choice` for the user's own file.
pub const CUSTOM_SOUND: &str = "custom";
/// Audio files offered by the picker and accepted by `read_custom_sound`.
pub const SOUND_EXTENSIONS: [&str; 6] = ["mp3", "wav", "ogg", "oga", "flac", "m4a"];

// ---- Settings ----

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NotifySettings {
    pub ntfy: NtfySettings,
    pub apprise: AppriseSettings,
    pub sound: SoundSettings,
    /// A Claude Code session finished working (went idle or ended).
    pub turn_done: Channels,
    /// A Claude Code session is blocked on the user (permission prompt,
    /// question or other dialog).
    pub needs_input: Channels,
    /// The 5-hour window reset after reaching `session_reset_percent`.
    pub session_reset: Channels,
    /// The 7-day window reset after reaching `week_reset_percent`.
    pub week_reset: Channels,
    /// 1–100.
    pub session_reset_percent: u32,
    /// 1–100.
    pub week_reset_percent: u32,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            ntfy: NtfySettings::default(),
            apprise: AppriseSettings::default(),
            sound: SoundSettings::default(),
            turn_done: Channels::default(),
            needs_input: Channels::default(),
            session_reset: Channels::default(),
            week_reset: Channels::default(),
            session_reset_percent: 90,
            week_reset_percent: 90,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NtfySettings {
    pub server: String,
    /// Empty: ntfy is off.
    pub topic: String,
    /// Access token for protected topics.
    pub token: Option<String>,
}

impl Default for NtfySettings {
    fn default() -> Self {
        Self {
            server: DEFAULT_NTFY_SERVER.into(),
            topic: String::new(),
            token: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppriseSettings {
    /// apprise-api endpoint, e.g. `http://host:8000/notify/<key>` (saved
    /// config) or `http://host:8000/notify` (stateless, with `urls`). Empty: off.
    pub url: String,
    /// Apprise URLs for the stateless endpoint; empty: not sent.
    pub urls: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SoundSettings {
    /// A bundled sound id, or `custom` for `custom_file`.
    pub choice: String,
    /// Absolute path of the user's own sound file (kept when switching back
    /// to a bundled one).
    pub custom_file: Option<String>,
    /// 0–100.
    pub volume: u32,
}

impl Default for SoundSettings {
    fn default() -> Self {
        Self {
            choice: DEFAULT_SOUND.into(),
            custom_file: None,
            volume: 80,
        }
    }
}

/// Which channels an event is sent to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Channels {
    pub ntfy: bool,
    pub apprise: bool,
    /// Native desktop popup.
    pub desktop: bool,
    /// Sound played by the widget window.
    pub sound: bool,
}

impl NotifySettings {
    pub fn sanitized(mut self) -> Self {
        self.ntfy.server = self.ntfy.server.trim().trim_end_matches('/').to_owned();
        if self.ntfy.server.is_empty() {
            self.ntfy.server = DEFAULT_NTFY_SERVER.into();
        } else if !has_web_scheme(&self.ntfy.server) && !self.ntfy.server.contains("://") {
            // "ntfy.example.com" means the HTTPS server there.
            self.ntfy.server = format!("https://{}", self.ntfy.server);
        }
        self.ntfy.topic = self.ntfy.topic.trim().to_owned();
        self.ntfy.token = self
            .ntfy
            .token
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty());
        self.apprise.url = self.apprise.url.trim().to_owned();
        self.apprise.urls = self.apprise.urls.trim().to_owned();
        self.session_reset_percent = self.session_reset_percent.clamp(1, 100);
        self.week_reset_percent = self.week_reset_percent.clamp(1, 100);
        self.sound.choice = self.sound.choice.trim().to_owned();
        if self.sound.choice.is_empty() {
            self.sound.choice = DEFAULT_SOUND.into();
        }
        self.sound.custom_file = self
            .sound
            .custom_file
            .map(|f| f.trim().to_owned())
            .filter(|f| !f.is_empty());
        self.sound.volume = self.sound.volume.min(100);
        self
    }
}

// ---- Events ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Window {
    Session,
    Week,
}

#[derive(Debug, Clone, PartialEq)]
enum Event {
    TurnDone {
        label: String,
        still_working: u32,
    },
    NeedsInput {
        label: String,
        waiting: u32,
    },
    Reset {
        window: Window,
        label: String,
        percent: f64,
    },
}

impl Event {
    fn channels(&self, s: &NotifySettings) -> Channels {
        match self {
            Self::TurnDone { .. } => s.turn_done,
            Self::NeedsInput { .. } => s.needs_input,
            Self::Reset {
                window: Window::Session,
                ..
            } => s.session_reset,
            Self::Reset {
                window: Window::Week,
                ..
            } => s.week_reset,
        }
    }

    fn body(&self) -> String {
        match self {
            Self::TurnDone {
                label,
                still_working: 0,
            } => format!("{label}: Claude finished"),
            Self::TurnDone {
                label,
                still_working,
            } => format!("{label}: Claude finished ({still_working} still working)"),
            Self::NeedsInput { label, waiting: 1 } => format!("{label}: Claude needs your input"),
            Self::NeedsInput { label, waiting } => {
                format!("{label}: Claude needs your input ({waiting} sessions waiting)")
            }
            Self::Reset {
                window,
                label,
                percent,
            } => {
                let name = match window {
                    Window::Session => "session",
                    Window::Week => "weekly",
                };
                format!("{label}: {name} limit reset (was {percent:.0}%)")
            }
        }
    }

    /// Apprise message type.
    fn kind(&self) -> &'static str {
        match self {
            Self::TurnDone { .. } => "info",
            Self::NeedsInput { .. } => "warning",
            Self::Reset { .. } => "success",
        }
    }
}

/// A reset reminder waiting for its window to end.
#[derive(Debug, Clone, PartialEq)]
struct Armed {
    resets_at: DateTime<Utc>,
    label: String,
    /// Highest % seen in this window.
    percent: f64,
}

/// Detects events from snapshots. No I/O, so it's unit-tested directly.
#[derive(Debug, Default)]
struct Tracker {
    /// Session counts per account at the last snapshot; `None` before the
    /// first one, so start-up doesn't count as sessions finishing or waiting.
    sessions: Option<HashMap<String, SessionCounts>>,
    armed: HashMap<(String, Window), Armed>,
}

impl Tracker {
    /// Per account: `NeedsInput` when its waiting count rose, `TurnDone` when
    /// its working count dropped by more than that (a session that stopped
    /// for a permission prompt hasn't finished).
    fn session_events(&mut self, snapshot: &Snapshot) -> Vec<Event> {
        let mut events = Vec::new();
        if let Some(prev) = &self.sessions {
            for a in &snapshot.accounts {
                let Some(p) = prev.get(&a.id) else { continue };
                let now = a.sessions;
                let newly_waiting = now.waiting.saturating_sub(p.waiting);
                if newly_waiting > 0 {
                    events.push(Event::NeedsInput {
                        label: a.label.clone(),
                        waiting: now.waiting,
                    });
                }
                if p.active.saturating_sub(now.active) > newly_waiting {
                    events.push(Event::TurnDone {
                        label: a.label.clone(),
                        still_working: now.active,
                    });
                }
            }
        }
        self.sessions = Some(
            snapshot
                .accounts
                .iter()
                .map(|a| (a.id.clone(), a.sessions))
                .collect(),
        );
        events
    }

    /// Arms a reminder for every window at or over its threshold that
    /// hasn't reset yet.
    fn arm(&mut self, snapshot: &Snapshot, session_pct: f64, week_pct: f64, now: DateTime<Utc>) {
        for a in &snapshot.accounts {
            let Some(usage) = &a.usage else { continue };
            for (window, w, threshold) in [
                (Window::Session, &usage.session, session_pct),
                (Window::Week, &usage.week, week_pct),
            ] {
                let Some(w) = w else { continue };
                let Some(resets_at) = w.resets_at else {
                    continue;
                };
                if w.percent < threshold || resets_at <= now {
                    continue;
                }
                let key = (a.id.clone(), window);
                match self.armed.get_mut(&key) {
                    Some(armed) if (armed.resets_at - resets_at).abs() <= SAME_WINDOW => {
                        armed.percent = armed.percent.max(w.percent);
                        armed.label = a.label.clone();
                    }
                    _ => {
                        self.armed.insert(
                            key,
                            Armed {
                                resets_at,
                                label: a.label.clone(),
                                percent: w.percent,
                            },
                        );
                    }
                }
            }
        }
    }

    /// Removes and returns reminders whose window has reset by `now`, if
    /// they're still at or over the current threshold.
    fn due(&mut self, session_pct: f64, week_pct: f64, now: DateTime<Utc>) -> Vec<Event> {
        let mut events = Vec::new();
        self.armed.retain(|(_, window), armed| {
            if armed.resets_at > now {
                return true;
            }
            let threshold = match window {
                Window::Session => session_pct,
                Window::Week => week_pct,
            };
            if armed.percent >= threshold {
                events.push(Event::Reset {
                    window: *window,
                    label: armed.label.clone(),
                    percent: armed.percent,
                });
            }
            false
        });
        events
    }
}

// ---- Runtime ----

/// Managed as Tauri state.
pub struct Notifier {
    tracker: Mutex<Tracker>,
    client: reqwest::Client,
}

impl Notifier {
    pub fn new() -> Self {
        Self {
            tracker: Mutex::default(),
            client: crate::http_client(Duration::from_secs(10)),
        }
    }
}

/// Starts the reset-reminder clock.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            let s = settings(&app);
            let events = app.state::<Notifier>().tracker.lock().unwrap().due(
                s.session_reset_percent.into(),
                s.week_reset_percent.into(),
                Utc::now(),
            );
            dispatch(&app, &s, events);
        }
    });
}

/// Called for every published snapshot (`poller::publish`).
pub fn on_snapshot(app: &AppHandle, snapshot: &Snapshot) {
    let s = settings(app);
    let events = {
        let notifier = app.state::<Notifier>();
        let mut tracker = notifier.tracker.lock().unwrap();
        tracker.arm(
            snapshot,
            s.session_reset_percent.into(),
            s.week_reset_percent.into(),
            Utc::now(),
        );
        tracker.session_events(snapshot)
    };
    dispatch(app, &s, events);
}

fn settings(app: &AppHandle) -> NotifySettings {
    app.state::<SettingsStore>().get().notifications
}

fn dispatch(app: &AppHandle, s: &NotifySettings, events: Vec<Event>) {
    // One sound for a batch of events, so they don't play on top of each other.
    if events.iter().any(|e| e.channels(s).sound)
        && let Err(e) = app.emit_to(crate::widget::WINDOW, PLAY_SOUND_EVENT, &s.sound)
    {
        log::warn!("failed to emit {PLAY_SOUND_EVENT}: {e}");
    }
    for event in events {
        let channels = event.channels(s);
        if channels.desktop
            && let Err(e) = show_desktop(app, TITLE, &event.body())
        {
            log::warn!("desktop notification failed: {e}");
        }
        if !(channels.ntfy || channels.apprise) {
            continue;
        }
        let app = app.clone();
        let s = s.clone();
        tauri::async_runtime::spawn(async move {
            let notifier = app.state::<Notifier>();
            let client = &notifier.client;
            let (title, body, kind) = (TITLE, event.body(), event.kind());
            if channels.ntfy
                && !s.ntfy.topic.is_empty()
                && let Err(e) = send_ntfy(client, &s.ntfy, title, &body).await
            {
                log::warn!("ntfy notification failed: {e}");
            }
            if channels.apprise
                && !s.apprise.url.is_empty()
                && let Err(e) = send_apprise(client, &s.apprise, title, &body, kind).await
            {
                log::warn!("Apprise notification failed: {e}");
            }
        });
    }
}

/// Native popup (`tauri-plugin-notification`: D-Bus on Linux, toast on Windows).
fn show_desktop(app: &AppHandle, title: &str, body: &str) -> Result<(), String> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

/// JSON publish to the server root, so titles and bodies can be any UTF-8
/// (ntfy's header form needs ASCII).
async fn send_ntfy(
    client: &reqwest::Client,
    ntfy: &NtfySettings,
    title: &str,
    body: &str,
) -> Result<(), String> {
    web_url(&ntfy.server, "The ntfy server")?;
    if ntfy.token.is_some() && !ntfy.server.to_ascii_lowercase().starts_with("https://") {
        log::warn!("ntfy: sending the access token over unencrypted http");
    }
    let mut req = client.post(&ntfy.server).json(&json!({
        "topic": ntfy.topic,
        "title": title,
        "message": body,
    }));
    if let Some(token) = &ntfy.token {
        req = req.bearer_auth(token);
    }
    check(req.send().await).await
}

async fn send_apprise(
    client: &reqwest::Client,
    apprise: &AppriseSettings,
    title: &str,
    body: &str,
    kind: &str,
) -> Result<(), String> {
    web_url(&apprise.url, "The Apprise URL")?;
    let mut payload = json!({ "title": title, "body": body, "type": kind });
    if !apprise.urls.is_empty() {
        payload["urls"] = apprise.urls.clone().into();
    }
    check(client.post(&apprise.url).json(&payload).send().await).await
}

fn has_web_scheme(url: &str) -> bool {
    let url = url.to_ascii_lowercase();
    url.starts_with("https://") || url.starts_with("http://")
}

/// Only web URLs are posted to (the error doesn't repeat the URL: it may
/// hold an Apprise key).
fn web_url(url: &str, what: &str) -> Result<(), String> {
    if has_web_scheme(url) {
        Ok(())
    } else {
        Err(format!("{what} must start with https:// or http://."))
    }
}

/// Errors without the URL (it may hold an Apprise key) or any token.
async fn check(resp: reqwest::Result<reqwest::Response>) -> Result<(), String> {
    let resp = resp.map_err(|e| e.without_url().to_string())?;
    let status = resp.status();
    if status.is_success() {
        return Ok(());
    }
    let text = resp.text().await.unwrap_or_default();
    let detail: String = text.trim().chars().take(200).collect();
    Err(if detail.is_empty() {
        format!("HTTP {}", status.as_u16())
    } else {
        format!("HTTP {}: {detail}", status.as_u16())
    })
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    Ntfy,
    Apprise,
    Desktop,
}

/// Sends a test message to one channel with the saved settings.
#[tauri::command]
pub async fn test_notification(app: AppHandle, channel: Channel) -> Result<(), String> {
    let s = settings(&app);
    let notifier = app.state::<Notifier>();
    let client = &notifier.client;
    let body = "Test notification";
    match channel {
        Channel::Ntfy if s.ntfy.topic.is_empty() => Err("Set a topic first.".into()),
        Channel::Ntfy => send_ntfy(client, &s.ntfy, TITLE, body).await,
        Channel::Apprise if s.apprise.url.is_empty() => Err("Set the Apprise URL first.".into()),
        Channel::Apprise => send_apprise(client, &s.apprise, TITLE, body, "info").await,
        Channel::Desktop => show_desktop(&app, TITLE, body),
    }
}

/// The chosen custom sound file's bytes, for the webview to play. Only the
/// file picked with `pick_sound_file` can be read (the webview can't set
/// it), and only an audio file, so the webview can't read others.
#[tauri::command]
pub async fn read_custom_sound(app: AppHandle) -> Result<tauri::ipc::Response, String> {
    let path = settings(&app)
        .sound
        .custom_file
        .ok_or("Choose a sound file first.")?;
    if !is_sound_file(&path) {
        return Err(format!("{path} isn't an audio file."));
    }
    let size = tokio::fs::metadata(&path)
        .await
        .map_err(|e| format!("Can't read {path}: {e}"))?
        .len();
    if size > MAX_SOUND_BYTES {
        return Err(format!("{path} is too large (over 10 MB)."));
    }
    tokio::fs::read(&path)
        .await
        .map(tauri::ipc::Response::new)
        .map_err(|e| format!("Can't read {path}: {e}"))
}

fn is_sound_file(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SOUND_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Source;
    use crate::poller::{AccountUsage, Status};
    use crate::usage::{self, Usage};

    fn account(id: &str, active: u32, session: Option<(f64, DateTime<Utc>)>) -> AccountUsage {
        AccountUsage {
            id: id.into(),
            label: format!("L{id}"),
            dir: id.into(),
            source: Source::Detected,
            status: Status::Ok,
            message: None,
            usage: Some(Usage {
                session: session.map(|(percent, at)| usage::Window {
                    percent,
                    resets_at: Some(at),
                }),
                ..Usage::default()
            }),
            updated_at: None,
            plan: None,
            rate_limited: false,
            week_per_session: None,
            sessions: SessionCounts {
                active,
                ..SessionCounts::default()
            },
        }
    }

    fn snap(accounts: Vec<AccountUsage>) -> Snapshot {
        Snapshot {
            accounts,
            ..Snapshot::default()
        }
    }

    #[test]
    fn turn_done_on_drop_only() {
        let mut t = Tracker::default();
        // First snapshot: nothing, even with sessions.
        assert!(
            t.session_events(&snap(vec![account("a", 2, None)]))
                .is_empty()
        );
        // Rise: nothing.
        assert!(
            t.session_events(&snap(vec![account("a", 3, None)]))
                .is_empty()
        );
        // Drop: one event per account.
        assert_eq!(
            t.session_events(&snap(vec![account("a", 1, None), account("b", 0, None)])),
            [Event::TurnDone {
                label: "La".into(),
                still_working: 1
            }]
        );
        // New account "b" now known; its drop counts.
        t.session_events(&snap(vec![account("b", 1, None)]));
        assert_eq!(
            t.session_events(&snap(vec![account("b", 0, None)])).len(),
            1
        );
    }

    fn with_sessions(id: &str, active: u32, waiting: u32, idle: u32) -> AccountUsage {
        AccountUsage {
            sessions: SessionCounts {
                active,
                waiting,
                idle,
            },
            ..account(id, active, None)
        }
    }

    #[test]
    fn waiting_is_needs_input_not_turn_done() {
        let mut t = Tracker::default();
        // First snapshot: nothing, even with a waiting session.
        assert!(
            t.session_events(&snap(vec![with_sessions("a", 2, 1, 0)]))
                .is_empty()
        );
        // A working session stops for a permission prompt.
        assert_eq!(
            t.session_events(&snap(vec![with_sessions("a", 1, 2, 0)])),
            [Event::NeedsInput {
                label: "La".into(),
                waiting: 2
            }]
        );
        // Approved: back to working, nothing.
        assert!(
            t.session_events(&snap(vec![with_sessions("a", 2, 1, 0)]))
                .is_empty()
        );
        // One finishes while another starts waiting: both.
        assert_eq!(
            t.session_events(&snap(vec![with_sessions("a", 0, 2, 1)])),
            [
                Event::NeedsInput {
                    label: "La".into(),
                    waiting: 2
                },
                Event::TurnDone {
                    label: "La".into(),
                    still_working: 0
                }
            ]
        );
        // Waiting session answered and its turn ends: nothing (never working
        // in between at a snapshot).
        assert!(
            t.session_events(&snap(vec![with_sessions("a", 0, 1, 2)]))
                .is_empty()
        );
    }

    #[test]
    fn needs_input_body() {
        let one = Event::NeedsInput {
            label: "L".into(),
            waiting: 1,
        };
        assert_eq!(one.body(), "L: Claude needs your input");
        let two = Event::NeedsInput {
            label: "L".into(),
            waiting: 2,
        };
        assert_eq!(
            two.body(),
            "L: Claude needs your input (2 sessions waiting)"
        );
    }

    #[test]
    fn reset_reminder_fires_once_at_reset() {
        let now = Utc::now();
        let at = now + TimeDelta::minutes(10);
        let mut t = Tracker::default();
        // Below threshold: not armed.
        t.arm(
            &snap(vec![account("a", 0, Some((80.0, at)))]),
            90.0,
            90.0,
            now,
        );
        assert!(t.armed.is_empty());
        t.arm(
            &snap(vec![account("a", 0, Some((91.0, at)))]),
            90.0,
            90.0,
            now,
        );
        // Jittered reset time: same window, peak kept.
        let jitter = at + TimeDelta::milliseconds(400);
        t.arm(
            &snap(vec![account("a", 0, Some((95.0, jitter)))]),
            90.0,
            90.0,
            now,
        );
        assert_eq!(t.armed.len(), 1);
        assert!(t.due(90.0, 90.0, now).is_empty());
        let fired = t.due(90.0, 90.0, at + TimeDelta::seconds(1));
        assert_eq!(
            fired,
            [Event::Reset {
                window: Window::Session,
                label: "La".into(),
                percent: 95.0
            }]
        );
        assert!(t.due(90.0, 90.0, at + TimeDelta::hours(1)).is_empty());
    }

    #[test]
    fn reset_reminder_respects_raised_threshold_and_past_times() {
        let now = Utc::now();
        let mut t = Tracker::default();
        // Already reset: not armed.
        t.arm(
            &snap(vec![account(
                "a",
                0,
                Some((99.0, now - TimeDelta::seconds(1))),
            )]),
            90.0,
            90.0,
            now,
        );
        assert!(t.armed.is_empty());
        let at = now + TimeDelta::minutes(1);
        t.arm(
            &snap(vec![account("a", 0, Some((92.0, at)))]),
            90.0,
            90.0,
            now,
        );
        // Threshold raised before the reset: dropped silently.
        assert!(t.due(95.0, 90.0, at).is_empty());
        assert!(t.armed.is_empty());
    }

    #[test]
    fn settings_defaults_and_sanitize() {
        let s: NotifySettings = serde_json::from_str(r#"{"turnDone": {"ntfy": true}}"#).unwrap();
        assert!(s.turn_done.ntfy && !s.turn_done.apprise);
        assert_eq!(s.ntfy.server, DEFAULT_NTFY_SERVER);
        assert_eq!(s.session_reset_percent, 90);

        let s = NotifySettings {
            ntfy: NtfySettings {
                server: " https://example.com/ ".into(),
                topic: " t ".into(),
                token: Some("  ".into()),
            },
            session_reset_percent: 0,
            week_reset_percent: 500,
            ..NotifySettings::default()
        }
        .sanitized();
        assert_eq!(s.ntfy.server, "https://example.com");
        assert_eq!(s.ntfy.topic, "t");
        assert_eq!(s.ntfy.token, None);
        assert_eq!((s.session_reset_percent, s.week_reset_percent), (1, 100));

        let s = NotifySettings {
            ntfy: NtfySettings {
                server: "".into(),
                ..NtfySettings::default()
            },
            ..NotifySettings::default()
        }
        .sanitized();
        assert_eq!(s.ntfy.server, DEFAULT_NTFY_SERVER);

        let s = NotifySettings {
            sound: SoundSettings {
                choice: " ".into(),
                custom_file: Some(" ".into()),
                volume: 250,
            },
            ..NotifySettings::default()
        }
        .sanitized();
        assert_eq!(s.sound.choice, DEFAULT_SOUND);
        assert_eq!(s.sound.custom_file, None);
        assert_eq!(s.sound.volume, 100);
    }

    #[test]
    fn messages() {
        let e = Event::Reset {
            window: Window::Week,
            label: "Work".into(),
            percent: 91.4,
        };
        assert_eq!(e.body(), "Work: weekly limit reset (was 91%)");
        let e = Event::TurnDone {
            label: "Work".into(),
            still_working: 0,
        };
        assert_eq!(e.body(), "Work: Claude finished");
    }

    #[test]
    fn only_web_urls_and_audio_files() {
        assert!(web_url("https://ntfy.sh", "x").is_ok());
        assert!(web_url("HTTP://host:8000/notify", "x").is_ok());
        assert!(web_url("file:///etc/passwd", "x").is_err());
        assert!(web_url("ntfy.sh", "x").is_err());
        let server = |s: &str| {
            NotifySettings {
                ntfy: NtfySettings {
                    server: s.into(),
                    ..NtfySettings::default()
                },
                ..NotifySettings::default()
            }
            .sanitized()
            .ntfy
            .server
        };
        assert_eq!(server("ntfy.example.com/"), "https://ntfy.example.com");
        assert_eq!(server("http://local:80"), "http://local:80");
        assert_eq!(server("ftp://x"), "ftp://x"); // kept, rejected when sending
        assert!(is_sound_file("/a/b/Chime.MP3"));
        assert!(!is_sound_file("/home/u/.claude/.credentials.json"));
        assert!(!is_sound_file("/a/noext"));
    }
}
