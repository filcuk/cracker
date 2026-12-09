//! Settings window and the commands it uses.

use std::path::PathBuf;

use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::DialogExt;

use crate::accounts::{self, Source};
use crate::credentials::CREDENTIALS_FILE;
use crate::settings::{self, Settings, SettingsStore};

pub const WINDOW: &str = "settings";

/// WebView2 flags, the same as the widget's `additionalBrowserArgs` in
/// `tauri.conf.json`: windows sharing a WebView2 data folder must use the
/// same ones, or the second fails to open (Windows; ignored elsewhere).
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

/// Open the settings window, or focus it if already open.
pub fn open(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(WINDOW) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }
    let built = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("settings".into()))
        .title("cracker settings")
        .inner_size(460.0, 560.0)
        .min_inner_size(380.0, 360.0)
        .additional_browser_args(BROWSER_ARGS)
        .build();
    if let Err(e) = built {
        log::warn!("failed to open settings: {e}");
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    id: String,
    dir: String,
    source: Source,
    /// Label used when no override is set.
    auto_label: String,
    hidden: bool,
    logged_in: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    settings: Settings,
    accounts: Vec<AccountInfo>,
    autostart: bool,
}

fn view(app: &AppHandle) -> SettingsView {
    let settings = app.state::<SettingsStore>().get();
    let accounts = match dirs::home_dir() {
        Some(home) => {
            let env_dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
            let opts = settings.poll_config().accounts;
            accounts::resolve(&home, env_dir.as_deref(), &opts)
                .into_iter()
                .map(|a| AccountInfo {
                    logged_in: a.dir.join(CREDENTIALS_FILE).is_file(),
                    id: a.id,
                    dir: a.dir.to_string_lossy().into_owned(),
                    source: a.source,
                    auto_label: a.auto_label,
                    hidden: a.hidden,
                })
                .collect()
        }
        None => Vec::new(),
    };
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    SettingsView {
        settings,
        accounts,
        autostart,
    }
}

// Async: creating a window from a sync command can deadlock on Windows.
#[tauri::command]
pub async fn open_settings(app: AppHandle) {
    open(&app);
}

/// Plain settings, for the widget (no account discovery).
#[tauri::command]
pub fn get_settings(app: AppHandle) -> Settings {
    app.state::<SettingsStore>().get()
}

#[tauri::command]
pub fn get_settings_view(app: AppHandle) -> SettingsView {
    view(&app)
}

#[tauri::command]
pub fn save_settings(app: AppHandle, settings: Settings) -> SettingsView {
    settings::update(&app, |s| {
        // Only `pick_sound_file` sets the custom sound (see there).
        let custom_file = s.notifications.sound.custom_file.take();
        *s = settings;
        s.notifications.sound.custom_file = custom_file;
    });
    view(&app)
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<SettingsView, String> {
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|e| e.to_string())?;
    Ok(view(&app))
}

/// Native folder picker; `None` if cancelled.
#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Choose a Claude config folder");
    if let Some(home) = dirs::home_dir() {
        dialog = dialog.set_directory(home);
    }
    if let Some(win) = app.get_webview_window(WINDOW) {
        dialog = dialog.set_parent(&win);
    }
    dialog.pick_folder(move |path| {
        let _ = tx.send(path);
    });
    let path = rx.await.ok().flatten()?;
    path.into_path()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// File picker for a custom notification sound. The choice is saved here,
/// not by the webview: `save_settings` can't set the file, so the webview
/// can only ever read back (`notify::read_custom_sound`) a file the user
/// picked.
#[tauri::command]
pub async fn pick_sound_file(app: AppHandle) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = app
        .dialog()
        .file()
        .set_title("Choose a notification sound")
        .add_filter("Audio", &crate::notify::SOUND_EXTENSIONS);
    if let Some(win) = app.get_webview_window(WINDOW) {
        dialog = dialog.set_parent(&win);
    }
    dialog.pick_file(move |path| {
        let _ = tx.send(path);
    });
    let path = rx.await.ok().flatten()?;
    let path = path.into_path().ok()?.to_string_lossy().into_owned();
    settings::update(&app, |s| {
        s.notifications.sound.custom_file = Some(path.clone());
        s.notifications.sound.choice = crate::notify::CUSTOM_SOUND.into();
    });
    Some(path)
}

/// Expand a leading `~` in a user-typed path.
#[tauri::command]
pub fn expand_path(path: String) -> String {
    let trimmed = path.trim();
    match (trimmed.strip_prefix('~'), dirs::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => home
            .join(rest.trim_start_matches(['/', '\\']))
            .to_string_lossy()
            .into_owned(),
        _ => trimmed.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_args_match_the_widget() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let widget = &conf["app"]["windows"][0];
        assert_eq!(widget["label"], "main");
        assert_eq!(widget["additionalBrowserArgs"], BROWSER_ARGS);
    }
}
