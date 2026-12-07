//! Widget window state shared by the frontend (and, later, the tray).

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Emitter, Manager};

pub const WINDOW: &str = "main";
pub const ON_TOP_EVENT: &str = "always-on-top-changed";

#[derive(Default)]
pub struct WidgetState {
    always_on_top: AtomicBool,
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
    app.emit(ON_TOP_EVENT, on)
}
