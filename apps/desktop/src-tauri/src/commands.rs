// apps/desktop/src-tauri/src/commands.rs

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use stoa_vcs_engine::{
    publish_revision_entries, publish_workspace_artifacts, sync_lfs_objects, RemoteArtifactSpec,
    RemotePublishConfig, RemotePublishReport, RemotePublishRequest, TrackedLargeFile,
};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

use crate::assemble::{self, DatasetFile};
use crate::oauth::{self, OAuthLoopbackState};
use crate::watch::{self, WatchState};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePayload {
    workspace_path: String,
    message: String,
    author_name: String,
    author_email: String,
    manuscript: String,
    is_milestone: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublishRemotePayload {
    workspace_path: String,
    api_url: String,
    anon_key: String,
    access_token: String,
    project_id: String,
    commit_hash: String,
    commit_summary: Option<String>,
    license: String,
    language_code: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LfsReceipt {
    path: String,
    oid: String,
    size_bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RevisionReceipt {
    commit_hash: String,
    parent_hash: Option<String>,
    is_milestone: bool,
    summary: String,
    lfs_objects: Vec<LfsReceipt>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DatasetReceipt {
    name: String,
    size_bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceView {
    manuscript: String,
    datasets: Vec<DatasetReceipt>,
}

fn mentions_internal_tooling(text: &str) -> bool {
    text.to_ascii_lowercase()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| {
            matches!(
                word,
                "git"
                    | "lfs"
                    | "gix"
                    | "oid"
                    | "commit"
                    | "pointer"
                    | "worktree"
                    | "s3"
                    | "r2"
                    | "sigv4"
                    | "bucket"
                    | "presign"
                    | "sha256"
                    | "reqwest"
            )
        })
}

fn quiet(error: impl std::fmt::Display) -> String {
    let text = error.to_string();
    eprintln!("stoa workspace: {text}");
    if mentions_internal_tooling(&text) {
        "The draft could not be saved.".to_string()
    } else {
        text
    }
}

fn quiet_publish(error: impl std::fmt::Display) -> String {
    let text = error.to_string();
    eprintln!("stoa remote publish failed");
    if mentions_internal_tooling(&text) || text.contains("http") || text.contains("status ") {
        "The revision is saved on this computer, but published files could not be uploaded."
            .to_string()
    } else {
        text
    }
}

fn infer_mime(filename: &str) -> Option<String> {
    let ext = Path::new(filename)
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase());
    let mime = match ext.as_deref() {
        Some("md" | "markdown") => "text/markdown",
        Some("csv") => "text/csv",
        Some("tsv") => "text/tab-separated-values",
        Some("json") => "application/json",
        Some("pdf") => "application/pdf",
        Some("txt") => "text/plain",
        Some("parquet") => "application/vnd.apache.parquet",
        Some("tif" | "tiff") => "image/tiff",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("zip") => "application/zip",
        Some("gz") => "application/gzip",
        _ => "application/octet-stream",
    };
    Some(mime.to_string())
}

fn collect_remote_artifacts(directory: &Path) -> Result<Vec<RemoteArtifactSpec>, String> {
    let mut artifacts = Vec::new();
    let manuscript = directory.join("manuscript.md");
    if let Ok(meta) = std::fs::symlink_metadata(&manuscript) {
        if meta.file_type().is_file() && meta.len() > 0 {
            artifacts.push(RemoteArtifactSpec {
                path: "manuscript/manuscript.md".to_string(),
                kind: "manuscript".to_string(),
                declared_mime: Some("text/markdown".to_string()),
                local_path: manuscript,
            });
        }
    }
    for dataset in assemble::list_datasets(directory)? {
        if dataset.size_bytes == 0 {
            continue;
        }
        artifacts.push(RemoteArtifactSpec {
            path: format!("datasets/{}", dataset.name),
            kind: "dataset".to_string(),
            declared_mime: infer_mime(&dataset.name),
            local_path: directory.join("data").join(&dataset.name),
        });
    }
    Ok(artifacts)
}

fn non_empty_or(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

fn require_existing_dir(workspace_path: &str) -> Result<PathBuf, String> {
    let trimmed = workspace_path.trim();
    if trimmed.is_empty() {
        return Err("Choose a workspace folder first.".to_string());
    }
    let directory = PathBuf::from(trimmed);
    // Follow a symlinked folder (Dropbox, linked Documents). Child symlinks stay rejected.
    let meta = std::fs::metadata(&directory)
        .map_err(|_| "The workspace could not be opened.".to_string())?;
    if !meta.is_dir() {
        return Err("The workspace could not be opened.".to_string());
    }
    Ok(directory)
}

fn receipt(summary: &str, revision: stoa_vcs_engine::Revision) -> RevisionReceipt {
    RevisionReceipt {
        commit_hash: revision.commit_hash,
        parent_hash: revision.parent_hash,
        is_milestone: revision.is_milestone,
        summary: summary.to_string(),
        lfs_objects: revision
            .lfs_objects
            .into_iter()
            .map(|object: TrackedLargeFile| LfsReceipt {
                path: object.path,
                oid: object.oid,
                size_bytes: object.size_bytes,
            })
            .collect(),
    }
}

fn save(payload: SavePayload, is_milestone: bool) -> Result<RevisionReceipt, String> {
    let directory = require_existing_dir(&payload.workspace_path)?;
    let summary = non_empty_or(&payload.message, "Save draft");
    let author_name = non_empty_or(&payload.author_name, "Researcher");
    let author_email = non_empty_or(&payload.author_email, "workspace@stoa.science");
    let entries = assemble::snapshot_entries(&directory, &payload.manuscript)?;
    let revision = publish_revision_entries(
        &directory,
        &entries,
        &summary,
        &author_name,
        &author_email,
        is_milestone,
    )
    .map_err(quiet)?;
    Ok(receipt(&summary, revision))
}

fn dataset_receipt(dataset: DatasetFile) -> DatasetReceipt {
    DatasetReceipt {
        name: dataset.name,
        size_bytes: dataset.size_bytes,
    }
}

#[tauri::command]
pub fn init_workspace_cmd(workspace_path: String) -> Result<String, String> {
    let trimmed = workspace_path.trim();
    if trimmed.is_empty() {
        return Err("Choose a workspace folder first.".to_string());
    }
    stoa_vcs_engine::init_workspace(PathBuf::from(trimmed).as_path())
        .map(|revision| revision.commit_hash)
        .map_err(quiet)
}

#[tauri::command]
pub fn prepare_workspace_cmd(app: AppHandle, slug: String) -> Result<String, String> {
    let safe = assemble::sanitize_slug(&slug)?;
    let root = app
        .path()
        .app_data_dir()
        .map_err(|_| "The workspace folder could not be created.".to_string())?;
    let directory = root.join("workspaces").join(safe);
    stoa_vcs_engine::init_workspace(&directory).map_err(quiet)?;
    Ok(directory.to_string_lossy().to_string())
}

#[tauri::command]
pub fn open_workspace_cmd(workspace_path: String) -> Result<String, String> {
    let directory = require_existing_dir(&workspace_path)?;
    stoa_vcs_engine::init_workspace(&directory).map_err(quiet)?;
    Ok(directory.to_string_lossy().to_string())
}

#[tauri::command]
pub fn read_workspace_cmd(workspace_path: String) -> Result<WorkspaceView, String> {
    let directory = require_existing_dir(&workspace_path)?;
    let datasets = assemble::list_datasets(&directory)?
        .into_iter()
        .map(dataset_receipt)
        .collect();
    Ok(WorkspaceView {
        manuscript: assemble::read_manuscript(&directory),
        datasets,
    })
}

#[tauri::command]
pub fn stage_dataset_cmd(
    workspace_path: String,
    source_path: String,
) -> Result<DatasetReceipt, String> {
    let directory = require_existing_dir(&workspace_path)?;
    let dataset = assemble::stage_dataset(&directory, PathBuf::from(source_path).as_path())?;
    Ok(dataset_receipt(dataset))
}

#[tauri::command]
pub fn save_snapshot_cmd(payload: SavePayload) -> Result<RevisionReceipt, String> {
    save(payload, false)
}

#[tauri::command]
pub fn publish_revision_cmd(payload: SavePayload) -> Result<RevisionReceipt, String> {
    let milestone = payload.is_milestone;
    save(payload, milestone)
}

#[tauri::command]
pub fn sync_lfs_objects_cmd(workspace_path: String) -> Result<Vec<String>, String> {
    let directory = require_existing_dir(&workspace_path)?;
    sync_lfs_objects(&directory).map_err(quiet)
}

#[tauri::command]
pub async fn publish_remote_artifacts_cmd(
    payload: PublishRemotePayload,
) -> Result<RemotePublishReport, String> {
    let directory = require_existing_dir(&payload.workspace_path)?;
    let artifacts = collect_remote_artifacts(&directory)?;
    if artifacts.is_empty() {
        return Ok(RemotePublishReport {
            uploaded_count: 0,
            deduped_count: 0,
            skipped_disabled: false,
        });
    }
    let config = RemotePublishConfig {
        api_url: payload.api_url,
        anon_key: payload.anon_key,
        access_token: payload.access_token,
    };
    let request = RemotePublishRequest {
        project_id: payload.project_id,
        commit_hash: payload.commit_hash,
        commit_summary: payload.commit_summary,
        license: payload.license,
        language_code: payload.language_code,
        artifacts,
    };
    publish_workspace_artifacts(&config, &request)
        .await
        .map_err(quiet_publish)
}

#[tauri::command]
pub fn watch_workspace_cmd(
    app: AppHandle,
    state: State<WatchState>,
    workspace_path: String,
) -> Result<(), String> {
    let directory = require_existing_dir(&workspace_path)?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut guard = state
            .stop
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = guard.replace(Arc::clone(&stop)) {
            previous.store(true, Ordering::Relaxed);
        }
    }
    watch::spawn_watch(app, directory, stop)
}

#[tauri::command]
pub async fn start_oauth_loopback_cmd(
    app: AppHandle,
    state: State<'_, OAuthLoopbackState>,
) -> Result<String, String> {
    oauth::start_oauth_loopback(app, &state).await
}

#[tauri::command]
pub fn cancel_oauth_loopback_cmd(state: State<'_, OAuthLoopbackState>) {
    oauth::cancel_oauth_loopback(&state);
}

#[tauri::command]
pub fn open_external_url_cmd(app: AppHandle, url: String) -> Result<(), String> {
    let validated = oauth::validate_external_url(&url)?;
    app.opener()
        .open_url(validated, None::<&str>)
        .map_err(|_| "That link could not be opened.".to_string())
}

#[cfg(test)]
mod tests {
    use super::{mentions_internal_tooling, quiet, require_existing_dir};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn scrub_matches_whole_words_only() {
        assert!(mentions_internal_tooling("git failed"));
        assert!(mentions_internal_tooling("bad oid"));
        assert!(!mentions_internal_tooling("avoid the committee"));
        assert!(!mentions_internal_tooling("void"));
        assert_eq!(
            quiet("please avoid the committee"),
            "please avoid the committee"
        );
        assert_eq!(quiet("oid mismatch"), "The draft could not be saved.");
    }

    #[test]
    fn symlinked_workspace_root_can_open() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("stoa-link-{stamp}"));
        let real = root.join("real");
        let link = root.join("link");
        fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let opened = require_existing_dir(link.to_str().unwrap()).unwrap();
        assert!(opened.is_dir());
        let _ = fs::remove_dir_all(&root);
    }
}
