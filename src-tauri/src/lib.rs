mod accounts;
mod credentials;
mod poller;
mod tray;
mod usage;
mod widget;

use std::sync::Arc;

use tauri::{AppHandle, Manager, State, WindowEvent};

use poller::{PollConfig, Poller, Snapshot};
use widget::WidgetState;

#[tauri::command]
fn get_snapshot(poller: State<'_, Arc<Poller>>) -> Snapshot {
    poller.snapshot()
}

#[tauri::command]
fn refresh_now(poller: State<'_, Arc<Poller>>) {
    poller.refresh();
}

#[tauri::command]
fn get_always_on_top(state: State<'_, WidgetState>) -> bool {
    state.always_on_top()
}

#[tauri::command]
fn set_always_on_top(app: AppHandle, on: bool) -> Result<(), String> {
    widget::set_always_on_top(&app, on).map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be registered first: a second launch just shows the widget.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            widget::show(app);
        }))
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .manage(WidgetState::default())
        .setup(|app| {
            let poller = Poller::new(PollConfig::default());
            app.manage(poller.clone());
            tray::init(app.handle())?;
            tauri::async_runtime::spawn(poller::run(poller, app.handle().clone()));
            Ok(())
        })
        // Closing the widget hides it; the app keeps running in the tray.
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && window.label() == widget::WINDOW
            {
                api.prevent_close();
                widget::hide(window.app_handle());
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            refresh_now,
            get_always_on_top,
            set_always_on_top
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
