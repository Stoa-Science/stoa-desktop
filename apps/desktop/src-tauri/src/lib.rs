// apps/desktop/src-tauri/src/lib.rs
//! Desktop commands. The window says Save draft and Publish revision.

mod assemble;
mod commands;
mod oauth;
mod watch;

use std::sync::Mutex;

use oauth::OAuthLoopbackState;
use watch::WatchState;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(WatchState {
            stop: Mutex::new(None),
        })
        .manage(OAuthLoopbackState::default())
        .invoke_handler(tauri::generate_handler![
            commands::init_workspace_cmd,
            commands::prepare_workspace_cmd,
            commands::open_workspace_cmd,
            commands::read_workspace_cmd,
            commands::stage_dataset_cmd,
            commands::save_snapshot_cmd,
            commands::publish_revision_cmd,
            commands::sync_lfs_objects_cmd,
            commands::publish_remote_artifacts_cmd,
            commands::watch_workspace_cmd,
            commands::start_oauth_loopback_cmd,
            commands::cancel_oauth_loopback_cmd,
            commands::open_external_url_cmd
        ])
        .run(tauri::generate_context!())
        .expect("Stoa desktop failed to start");
}
