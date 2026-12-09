//! Update notification: checks GitHub for a newer release and tells the
//! windows (`update-available`), which point the user to its release page.
//! Nothing is downloaded or installed; the only request is to GitHub's API,
//! with no user data (see DESIGN.md).

use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::settings::SettingsStore;

pub const EVENT: &str = "update-available";
const LATEST_URL: &str = "https://api.github.com/repos/filcuk/cracker/releases/latest";
/// The repository's releases list, opened when no update is known.
const RELEASES_PAGE: &str = "https://github.com/filcuk/cracker/releases";
/// Only release pages of this repository are opened.
const RELEASES_PREFIX: &str = "https://github.com/filcuk/cracker/releases/";
/// First check after start (out of the way of the first poll), then daily.
const FIRST_CHECK: Duration = Duration::from_secs(30);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// A newer release than the running app.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub version: String,
    pub url: String,
}

/// The newest release found, if newer than the running app.
#[derive(Default)]
pub struct Updates(Mutex<Option<Update>>);

/// The parts of GitHub's release JSON used (anything else is ignored).
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
}

/// Checks after `FIRST_CHECK` and then every `CHECK_EVERY`, while
/// *Check for updates* is on.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        let client = crate::http_client(Duration::from_secs(20));
        loop {
            if app.state::<SettingsStore>().get().check_for_updates {
                check(&app, &client).await;
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// *Check for updates* changed: check now when turned on, forget any
/// update found when turned off.
pub fn on_setting(app: &AppHandle, on: bool) {
    if on {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            check(&app, &crate::http_client(Duration::from_secs(20))).await;
        });
    } else {
        set(app, None);
    }
}

async fn check(app: &AppHandle, client: &reqwest::Client) {
    let release = async {
        client
            .get(LATEST_URL)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await?
            .error_for_status()?
            .json::<Release>()
            .await
    };
    match release.await {
        Ok(r) => {
            let current = app.package_info().version.clone();
            set(app, newer(&r, &current));
        }
        // Quietly: no network, rate limited (60/hour), no release yet (404).
        Err(e) => log::debug!("update check failed: {}", e.without_url()),
    }
}

fn set(app: &AppHandle, update: Option<Update>) {
    let state = app.state::<Updates>();
    let mut current = state.0.lock().unwrap();
    if *current == update {
        return;
    }
    if let Some(u) = &update {
        log::info!("update available: {}", u.version);
    }
    current.clone_from(&update);
    drop(current);
    if let Err(e) = app.emit(EVENT, &update) {
        log::warn!("failed to emit {EVENT}: {e}");
    }
}

/// The release, if it's newer than `current` and links to this project's
/// releases. Tags look like `v1.2.3`; anything unparsable is ignored.
fn newer(release: &Release, current: &semver::Version) -> Option<Update> {
    let tag = release.tag_name.trim();
    let version = semver::Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok()?;
    (version > *current && release.html_url.starts_with(RELEASES_PREFIX)).then(|| Update {
        version: version.to_string(),
        url: release.html_url.clone(),
    })
}

#[tauri::command]
pub fn get_update(app: AppHandle) -> Option<Update> {
    app.state::<Updates>().0.lock().unwrap().clone()
}

/// Opens the found release's page in the browser, or the releases list when
/// there's no update (the webview only asks; the URL is the one checked in
/// [`newer`] or a constant).
#[tauri::command]
pub fn open_release_page(app: AppHandle) -> Result<(), String> {
    let url = get_update(app.clone()).map_or_else(|| RELEASES_PAGE.to_string(), |u| u.url);
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str, url: &str) -> Release {
        Release {
            tag_name: tag.into(),
            html_url: url.into(),
        }
    }

    #[test]
    fn only_newer_releases_of_this_project() {
        let current = semver::Version::new(0, 1, 0);
        let page = "https://github.com/filcuk/cracker/releases/tag/v0.2.0";
        assert_eq!(
            newer(&release("v0.2.0", page), &current),
            Some(Update {
                version: "0.2.0".into(),
                url: page.into(),
            })
        );
        assert_eq!(
            newer(&release("0.1.1", page), &current).map(|u| u.version),
            Some("0.1.1".into())
        );
        assert_eq!(newer(&release("v0.1.0", page), &current), None, "same");
        assert_eq!(newer(&release("v0.0.9", page), &current), None, "older");
        assert_eq!(newer(&release("nightly", page), &current), None);
        let elsewhere = "https://example.com/filcuk/cracker/releases/tag/v9.0.0";
        assert_eq!(newer(&release("v9.0.0", elsewhere), &current), None);
    }

    #[test]
    fn parses_githubs_release_json() {
        let json = r#"{"tag_name":"v1.0.0","html_url":"https://github.com/filcuk/cracker/releases/tag/v1.0.0","draft":false,"assets":[]}"#;
        let r: Release = serde_json::from_str(json).unwrap();
        assert_eq!(r.tag_name, "v1.0.0");
    }
}
