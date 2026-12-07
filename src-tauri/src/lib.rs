mod accounts;
mod credentials;
mod poller;
mod usage;

use std::sync::Arc;

use tauri::{Manager, State};

use poller::{PollConfig, Poller, Snapshot};

#[tauri::command]
fn get_snapshot(poller: State<'_, Arc<Poller>>) -> Snapshot {
    poller.snapshot()
}

#[tauri::command]
fn refresh_now(poller: State<'_, Arc<Poller>>) {
    poller.refresh();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .build(),
        )
        .setup(|app| {
            let poller = Poller::new(PollConfig::default());
            app.manage(poller.clone());
            tauri::async_runtime::spawn(poller::run(poller, app.handle().clone()));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![get_snapshot, refresh_now])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
