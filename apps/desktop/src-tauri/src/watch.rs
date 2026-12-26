// apps/desktop/src-tauri/src/watch.rs

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use stoa_vcs_engine::sync_lfs_objects;
use tauri::{AppHandle, Emitter};

/// Background folder watch. A new watch stops the previous one.
pub struct WatchState {
    pub stop: Mutex<Option<Arc<AtomicBool>>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub stored: bool,
}

pub fn spawn_watch(
    app: AppHandle,
    workspace: PathBuf,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("stoa-workspace-watch".into())
        .spawn(move || {
            if let Err(error) = run_watch(&app, &workspace, &stop) {
                eprintln!("stoa workspace watch: {error}");
                let _ = app.emit("lfs-sync", SyncReport { stored: false });
            }
        })
        .map_err(|_| "The workspace folder could not be watched.".to_string())?;
    Ok(())
}

fn run_watch(app: &AppHandle, workspace: &Path, stop: &AtomicBool) -> Result<(), String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut watcher: RecommendedWatcher =
        notify::recommended_watcher(move |result: std::result::Result<Event, notify::Error>| {
            if let Ok(event) = result {
                let _ = sender.send(event);
            }
        })
        .map_err(|_| "The workspace folder could not be watched.".to_string())?;
    watcher
        .watch(workspace, RecursiveMode::Recursive)
        .map_err(|_| "The workspace folder could not be watched.".to_string())?;

    publish_sync(app, workspace);
    let mut dirty = false;
    while !stop.load(Ordering::Relaxed) {
        match receiver.recv_timeout(Duration::from_millis(500)) {
            Ok(event) => {
                if event_matters(&event) {
                    dirty = true;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if dirty {
                    dirty = false;
                    publish_sync(app, workspace);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}

fn event_matters(event: &Event) -> bool {
    event.paths.iter().any(|path| {
        !path
            .components()
            .any(|component| matches!(component, Component::Normal(part) if part == ".git"))
    })
}

fn publish_sync(app: &AppHandle, workspace: &Path) {
    let stored = match sync_lfs_objects(workspace) {
        Ok(missing) => missing.is_empty(),
        Err(error) => {
            eprintln!("stoa workspace sync: {error}");
            false
        }
    };
    let _ = app.emit("lfs-sync", SyncReport { stored });
}
