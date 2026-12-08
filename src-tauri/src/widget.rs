//! Widget window state and visibility, shared by the frontend and the tray.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

pub const WINDOW: &str = "main";
pub const ON_TOP_EVENT: &str = "always-on-top-changed";
pub const MINI_EVENT: &str = "mini-mode-changed";
/// Quiet time after the last move before the position is saved.
const SAVE_DELAY: Duration = Duration::from_millis(500);

pub struct WidgetState {
    always_on_top: AtomicBool,
    mini_mode: AtomicBool,
    /// Tracked ourselves: the platform reports the old value for a moment
    /// after show/hide, which made the tray label lag behind.
    visible: AtomicBool,
    /// Bumped on every move; a pending save only runs if it's still current.
    moves: AtomicU64,
    /// Whether any Claude Code session was working at the last snapshot
    /// (`None` before the first one), for auto-minimise.
    sessions: Mutex<Option<bool>>,
}

impl Default for WidgetState {
    fn default() -> Self {
        Self {
            always_on_top: AtomicBool::new(false),
            mini_mode: AtomicBool::new(false),
            visible: AtomicBool::new(true), // the window starts visible
            moves: AtomicU64::new(0),
            sessions: Mutex::new(None),
        }
    }
}

impl WidgetState {
    pub fn always_on_top(&self) -> bool {
        self.always_on_top.load(Ordering::Relaxed)
    }

    pub fn mini_mode(&self) -> bool {
        self.mini_mode.load(Ordering::Relaxed)
    }
}

/// User toggle (widget button, tray, settings): persisted via settings.
pub fn set_always_on_top(app: &AppHandle, on: bool) {
    crate::settings::update(app, |s| s.always_on_top = on);
}

/// Apply "always on top" to the window, remember it and tell all windows.
pub fn apply_always_on_top(app: &AppHandle, on: bool) {
    if let Some(win) = app.get_webview_window(WINDOW)
        && let Err(e) = win.set_always_on_top(on)
    {
        log::warn!("failed to set always on top: {e}");
    }
    app.state::<WidgetState>()
        .always_on_top
        .store(on, Ordering::Relaxed);
    if let Err(e) = app.emit(ON_TOP_EVENT, on) {
        log::warn!("failed to emit {ON_TOP_EVENT}: {e}");
    }
    crate::tray::refresh(app);
}

/// User toggle (widget button, tray, settings): persisted via settings.
pub fn set_mini_mode(app: &AppHandle, on: bool) {
    crate::settings::update(app, |s| s.mini_mode = on);
}

/// Remember mini mode and tell all windows; the widget re-lays itself out.
pub fn apply_mini_mode(app: &AppHandle, on: bool) {
    app.state::<WidgetState>()
        .mini_mode
        .store(on, Ordering::Relaxed);
    if let Err(e) = app.emit(MINI_EVENT, on) {
        log::warn!("failed to emit {MINI_EVENT}: {e}");
    }
    crate::tray::refresh(app);
}

/// User toggle for auto-minimise (widget button): persisted via settings.
/// Turning it on applies it right away if sessions have been counted.
pub fn set_auto_mini(app: &AppHandle, on: bool) {
    let busy = *app.state::<WidgetState>().sessions.lock().unwrap();
    crate::settings::update(app, |s| {
        s.auto_mini = on;
        if on && let Some(busy) = busy {
            s.mini_mode = !busy;
        }
    });
}

/// A new snapshot: with auto-minimise on, go mini when no session is working
/// any more and back to the full view when one starts working.
pub fn on_sessions(app: &AppHandle, busy: bool) {
    let prev = app
        .state::<WidgetState>()
        .sessions
        .lock()
        .unwrap()
        .replace(busy);
    let Some(mini) = auto_mini_target(prev, busy) else {
        return;
    };
    let settings = app.state::<crate::settings::SettingsStore>().get();
    if settings.auto_mini && settings.mini_mode != mini {
        set_mini_mode(app, mini);
    }
}

/// Mini mode to switch to when session presence goes from `prev` to `busy`.
/// Only changes count, so a manual toggle holds until the next one.
fn auto_mini_target(prev: Option<bool>, busy: bool) -> Option<bool> {
    (prev != Some(busy)).then_some(!busy)
}

/// The widget moved: save its position once it has been still for
/// `SAVE_DELAY`, so it survives a kill (dev restarts, logout) as well as a
/// clean exit, without writing the file on every step of a drag.
pub fn on_moved(app: &AppHandle) {
    let id = app
        .state::<WidgetState>()
        .moves
        .fetch_add(1, Ordering::Relaxed)
        + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(SAVE_DELAY).await;
        if app.state::<WidgetState>().moves.load(Ordering::Relaxed) == id {
            save_position(&app);
        }
    });
}

fn save_position(app: &AppHandle) {
    if let Err(e) = app.save_window_state(StateFlags::POSITION) {
        log::warn!("failed to save widget position: {e}");
    }
}

pub fn is_visible(app: &AppHandle) -> bool {
    app.state::<WidgetState>().visible.load(Ordering::Relaxed)
}

fn set_visible(app: &AppHandle, visible: bool) {
    app.state::<WidgetState>()
        .visible
        .store(visible, Ordering::Relaxed);
}

pub fn show(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(WINDOW) {
        let on_top = app.state::<WidgetState>().always_on_top();
        // Some window managers drop these hints while a window is hidden.
        let result = win
            .show()
            .and_then(|_| win.set_skip_taskbar(true))
            .and_then(|_| win.set_always_on_top(on_top))
            .and_then(|_| win.set_focus());
        if let Err(e) = result {
            log::warn!("failed to show widget: {e}");
        }
    }
    set_visible(app, true);
    crate::tray::refresh(app);
}

pub fn hide(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(WINDOW)
        && let Err(e) = win.hide()
    {
        log::warn!("failed to hide widget: {e}");
    }
    set_visible(app, false);
    // Save now too, in case a move save is still pending.
    save_position(app);
    crate::tray::refresh(app);
}

pub fn toggle(app: &AppHandle) {
    if is_visible(app) {
        hide(app)
    } else {
        show(app)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_mini_reacts_to_changes_only() {
        // First snapshot sets the mode either way.
        assert_eq!(auto_mini_target(None, false), Some(true));
        assert_eq!(auto_mini_target(None, true), Some(false));
        // Sessions start / last one ends.
        assert_eq!(auto_mini_target(Some(false), true), Some(false));
        assert_eq!(auto_mini_target(Some(true), false), Some(true));
        // No change: leave a manual toggle alone.
        assert_eq!(auto_mini_target(Some(true), true), None);
        assert_eq!(auto_mini_target(Some(false), false), None);
    }
}
