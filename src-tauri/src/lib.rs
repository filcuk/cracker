mod accounts;
mod cache;
mod charts;
mod claude_cache;
mod credentials;
mod demo;
mod estimate;
mod history;
mod notify;
mod poller;
mod sessions;
mod settings;
mod settings_ui;
mod transcripts;
mod tray;
mod updates;
mod usage;
mod widget;

use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_autostart::MacosLauncher;

use poller::{Poller, Snapshot};
use settings::SettingsStore;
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
fn set_keep_on_top(app: AppHandle, mode: settings::OnTop) {
    widget::set_keep_on_top(&app, mode);
}

#[tauri::command]
fn get_mini_mode(state: State<'_, WidgetState>) -> bool {
    state.mini_mode()
}

#[tauri::command]
fn set_mini_mode(app: AppHandle, on: bool) {
    widget::set_mini_mode(&app, on);
}

#[tauri::command]
async fn fit_widget(app: AppHandle, fit: widget::Fit) -> Result<(), String> {
    widget::fit(&app, fit).await.map_err(|e| e.to_string())
}

/// The HTTP client for outgoing requests (usage, notifications, update
/// check): identifies the app by name and version, nothing else.
pub(crate) fn http_client(timeout: Duration) -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("cracker/", env!("CARGO_PKG_VERSION")))
        .timeout(timeout)
        .build()
        .expect("HTTP client config is static and valid")
}

#[tauri::command]
fn set_hovered(app: AppHandle, on: bool) {
    widget::set_hovered(&app, on);
}

/// Auto-refresh every `secs` (clamped to the allowed range), or off (`None`):
/// the widget's refresh menu.
#[tauri::command]
fn set_poll_interval(app: AppHandle, secs: Option<u64>) {
    settings::update(&app, |s| match secs {
        Some(secs) => {
            s.auto_refresh = true;
            s.poll_interval_secs = secs;
        }
        None => s.auto_refresh = false,
    });
}

/// Charts panel on or off (the widget's chart button).
#[tauri::command]
fn set_show_charts(app: AppHandle, on: bool) {
    settings::update(&app, |s| s.show_charts = on);
}

/// Chart locked in the charts panel (`None`: unlocked).
#[tauri::command]
fn set_chart_lock(app: AppHandle, id: Option<String>) {
    settings::update(&app, |s| s.chart_lock = id);
}

/// Quits the app, as the tray's *Quit* does (the widget's close menu; the
/// only way out where there's no tray, e.g. GNOME without AppIndicator).
#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn set_auto_mode(app: AppHandle, mode: settings::AutoMode) {
    widget::set_auto_mode(&app, mode);
}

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
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // Used from Rust only (release page); no webview permission.
        .plugin(tauri_plugin_opener::init())
        .manage(WidgetState::default())
        .manage(updates::Updates::default())
        .setup(|app| {
            let store = SettingsStore::load(app.path().app_config_dir().ok());
            let initial = store.get();
            app.manage(store);
            widget::restore_position(app.handle());

            let history = history::History::open(
                app.path().app_data_dir().ok(),
                initial.history_retention_days,
            );
            history.set_tracking(initial.track_usage, initial.track_sessions);
            app.manage(history);
            let poller = Poller::new(initial.poll_config(), app.path().app_cache_dir().ok());
            app.manage(poller.clone());
            app.manage(notify::Notifier::new());
            notify::start(app.handle());
            tray::init(app.handle())?;
            widget::apply_keep_on_top(app.handle(), initial.keep_on_top);
            widget::apply_mini_mode(app.handle(), initial.mini_mode);
            widget::start_on_top_watch(app.handle());
            tauri::async_runtime::spawn(poller::run(poller, app.handle().clone()));
            updates::start(app.handle());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != widget::WINDOW {
                return;
            }
            match event {
                // Closing the widget hides it; the app keeps running in the tray.
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    widget::hide(window.app_handle());
                }
                WindowEvent::Moved(_) => widget::on_moved(window.app_handle()),
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            refresh_now,
            get_always_on_top,
            set_keep_on_top,
            get_mini_mode,
            set_mini_mode,
            set_auto_mode,
            set_show_charts,
            set_chart_lock,
            quit_app,
            set_poll_interval,
            set_hovered,
            fit_widget,
            updates::get_update,
            updates::open_release_page,
            settings_ui::open_settings,
            settings_ui::get_settings,
            settings_ui::get_settings_view,
            settings_ui::save_settings,
            settings_ui::set_autostart,
            settings_ui::pick_folder,
            settings_ui::check_new_folder,
            charts::get_charts,
            notify::test_notification,
            notify::read_custom_sound,
            settings_ui::pick_sound_file,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            match event {
                // In case a move save is still pending.
                tauri::RunEvent::ExitRequested { .. } => widget::save_position(app),
                tauri::RunEvent::Exit => poller::record_exit(app),
                _ => {}
            }
        });
}
