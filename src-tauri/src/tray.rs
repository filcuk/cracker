//! Tray icon and menu. The menu lists every account's usage as text items, so
//! it works on Linux (AppIndicator: menu only, no click events) as well as
//! Windows, where a left click also toggles the widget.

use std::fmt::Display;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Local, TimeZone, Utc};
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::poller::{AccountUsage, Poller, Snapshot, Status};
use crate::settings::{OnTop, SettingsStore};
use crate::widget::{self, WidgetState};

const TRAY_ID: &str = "main";
const ID_REFRESH: &str = "refresh";
const ID_TOGGLE: &str = "toggle-widget";
/// *Keep on top* submenu: one check item per mode.
const ON_TOP_ITEMS: [(&str, OnTop, &str); 3] = [
    ("on-top-off", OnTop::Off, "Off"),
    ("on-top-always", OnTop::Always, "Always"),
    ("on-top-working", OnTop::Working, "While working"),
];
const ID_MINI: &str = "mini-mode";
const ID_SETTINGS: &str = "settings";
const ID_QUIT: &str = "quit";

/// Last menu content, so we only rebuild when something visible changed
/// (rebuilding closes an open menu on some platforms).
#[derive(Default)]
pub struct TrayState {
    last: Mutex<Option<MenuModel>>,
}

#[derive(Debug, Clone, PartialEq)]
struct MenuModel {
    /// Disabled text lines; `None` is a separator.
    info: Vec<Option<String>>,
    tooltip: String,
    widget_visible: bool,
    on_top: OnTop,
    mini: bool,
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    app.manage(TrayState::default());
    let builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Claude usage")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| on_menu(app, event.id().as_ref()))
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                widget::toggle(tray.app_handle());
            }
        })
        // The flat logo: the shaded app icon's soft shadow turns into a dark
        // halo at tray size.
        .icon(tauri::include_image!("icons/tray.png"));
    let model = current_model(app);
    builder.menu(&build_menu(app, &model)?).build(app)?;
    *app.state::<TrayState>().last.lock().unwrap() = Some(model);
    Ok(())
}

/// Rebuild the menu and tooltip from current state, if anything changed.
/// Always runs on the main thread: menus are built there anyway, and
/// serialising updates avoids lock-vs-main-thread deadlocks.
pub fn refresh(app: &AppHandle) {
    let handle = app.clone();
    if let Err(e) = app.run_on_main_thread(move || refresh_now(&handle)) {
        log::warn!("failed to schedule tray update: {e}");
    }
}

fn refresh_now(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let model = current_model(app);
    let state = app.state::<TrayState>();
    let mut last = state.last.lock().unwrap();
    if last.as_ref() == Some(&model) {
        return;
    }
    let result = build_menu(app, &model).and_then(|menu| {
        tray.set_menu(Some(menu))?;
        tray.set_tooltip(Some(&model.tooltip))
    });
    match result {
        Ok(()) => *last = Some(model),
        Err(e) => log::warn!("failed to update tray: {e}"),
    }
}

fn on_menu(app: &AppHandle, id: &str) {
    match id {
        ID_REFRESH => app.state::<Arc<Poller>>().refresh(),
        ID_TOGGLE => widget::toggle(app),
        ID_MINI => {
            let on = !app.state::<WidgetState>().mini_mode();
            widget::set_mini_mode(app, on);
        }
        ID_SETTINGS => crate::settings_ui::open(app),
        ID_QUIT => app.exit(0),
        _ => {
            if let Some((_, mode, _)) = ON_TOP_ITEMS.iter().find(|(item, ..)| *item == id) {
                widget::set_keep_on_top(app, *mode);
            }
        }
    }
}

fn current_model(app: &AppHandle) -> MenuModel {
    let snapshot = app.state::<Arc<Poller>>().snapshot();
    let now = Local::now();
    MenuModel {
        info: info_lines(&snapshot, now),
        tooltip: tooltip(&snapshot),
        widget_visible: widget::is_visible(app),
        on_top: app.state::<SettingsStore>().get().keep_on_top,
        mini: app.state::<WidgetState>().mini_mode(),
    }
}

/// Menu text shown as is: `&` marks a mnemonic in menus (Windows, GTK),
/// so an account label like "R&D" needs it doubled.
fn menu_text(text: &str) -> String {
    text.replace('&', "&&")
}

fn build_menu(app: &AppHandle, model: &MenuModel) -> tauri::Result<Menu<Wry>> {
    let mut items: Vec<Box<dyn IsMenuItem<Wry>>> = Vec::new();
    for (i, line) in model.info.iter().enumerate() {
        match line {
            Some(text) => items.push(Box::new(MenuItem::with_id(
                app,
                format!("info-{i}"),
                menu_text(text),
                false,
                None::<&str>,
            )?)),
            None => items.push(Box::new(PredefinedMenuItem::separator(app)?)),
        }
    }
    let toggle_text = if model.widget_visible {
        "Hide widget"
    } else {
        "Show widget"
    };
    items.push(Box::new(MenuItem::with_id(
        app,
        ID_REFRESH,
        "Refresh now",
        true,
        None::<&str>,
    )?));
    items.push(Box::new(MenuItem::with_id(
        app,
        ID_TOGGLE,
        toggle_text,
        true,
        None::<&str>,
    )?));
    let on_top: Vec<CheckMenuItem<Wry>> = ON_TOP_ITEMS
        .iter()
        .map(|(id, mode, text)| {
            CheckMenuItem::with_id(app, *id, *text, true, model.on_top == *mode, None::<&str>)
        })
        .collect::<tauri::Result<_>>()?;
    let on_top_refs: Vec<&dyn IsMenuItem<Wry>> =
        on_top.iter().map(|i| i as &dyn IsMenuItem<Wry>).collect();
    items.push(Box::new(Submenu::with_items(
        app,
        "Keep on top",
        true,
        &on_top_refs,
    )?));
    items.push(Box::new(CheckMenuItem::with_id(
        app,
        ID_MINI,
        "Mini mode",
        true,
        model.mini,
        None::<&str>,
    )?));
    items.push(Box::new(MenuItem::with_id(
        app,
        ID_SETTINGS,
        "Settings…",
        true,
        None::<&str>,
    )?));
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(MenuItem::with_id(
        app,
        ID_QUIT,
        "Quit",
        true,
        None::<&str>,
    )?));

    let refs: Vec<&dyn IsMenuItem<Wry>> = items.iter().map(|b| b.as_ref()).collect();
    Menu::with_items(app, &refs)
}

/// Per account: label, session line, week line (or status), then a separator.
fn info_lines<Tz: TimeZone>(snapshot: &Snapshot, now: DateTime<Tz>) -> Vec<Option<String>>
where
    Tz::Offset: Display,
{
    if snapshot.accounts.is_empty() {
        return vec![Some("No Claude accounts found".into()), None];
    }
    let mut out = Vec::new();
    for a in &snapshot.accounts {
        out.push(Some(a.label.clone()));
        out.extend(account_lines(a, &now).into_iter().map(Some));
        out.push(None);
    }
    out
}

fn account_lines<Tz: TimeZone>(a: &AccountUsage, now: &DateTime<Tz>) -> Vec<String>
where
    Tz::Offset: Display,
{
    let mut lines = Vec::new();
    if let Some(u) = &a.usage {
        let session = u.session.as_ref();
        let week = u.week.as_ref();
        lines.push(format!(
            "    Session {}{}",
            pct(session.map(|w| w.percent)),
            session
                .and_then(|w| w.resets_at)
                .map(|t| format!(" · {}", reset_time(t, now)))
                .unwrap_or_default()
        ));
        lines.push(format!(
            "    Week {}{}",
            pct(week.map(|w| w.percent)),
            week.and_then(|w| w.resets_at)
                .map(|t| format!(" · {}", time_left(t, now.with_timezone(&Utc))))
                .unwrap_or_default()
        ));
    } else if a.status == Status::Loading {
        lines.push("    Loading…".into());
    }
    // Figures not fetched by the latest poll get their age.
    let as_of = a
        .updated_at
        .filter(|_| a.usage.is_some() && a.status != Status::Ok)
        .map(|t| format!("as of {}", when(t, now)));
    match (&a.message, as_of) {
        (Some(msg), Some(as_of)) => lines.push(format!("    {msg} · {as_of}")),
        (Some(msg), None) => lines.push(format!("    {msg}")),
        (None, Some(as_of)) => lines.push(format!("    {as_of}")),
        (None, None) => {}
    }
    lines
}

fn tooltip(snapshot: &Snapshot) -> String {
    let mut lines = vec!["Claude usage".to_string()];
    for a in &snapshot.accounts {
        let (s, w) = a.usage.as_ref().map_or((None, None), |u| {
            (
                u.session.as_ref().map(|w| w.percent),
                u.week.as_ref().map(|w| w.percent),
            )
        });
        lines.push(format!("{}: {} / {}", a.label, pct(s), pct(w)));
    }
    lines.join("\n")
}

fn pct(p: Option<f64>) -> String {
    p.map_or_else(|| "n/a".into(), |p| format!("{p:.0}%"))
}

/// "resets 14:30", or "resets 8 Dec 14:30" when not today (in `now`'s zone).
fn reset_time<Tz: TimeZone>(at: DateTime<Utc>, now: &DateTime<Tz>) -> String
where
    Tz::Offset: Display,
{
    format!("resets {}", when(at, now))
}

/// "14:30", or "8 Dec 14:30" when not today (in `now`'s zone).
fn when<Tz: TimeZone>(at: DateTime<Utc>, now: &DateTime<Tz>) -> String
where
    Tz::Offset: Display,
{
    let local = at.with_timezone(&now.timezone());
    if local.date_naive() == now.date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%-d %b %H:%M").to_string()
    }
}

/// "3d 4h left", "5h left", "40m left" (same rules as the widget).
fn time_left(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let secs = (at - now).num_seconds();
    if secs <= 0 {
        return "resetting".into();
    }
    let (days, hours, mins) = (secs / 86_400, secs % 86_400 / 3_600, secs / 60);
    if days >= 1 {
        format!("{days}d {hours}h left")
    } else if hours >= 1 {
        format!("{hours}h left")
    } else {
        format!("{}m left", mins.max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Source;
    use crate::usage::{Usage, Window};
    use chrono::FixedOffset;

    fn utc(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn reset_time_today_and_other_day() {
        let tz = FixedOffset::east_opt(3600).unwrap();
        let now = utc("2026-12-07T10:00:00Z").with_timezone(&tz);
        assert_eq!(
            reset_time(utc("2026-12-07T13:30:00Z"), &now),
            "resets 14:30"
        );
        assert_eq!(
            reset_time(utc("2026-12-08T13:30:00Z"), &now),
            "resets 8 Dec 14:30"
        );
        // 23:30 UTC is already tomorrow at +01:00
        assert_eq!(
            reset_time(utc("2026-12-07T23:30:00Z"), &now),
            "resets 8 Dec 00:30"
        );
    }

    #[test]
    fn time_left_units() {
        let now = utc("2026-12-07T10:00:00Z");
        assert_eq!(time_left(utc("2026-12-10T14:59:00Z"), now), "3d 4h left");
        assert_eq!(time_left(utc("2026-12-07T15:30:00Z"), now), "5h left");
        assert_eq!(time_left(utc("2026-12-07T10:40:00Z"), now), "40m left");
        assert_eq!(time_left(utc("2026-12-07T10:00:20Z"), now), "1m left");
        assert_eq!(time_left(utc("2026-12-07T09:00:00Z"), now), "resetting");
    }

    fn account(status: Status, usage: Option<Usage>, message: Option<&str>) -> AccountUsage {
        AccountUsage {
            id: "id".into(),
            label: "me@example.com".into(),
            dir: "/x".into(),
            source: Source::Detected,
            status,
            message: message.map(Into::into),
            usage,
            updated_at: None,
            plan: None,
            rate_limited: false,
            week_per_session: None,
            sessions: Default::default(),
        }
    }

    #[test]
    fn menu_lines_for_ok_and_stale_accounts() {
        let now = utc("2026-12-07T10:00:00Z");
        let usage = Usage {
            session: Some(Window {
                percent: 42.4,
                resets_at: Some(utc("2026-12-07T14:30:00Z")),
            }),
            week: Some(Window {
                percent: 61.0,
                resets_at: Some(utc("2026-12-10T10:00:00Z")),
            }),
            extra: Vec::new(),
            week_elsewhere: None,
        };
        let snap = Snapshot {
            accounts: vec![
                account(Status::Ok, Some(usage), None),
                account(Status::LoggedOut, None, Some("Not logged in")),
            ],
            polled_at: None,
            next_fetches: Vec::new(),
        };
        let lines: Vec<_> = info_lines(&snap, now)
            .into_iter()
            .map(|l| l.unwrap_or_else(|| "---".into()))
            .collect();
        assert_eq!(
            lines,
            [
                "me@example.com",
                "    Session 42% · resets 14:30",
                "    Week 61% · 3d 0h left",
                "---",
                "me@example.com",
                "    Not logged in",
                "---",
            ]
        );
    }

    #[test]
    fn menu_lines_show_age_of_figures_not_live() {
        let now = utc("2026-12-07T10:00:00Z");
        let mut cached = account(Status::Cached, Some(Usage::default()), None);
        cached.updated_at = Some(utc("2026-12-07T09:58:00Z"));
        let mut limited = account(Status::Error, Some(Usage::default()), Some("Rate limited"));
        limited.updated_at = Some(utc("2026-12-06T09:58:00Z"));
        let snap = Snapshot {
            accounts: vec![cached, limited],
            polled_at: None,
            next_fetches: Vec::new(),
        };
        let lines: Vec<_> = info_lines(&snap, now).into_iter().flatten().collect();
        assert!(lines.contains(&"    as of 09:58".to_string()));
        assert!(lines.contains(&"    Rate limited · as of 6 Dec 09:58".to_string()));
    }

    #[test]
    fn empty_snapshot() {
        let lines = info_lines(&Snapshot::default(), Utc::now());
        assert_eq!(lines[0].as_deref(), Some("No Claude accounts found"));
    }

    #[test]
    fn menu_text_keeps_ampersands() {
        assert_eq!(menu_text("R&D · Pro"), "R&&D · Pro");
        assert_eq!(menu_text("plain"), "plain");
    }
}
