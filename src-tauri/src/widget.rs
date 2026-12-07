//! Widget window state and visibility, shared by the frontend and the tray.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Emitter, Manager};

pub const WINDOW: &str = "main";
pub const ON_TOP_EVENT: &str = "always-on-top-changed";

pub struct WidgetState {
    always_on_top: AtomicBool,
    /// Tracked ourselves: the platform reports the old value for a moment
    /// after show/hide, which made the tray label lag behind.
    visible: AtomicBool,
}

impl Default for WidgetState {
    fn default() -> Self {
        Self {
            always_on_top: AtomicBool::new(false),
            visible: AtomicBool::new(true), // the window starts visible
        }
    }
}

impl WidgetState {
    pub fn always_on_top(&self) -> bool {
        self.always_on_top.load(Ordering::Relaxed)
    }
}

/// Apply "always on top" to the widget, remember it and tell all windows.
pub fn set_always_on_top(app: &AppHandle, on: bool) -> tauri::Result<()> {
    if let Some(win) = app.get_webview_window(WINDOW) {
        win.set_always_on_top(on)?;
    }
    app.state::<WidgetState>()
        .always_on_top
        .store(on, Ordering::Relaxed);
    app.emit(ON_TOP_EVENT, on)?;
    crate::tray::refresh(app);
    Ok(())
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
    crate::tray::refresh(app);
}

pub fn toggle(app: &AppHandle) {
    if is_visible(app) {
        hide(app)
    } else {
        show(app)
    }
}
