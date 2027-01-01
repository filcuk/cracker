//! Persisted user settings (`<app config dir>/settings.json`) and applying
//! them to the running app. All changes go through [`update`], which saves,
//! applies and notifies windows (`settings-changed`).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use crate::accounts::AccountOptions;
use crate::notify::NotifySettings;
use crate::poller::{PollConfig, Poller};

pub const EVENT: &str = "settings-changed";
const FILE: &str = "settings.json";
pub const MIN_INTERVAL_SECS: u64 = 60;
pub const MAX_INTERVAL_SECS: u64 = 30 * 60;
/// Longest auto-minimise or collapse delay offered in Settings.
pub const MAX_AUTO_MINI_DELAY_SECS: u64 = 300;
/// 100 years; keeps the cutoff date in range.
pub const MAX_HISTORY_RETENTION_DAYS: u32 = 36_500;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// Extra Claude config folders added by the user.
    pub manual_dirs: Vec<PathBuf>,
    /// Label overrides, keyed by account id (folder path).
    pub labels: HashMap<String, String>,
    /// Hidden account ids.
    pub hidden: Vec<String>,
    /// Detected folders seen logged in, so one that logs out shows *Not
    /// logged in* instead of disappearing (kept up to date by the poller).
    pub seen_detected: Vec<PathBuf>,
    pub poll_interval_secs: u64,
    /// Fetch every `poll_interval_secs`; off: only on *Refresh now* (and
    /// once for an account never fetched). The interval is kept for turning
    /// it back on.
    pub auto_refresh: bool,
    /// When the widget stays above other windows (see [`OnTop`]). Older files
    /// stored a bool as `alwaysOnTop`.
    #[serde(alias = "alwaysOnTop", deserialize_with = "on_top_lenient")]
    pub keep_on_top: OnTop,
    /// Compact one-line widget showing session rings only.
    pub mini_mode: bool,
    /// What happens when no Claude Code session is working (see [`AutoMode`]).
    /// Older files stored a bool as `autoMini`.
    #[serde(alias = "autoMini", deserialize_with = "auto_mode_lenient")]
    pub auto_mode: AutoMode,
    /// Wait after the last session stops before auto-minimising (0: at once).
    pub auto_mini_delay_secs: u64,
    /// With [`AutoMode::Collapse`] or [`AutoMode::Mini`], collapse an idle
    /// account's card this long after its last working session stops. Not
    /// tied to `auto_mini_delay_secs`: if it's longer, the widget just goes
    /// mini first. Older files used `null` for "never" (read as the maximum).
    #[serde(deserialize_with = "collapse_delay_lenient")]
    pub collapse_idle_delay_secs: u64,
    /// Days of usage history to keep (`history.rs`); 0 = forever.
    pub history_retention_days: u32,
    /// Record usage endpoint figures, fetch results and plan changes.
    pub track_usage: bool,
    /// Record local Claude Code data: transcript token use, session activity.
    pub track_sessions: bool,
    /// Translucent widget background; off = opaque.
    pub transparent: bool,
    /// Charts panel below the accounts in the full view.
    pub show_charts: bool,
    /// Chart locked by clicking its pill (`ChartsPanel` id); `None`: the
    /// panel follows hover.
    pub chart_lock: Option<String>,
    /// Look for a newer release on GitHub daily (`updates.rs`).
    pub check_for_updates: bool,
    /// The point of the widget that stays put when its size changes.
    #[serde(deserialize_with = "anchor_lenient")]
    pub widget_anchor: Anchor,
    /// Alerts: channels, events and thresholds (`notify.rs`).
    pub notifications: NotifySettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            manual_dirs: Vec::new(),
            labels: HashMap::new(),
            hidden: Vec::new(),
            seen_detected: Vec::new(),
            poll_interval_secs: 180,
            auto_refresh: true,
            keep_on_top: OnTop::Always,
            mini_mode: false,
            auto_mode: AutoMode::Mini,
            auto_mini_delay_secs: 30,
            collapse_idle_delay_secs: 15,
            history_retention_days: 90,
            // Local history is opt-in.
            track_usage: false,
            track_sessions: false,
            transparent: false,
            show_charts: false,
            chart_lock: None,
            check_for_updates: true,
            widget_anchor: Anchor::TopLeft,
            notifications: NotifySettings::default(),
        }
    }
}

/// Auto-minimise level, picked from the widget's wand (and its hover menu)
/// or in Settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AutoMode {
    #[default]
    Off,
    /// Collapse idle accounts in the full view; never go mini.
    Collapse,
    /// Collapse idle accounts, and go mini when no session is working.
    Mini,
}

/// Keep-on-top mode, picked from the widget's pin (and its hover menu), the
/// tray or Settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnTop {
    Off,
    #[default]
    Always,
    /// Only while a Claude Code session is working.
    Working,
}

impl OnTop {
    /// Whether the widget is on top now; `busy`: any session working
    /// (`None` before the first count).
    pub fn applies(self, busy: Option<bool>) -> bool {
        match self {
            OnTop::Off => false,
            OnTop::Always => true,
            OnTop::Working => busy == Some(true),
        }
    }
}
/// The point of the widget that stays put when it resizes to its content
/// (full/mini switch, cards collapsing, accounts coming and going).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Anchor {
    #[default]
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

impl Anchor {
    /// Horizontal and vertical position of the anchor in the widget, 0 to 1.
    pub fn factors(self) -> (f64, f64) {
        match self {
            Anchor::TopLeft => (0.0, 0.0),
            Anchor::Top => (0.5, 0.0),
            Anchor::TopRight => (1.0, 0.0),
            Anchor::Left => (0.0, 0.5),
            Anchor::Center => (0.5, 0.5),
            Anchor::Right => (1.0, 0.5),
            Anchor::BottomLeft => (0.0, 1.0),
            Anchor::Bottom => (0.5, 1.0),
            Anchor::BottomRight => (1.0, 1.0),
        }
    }
}

/// Unknown anchor names fall back to the default rather than failing the file.
fn anchor_lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Anchor, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}

/// Accepts the mode name or the old `alwaysOnTop` bool; anything else is
/// the default.
fn on_top_lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<OnTop, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Bool(on) => {
            if on {
                OnTop::Always
            } else {
                OnTop::Off
            }
        }
        v => serde_json::from_value(v).unwrap_or_default(),
    })
}

/// Accepts the level name or the old `autoMini` bool; anything else is `Off`.
fn auto_mode_lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<AutoMode, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Bool(true) => AutoMode::Mini,
        v => serde_json::from_value(v).unwrap_or_default(),
    })
}

/// Accepts seconds or the old `null` ("never"), read as the longest delay.
fn collapse_delay_lenient<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    Ok(Option::<u64>::deserialize(d)?.unwrap_or(MAX_AUTO_MINI_DELAY_SECS))
}

impl Settings {
    /// Normalise user input: clamp the interval, drop blanks and duplicates.
    pub fn sanitized(mut self) -> Self {
        self.poll_interval_secs = self
            .poll_interval_secs
            .clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS);
        self.auto_mini_delay_secs = self.auto_mini_delay_secs.min(MAX_AUTO_MINI_DELAY_SECS);
        self.collapse_idle_delay_secs = self.collapse_idle_delay_secs.min(MAX_AUTO_MINI_DELAY_SECS);
        self.history_retention_days = self.history_retention_days.min(MAX_HISTORY_RETENTION_DAYS);
        self.notifications = self.notifications.sanitized();

        let mut seen = HashSet::new();
        self.manual_dirs = self
            .manual_dirs
            .into_iter()
            .filter(|d| !d.as_os_str().is_empty())
            .filter(|d| seen.insert(d.clone()))
            .collect();

        self.labels = self
            .labels
            .into_iter()
            .map(|(k, v)| (k, v.trim().to_owned()))
            .filter(|(_, v)| !v.is_empty())
            .collect();

        let mut seen = HashSet::new();
        self.hidden.retain(|id| seen.insert(id.clone()));
        self
    }

    pub fn poll_config(&self) -> PollConfig {
        PollConfig {
            interval: Duration::from_secs(self.poll_interval_secs),
            auto: self.auto_refresh,
            accounts: AccountOptions {
                manual_dirs: self.manual_dirs.clone(),
                labels: self.labels.clone(),
                hidden: self.hidden.iter().cloned().collect(),
                seen_detected: self.seen_detected.clone(),
            },
        }
    }
}

pub struct SettingsStore {
    path: Option<PathBuf>,
    current: Mutex<Settings>,
    /// Held through a whole [`update`], so concurrent ones (commands, tray,
    /// auto-minimise) can't lose each other's changes.
    updating: Mutex<()>,
}

impl SettingsStore {
    /// Load from `dir/settings.json`; missing or unreadable files give defaults.
    pub fn load(dir: Option<PathBuf>) -> Self {
        let path = dir.map(|d| d.join(FILE));
        let settings = path.as_deref().map(read).unwrap_or_default();
        Self {
            path,
            current: Mutex::new(settings),
            updating: Mutex::new(()),
        }
    }

    pub fn get(&self) -> Settings {
        self.current.lock().unwrap().clone()
    }

    /// Replace and save.
    fn replace(&self, new: Settings) {
        *self.current.lock().unwrap() = new.clone();
        if let Some(path) = &self.path
            && let Err(e) = write_json(path, &new)
        {
            log::warn!("failed to save settings to {}: {e}", path.display());
        }
    }
}

/// Missing file: defaults. Invalid file: defaults too, after moving it to
/// `settings.json.bad`, so the next save doesn't overwrite the user's folders,
/// labels and notification setup without a trace.
fn read(path: &Path) -> Settings {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Settings::default();
    };
    match serde_json::from_str::<Settings>(&text) {
        Ok(s) => s.sanitized(),
        Err(e) => {
            let bad = path.with_extension("json.bad");
            log::warn!(
                "invalid settings file {} ({e}); moved to {} and using defaults",
                path.display(),
                bad.display()
            );
            if let Err(e) = std::fs::rename(path, &bad) {
                log::warn!("failed to move the invalid settings file: {e}");
            }
            Settings::default()
        }
    }
}

/// The settings the user edited (`edited`, from a copy of `base`) applied to
/// `current`: only top-level fields that differ between `base` and
/// `edited` are taken, so changes made meanwhile elsewhere (the widget's
/// buttons, the tray, auto-minimise) aren't reverted by a stale copy.
///
/// Takes the page's JSON as is, so a field it got wrong is reported by name
/// (`Err`) instead of rejecting the whole command before it runs.
pub fn merge_edits(
    current: &Settings,
    base: &serde_json::Value,
    edited: &serde_json::Value,
) -> Result<Settings, String> {
    use serde_json::{Map, Value};
    let (Value::Object(base), Value::Object(edited)) = (base, edited) else {
        return Err("settings edit is not an object".into());
    };
    let mut merged = match serde_json::to_value(current) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let mut changed = Map::new();
    for (key, value) in edited {
        if base.get(key) != Some(value) {
            merged.insert(key.clone(), value.clone());
            changed.insert(key.clone(), value.clone());
        }
    }
    serde_json::from_value(Value::Object(merged)).map_err(|e| {
        // Name the changed field that doesn't parse on its own.
        let field = changed.into_iter().find_map(|(key, value)| {
            let one = Value::Object(Map::from_iter([(key.clone(), value)]));
            serde_json::from_value::<Settings>(one)
                .is_err()
                .then_some(key)
        });
        match field {
            Some(field) => format!("invalid value for `{field}`: {e}"),
            None => e.to_string(),
        }
    })
}

/// Write JSON via a temp file + rename so a crash can't leave a half-written file.
pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::OpenOptions::new();
    file.write(true).create(true).truncate(true);
    // Only the user can read it: settings hold notification tokens and URLs.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    std::io::Write::write_all(&mut file.open(&tmp)?, &serde_json::to_vec_pretty(value)?)?;
    std::fs::rename(&tmp, path)
}

/// Change settings: sanitise, save, apply what changed, notify windows.
/// Updates run one at a time (see `SettingsStore::updating`).
pub fn update(app: &AppHandle, change: impl FnOnce(&mut Settings)) -> Settings {
    let store = app.state::<SettingsStore>();
    let new = {
        let _updating = store.updating.lock().unwrap();
        let old = store.get();
        let mut new = old.clone();
        change(&mut new);
        // Choosing auto-minimise (wand, menu or Settings) applies it right
        // away, once sessions have been counted.
        if new.auto_mode == AutoMode::Mini
            && old.auto_mode != AutoMode::Mini
            && let Some(busy) = crate::widget::sessions_busy(app)
        {
            new.mini_mode = !busy;
        }
        let new = new.sanitized();
        store.replace(new.clone());
        apply_changes(app, &old, &new);
        new
    };
    if let Err(e) = app.emit(EVENT, &new) {
        log::warn!("failed to emit {EVENT}: {e}");
    }
    new
}

/// Push what changed into the running app. (At startup the poller is built
/// from the loaded settings; always-on-top and mini mode are applied directly.)
fn apply_changes(app: &AppHandle, old: &Settings, new: &Settings) {
    if old.keep_on_top != new.keep_on_top {
        crate::widget::apply_keep_on_top(app, new.keep_on_top);
    }
    // Any mode or level change, by hand or automatic, overrides a pending
    // auto-minimise.
    if old.mini_mode != new.mini_mode || old.auto_mode != new.auto_mode {
        crate::widget::cancel_pending(app);
    }
    if old.mini_mode != new.mini_mode {
        crate::widget::apply_mini_mode(app, new.mini_mode);
    }
    if old.history_retention_days != new.history_retention_days {
        app.state::<crate::history::History>()
            .set_retention(new.history_retention_days);
    }
    if (old.track_usage, old.track_sessions) != (new.track_usage, new.track_sessions) {
        app.state::<crate::history::History>()
            .set_tracking(new.track_usage, new.track_sessions);
    }
    if old.check_for_updates != new.check_for_updates {
        crate::updates::on_setting(app, new.check_for_updates);
    }
    let config = new.poll_config();
    if old.poll_config() != config {
        app.state::<Arc<Poller>>().set_config(config);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_invalid_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(&dir.path().join(FILE)), Settings::default());
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert_eq!(read(&dir.path().join(FILE)), Settings::default());
    }

    #[test]
    fn partial_file_fills_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(&path, r#"{"alwaysOnTop": false, "unknown": 1}"#).unwrap();
        let s = read(&path);
        assert_eq!(
            s.keep_on_top,
            OnTop::Off,
            "saved value wins over the default"
        );
        assert_eq!(s.poll_interval_secs, 180);
        assert!(!s.transparent, "transparency is off by default");
        assert_eq!(s.auto_mini_delay_secs, 30);
        assert_eq!(s.history_retention_days, 90);
        assert_eq!(s.collapse_idle_delay_secs, 15);
        assert_eq!(s.auto_mode, AutoMode::Mini);
        assert!(
            !s.track_usage && !s.track_sessions,
            "tracking is off by default"
        );
        assert_eq!(Settings::default().keep_on_top, OnTop::Always);
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join(FILE);
        let s = Settings {
            manual_dirs: vec!["/a".into()],
            labels: HashMap::from([("/a".into(), "Work".into())]),
            hidden: vec!["/b".into()],
            seen_detected: vec!["/c".into()],
            poll_interval_secs: 120,
            auto_refresh: false,
            keep_on_top: OnTop::Working,
            mini_mode: true,
            auto_mode: AutoMode::Collapse,
            auto_mini_delay_secs: 30,
            collapse_idle_delay_secs: 60,
            history_retention_days: 0,
            track_usage: false,
            track_sessions: false,
            transparent: false,
            show_charts: true,
            chart_lock: Some("projects".into()),
            check_for_updates: false,
            widget_anchor: Anchor::BottomRight,
            notifications: NotifySettings {
                session_reset_percent: 95,
                ..NotifySettings::default()
            },
        };
        write_json(&path, &s).unwrap();
        assert_eq!(read(&path), s);
    }

    #[test]
    fn sanitize() {
        let s = Settings {
            manual_dirs: vec!["/a".into(), "".into(), "/a".into(), "/b".into()],
            labels: HashMap::from([("/a".into(), "  Work ".into()), ("/b".into(), "  ".into())]),
            hidden: vec!["/x".into(), "/x".into()],
            seen_detected: Vec::new(),
            poll_interval_secs: 1,
            auto_refresh: true,
            keep_on_top: OnTop::Off,
            mini_mode: false,
            auto_mode: AutoMode::Off,
            auto_mini_delay_secs: 10,
            collapse_idle_delay_secs: 0,
            history_retention_days: 90,
            track_usage: true,
            track_sessions: true,
            transparent: true,
            show_charts: false,
            chart_lock: None,
            check_for_updates: true,
            widget_anchor: Anchor::TopLeft,
            notifications: NotifySettings::default(),
        }
        .sanitized();
        assert_eq!(s.manual_dirs, [PathBuf::from("/a"), PathBuf::from("/b")]);
        assert_eq!(s.labels, HashMap::from([("/a".into(), "Work".into())]));
        assert_eq!(s.hidden, ["/x"]);
        assert_eq!(s.poll_interval_secs, MIN_INTERVAL_SECS);

        let s = Settings {
            poll_interval_secs: 1_000_000,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.poll_interval_secs, MAX_INTERVAL_SECS);

        let s = Settings {
            auto_mini_delay_secs: 9999,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.auto_mini_delay_secs, MAX_AUTO_MINI_DELAY_SECS);

        // The collapse delay is clamped on its own, not to the minimise delay.
        let s = Settings {
            collapse_idle_delay_secs: 9999,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.collapse_idle_delay_secs, MAX_AUTO_MINI_DELAY_SECS);
        let s = Settings {
            collapse_idle_delay_secs: 60,
            auto_mini_delay_secs: 10,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.collapse_idle_delay_secs, 60);

        let s = Settings {
            history_retention_days: u32::MAX,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(s.history_retention_days, MAX_HISTORY_RETENTION_DAYS);
    }

    #[test]
    fn unknown_anchor_falls_back_to_top_left() {
        let parse = |json: &str| serde_json::from_str::<Settings>(json).unwrap();
        assert_eq!(
            parse(r#"{"widgetAnchor": "bottom-right"}"#).widget_anchor,
            Anchor::BottomRight
        );
        assert_eq!(
            parse(r#"{"widgetAnchor": "nowhere"}"#).widget_anchor,
            Anchor::TopLeft
        );
        assert_eq!(
            parse(r#"{"widgetAnchor": 3}"#).widget_anchor,
            Anchor::TopLeft
        );
    }

    #[test]
    fn reads_old_auto_mini_fields() {
        let parse = |json: &str| serde_json::from_str::<Settings>(json).unwrap();
        let s = parse(r#"{"autoMini": true, "collapseIdleDelaySecs": null}"#);
        assert_eq!(s.auto_mode, AutoMode::Mini);
        assert_eq!(s.collapse_idle_delay_secs, MAX_AUTO_MINI_DELAY_SECS);
        let s = parse(r#"{"autoMini": false, "collapseIdleDelaySecs": 5}"#);
        assert_eq!(s.auto_mode, AutoMode::Off);
        assert_eq!(s.collapse_idle_delay_secs, 5);
        assert_eq!(
            parse(r#"{"autoMode": "collapse"}"#).auto_mode,
            AutoMode::Collapse
        );
        assert_eq!(parse(r#"{"autoMode": "bogus"}"#).auto_mode, AutoMode::Off);
    }

    #[test]
    fn reads_keep_on_top_and_old_bool() {
        let parse = |json: &str| serde_json::from_str::<Settings>(json).unwrap().keep_on_top;
        assert_eq!(parse(r#"{"alwaysOnTop": true}"#), OnTop::Always);
        assert_eq!(parse(r#"{"alwaysOnTop": false}"#), OnTop::Off);
        assert_eq!(parse(r#"{"keepOnTop": "working"}"#), OnTop::Working);
        assert_eq!(parse(r#"{"keepOnTop": "sometimes"}"#), OnTop::Always);
        assert_eq!(parse("{}"), OnTop::Always);
    }

    #[test]
    fn on_top_applies_per_mode() {
        for busy in [None, Some(false), Some(true)] {
            assert!(!OnTop::Off.applies(busy));
            assert!(OnTop::Always.applies(busy));
            assert_eq!(OnTop::Working.applies(busy), busy == Some(true));
        }
    }

    #[test]
    fn merge_keeps_changes_made_meanwhile() {
        let base = Settings::default();
        // The page edits a label; meanwhile the widget switched to mini.
        let mut edited = base.clone();
        edited.labels.insert("/a".into(), "Work".into());
        let current = Settings {
            mini_mode: true,
            ..base.clone()
        };
        let json = |s: &Settings| serde_json::to_value(s).unwrap();
        let merged = merge_edits(&current, &json(&base), &json(&edited)).unwrap();
        assert!(merged.mini_mode, "not reverted");
        assert_eq!(merged.labels["/a"], "Work");
        // A field the page did change wins.
        let edited = Settings {
            mini_mode: false,
            keep_on_top: OnTop::Working,
            ..base.clone()
        };
        let merged = merge_edits(&current, &json(&base), &json(&edited)).unwrap();
        assert!(merged.keep_on_top == OnTop::Working && merged.mini_mode);
    }

    #[test]
    fn merge_reports_a_bad_field_by_name() {
        let current = Settings::default();
        let base = serde_json::to_value(&current).unwrap();
        let mut edited = base.clone();
        edited["pollIntervalSecs"] = serde_json::json!(90.5);
        let err = merge_edits(&current, &base, &edited).unwrap_err();
        assert!(err.contains("`pollIntervalSecs`"), "{err}");
        // A bad field the page didn't change (stale, unparseable copy) is ignored.
        let mut base = base;
        base["historyRetentionDays"] = serde_json::json!("x");
        let mut edited = base.clone();
        edited["transparent"] = serde_json::json!(true);
        let merged = merge_edits(&current, &base, &edited).unwrap();
        assert!(merged.transparent);
        assert_eq!(merged.history_retention_days, 90);
        assert!(merge_edits(&current, &serde_json::json!(1), &edited).is_err());
    }

    #[test]
    fn invalid_file_is_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(&path, r#"{"pollIntervalSecs": "soon"}"#).unwrap();
        assert_eq!(read(&path), Settings::default());
        assert!(!path.exists());
        let bad = std::fs::read_to_string(dir.path().join("settings.json.bad")).unwrap();
        assert!(bad.contains("soon"));
    }
}
