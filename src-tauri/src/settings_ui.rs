//! Settings window and the commands it uses.

use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_autostart::ManagerExt as _;
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};

use crate::accounts::{self, Source};
use crate::credentials::CREDENTIALS_FILE;
use crate::settings::{self, Settings, SettingsStore};

pub const WINDOW: &str = "settings";
/// Logical px; the window can't be made wider or narrower.
const WIDTH: f64 = 460.0;
/// Logical px; the height it opens with.
const HEIGHT: f64 = 560.0;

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
    // Hidden until it's been moved, so it doesn't show up elsewhere first.
    let built = WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::App("settings".into()))
        .title("Cracker settings")
        // Fixed width (the pages are laid out for it); only the height can change.
        .inner_size(WIDTH, HEIGHT)
        .min_inner_size(WIDTH, 360.0)
        .max_inner_size(WIDTH, 4000.0)
        .additional_browser_args(BROWSER_ARGS)
        .visible(false)
        .build();
    let win = match built {
        Ok(w) => w,
        Err(e) => {
            log::warn!("failed to open settings: {e}");
            return;
        }
    };
    place(app, &win);
    let _ = win.show();
    let _ = win.set_focus();
}

/// Centre the settings window on the widget's screen, or the primary one
/// without a widget. If that fails, the platform's placement stands (as on
/// Wayland, which ignores the move).
fn place(app: &AppHandle, win: &tauri::WebviewWindow) {
    let monitor = app
        .get_webview_window(crate::widget::WINDOW)
        .and_then(|w| w.current_monitor().ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    let Some(m) = monitor else {
        return;
    };
    let a = m.work_area();
    let area = (a.position.x, a.position.y, a.size.width, a.size.height);
    // Size on that screen (its scale may differ from where it was built).
    let scale = m.scale_factor();
    let size = (
        (WIDTH * scale).round() as u32,
        (HEIGHT * scale).round() as u32,
    );
    let (x, y) = centred(area, size);
    if let Err(e) = win.set_position(PhysicalPosition::new(x, y)) {
        log::warn!("failed to place settings: {e}");
    }
}

/// Top-left that centres a window of `size` in `area` (x, y, w, h), keeping
/// its top-left on screen when it's bigger than the area.
fn centred(area: (i32, i32, u32, u32), size: (u32, u32)) -> (i32, i32) {
    let (x, y, w, h) = area;
    let off = |avail: u32, len: u32| (avail.saturating_sub(len) / 2) as i32;
    (x + off(w, size.0), y + off(h, size.1))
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
    /// False in dev builds: they'd register a binary that needs the dev server.
    autostart_available: bool,
}

/// Dev builds load the dev server's URL and open a console on Windows, so
/// registering one to start at login gives a broken window at the next login.
const AUTOSTART_AVAILABLE: bool = !cfg!(debug_assertions);

/// Every listed account, hidden ones included.
fn all_accounts(settings: &Settings) -> Vec<accounts::Account> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let env_dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    accounts::resolve(&home, env_dir.as_deref(), &settings.poll_config().accounts)
}

fn view(app: &AppHandle) -> SettingsView {
    let settings = app.state::<SettingsStore>().get();
    let accounts = all_accounts(&settings)
        .into_iter()
        .map(|a| AccountInfo {
            logged_in: a.dir.join(CREDENTIALS_FILE).is_file(),
            id: a.id,
            dir: a.dir.to_string_lossy().into_owned(),
            source: a.source,
            auto_label: a.auto_label,
            hidden: a.hidden,
        })
        .collect();
    let autostart = app.autolaunch().is_enabled().unwrap_or(false);
    SettingsView {
        settings,
        accounts,
        autostart,
        autostart_available: AUTOSTART_AVAILABLE,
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
/// The Settings page's edit: `settings` is its copy of `base` with the
/// user's change. Only what it changed is applied (`settings::merge_edits`).
/// Both arrive as plain JSON, so a bad value is reported with its field name
/// rather than as Tauri's bare "invalid args".
pub fn save_settings(
    app: AppHandle,
    base: serde_json::Value,
    settings: serde_json::Value,
) -> Result<SettingsView, String> {
    let mut result = Ok(());
    settings::update(&app, |s| {
        // Only `pick_sound_file` sets the custom sound (see there).
        let custom_file = s.notifications.sound.custom_file.clone();
        match settings::merge_edits(s, &base, &settings) {
            Ok(merged) => *s = merged,
            Err(e) => result = Err(e),
        }
        s.notifications.sound.custom_file = custom_file;
    });
    result.inspect_err(|e| log::warn!("settings not saved: {e}"))?;
    Ok(view(&app))
}

#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<SettingsView, String> {
    // Turning it off stays allowed, so a dev build can remove its own entry.
    if enabled && !AUTOSTART_AVAILABLE {
        return Err("only installed builds can start at login".into());
    }
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|e| e.to_string())?;
    Ok(view(&app))
}

/// Shows a native dialog over the Settings window and waits for the
/// chosen path as a string; `None` if cancelled. `setup` sets the title and
/// filters; `open` shows it (`pick_folder` or `pick_file`).
async fn pick(
    app: &AppHandle,
    setup: impl FnOnce(FileDialogBuilder<tauri::Wry>) -> FileDialogBuilder<tauri::Wry>,
    open: impl FnOnce(FileDialogBuilder<tauri::Wry>, Box<dyn FnOnce(Option<FilePath>) + Send>),
) -> Option<String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut dialog = setup(app.dialog().file());
    if let Some(win) = app.get_webview_window(WINDOW) {
        dialog = dialog.set_parent(&win);
    }
    open(
        dialog,
        Box::new(move |path| {
            let _ = tx.send(path);
        }),
    );
    let path = rx.await.ok().flatten()?;
    path.into_path()
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// Native folder picker; `None` if cancelled.
#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Option<String> {
    pick(
        &app,
        |d| {
            let d = d.set_title("Choose a Claude config folder");
            match dirs::home_dir() {
                Some(home) => d.set_directory(home),
                None => d,
            }
        },
        |d, done| d.pick_folder(done),
    )
    .await
}

/// File picker for a custom notification sound. The choice is saved here,
/// not by the webview: `save_settings` can't set the file, so the webview
/// can only ever read back (`notify::read_custom_sound`) a file the user
/// picked.
#[tauri::command]
pub async fn pick_sound_file(app: AppHandle) -> Option<String> {
    let path = pick(
        &app,
        |d| {
            d.set_title("Choose a notification sound")
                .add_filter("Audio", &crate::notify::SOUND_EXTENSIONS)
        },
        |d, done| d.pick_file(done),
    )
    .await?;
    settings::update(&app, |s| {
        s.notifications.sound.custom_file = Some(path.clone());
        s.notifications.sound.choice = crate::notify::CUSTOM_SOUND.into();
    });
    Some(path)
}

/// A folder to add, as typed or picked: `~` expanded, trailing separators
/// dropped. Rejected if it's already listed under another spelling (a
/// trailing slash, a symlink), which `accounts::resolve` would silently
/// skip, leaving an entry that can't be seen or removed.
#[tauri::command]
pub fn check_new_folder(app: AppHandle, path: String) -> Result<String, String> {
    let path = expand_path(&path);
    if path.is_empty() {
        return Err("Enter a folder.".into());
    }
    let settings = app.state::<SettingsStore>().get();
    let listed = all_accounts(&settings)
        .into_iter()
        .map(|a| a.dir)
        .chain(settings.manual_dirs.iter().cloned());
    if listed
        .map(|d| canonical(&d))
        .any(|d| d == canonical(Path::new(&path)))
    {
        return Err("That folder is already listed.".into());
    }
    Ok(path)
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Expand a leading `~` and drop trailing separators (keeping a root).
fn expand_path(path: &str) -> String {
    let trimmed = path.trim();
    let expanded = match (trimmed.strip_prefix('~'), dirs::home_dir()) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with(['/', '\\']) => home
            .join(rest.trim_start_matches(['/', '\\']))
            .to_string_lossy()
            .into_owned(),
        _ => trimmed.to_owned(),
    };
    let without = expanded.trim_end_matches(['/', '\\']);
    if without.is_empty() || without.ends_with(':') {
        expanded // "/" or "C:\\"
    } else {
        without.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centred_in_the_work_area() {
        assert_eq!(centred((0, 0, 1920, 1040), (460, 560)), (730, 240));
        // Second monitor, offset to the right and up.
        assert_eq!(centred((1920, -200, 2560, 1400), (920, 1120)), (2740, -60));
        // Bigger than the area: top-left stays on screen.
        assert_eq!(centred((100, 50, 400, 300), (460, 560)), (100, 50));
    }

    #[test]
    fn browser_args_match_the_widget() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let widget = &conf["app"]["windows"][0];
        assert_eq!(widget["label"], "main");
        assert_eq!(widget["additionalBrowserArgs"], BROWSER_ARGS);
    }

    #[test]
    fn expands_and_trims_paths() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_path(" ~ "), home.to_string_lossy());
        assert_eq!(
            expand_path("~/.claude-work/"),
            home.join(".claude-work").to_string_lossy()
        );
        assert_eq!(expand_path("/a/b//"), "/a/b");
        assert_eq!(expand_path("/"), "/");
        assert_eq!(expand_path("~user/x"), "~user/x");
    }
}
