// crates/stoa-vcs-engine/src/http.rs

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::batch::{plan_batch, BatchRequest};
use crate::error::{Error, Result as EngineResult};
use crate::pointer::{is_canonical_oid, sha256_hex};
use crate::store::LfsStore;

/// Maximum LFS upload body accepted over basic HTTP (256 MiB, covering 50 MB+ research datasets).
pub const MAX_UPLOAD_BYTES: usize = 256 * 1024 * 1024;

/// Maximum batch JSON payload size (1 MiB).
const MAX_BATCH_JSON_BYTES: usize = 1024 * 1024;

#[derive(Clone)]
struct AppState {
    store: Arc<LfsStore>,
    base_url: String,
}

/// Git LFS Batch API plus basic upload and download.
/// Project ids select a directory under `root`; the handler never shells out.
pub fn router(store: LfsStore, base_url: impl Into<String>) -> Router {
    let state = AppState {
        store: Arc::new(store),
        base_url: base_url.into(),
    };
    Router::new()
        .route(
            "/objects/batch",
            post(batch).layer(DefaultBodyLimit::max(MAX_BATCH_JSON_BYTES)),
        )
        .route(
            "/objects/{oid}",
            get(download)
                .put(upload)
                .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES)),
        )
        .route("/objects/{oid}/verify", post(verify))
        .with_state(state)
}

/// Resolve a project-scoped LFS store under `root`, rejecting path traversal segments.
pub fn store_for_project(root: &std::path::Path, project_id: &str) -> EngineResult<LfsStore> {
    let valid = !project_id.is_empty()
        && project_id.len() <= 128
        && !project_id.starts_with('-')
        && !project_id.starts_with('.')
        && project_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid {
        return Err(Error::UnsafePath(project_id.to_string()));
    }
    Ok(LfsStore::new(PathBuf::from(root).join(project_id)))
}

async fn batch(
    State(state): State<AppState>,
    Json(request): Json<BatchRequest>,
) -> (
    [(header::HeaderName, &'static str); 1],
    Json<crate::batch::BatchResponse>,
) {
    (
        [(header::CONTENT_TYPE, "application/vnd.git-lfs+json")],
        Json(plan_batch(&state.store, &state.base_url, &request)),
    )
}

async fn download(
    State(state): State<AppState>,
    Path(oid): Path<String>,
) -> Result<Bytes, StatusCode> {
    if !is_canonical_oid(&oid) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let bytes = state.store.get(&oid).map_err(|_| StatusCode::NOT_FOUND)?;
    Ok(Bytes::from(bytes))
}

async fn upload(State(state): State<AppState>, Path(oid): Path<String>, body: Bytes) -> StatusCode {
    if !is_canonical_oid(&oid) || sha256_hex(&body) != oid {
        return StatusCode::BAD_REQUEST;
    }
    match state.store.put(&body) {
        Ok(_) => StatusCode::OK,
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

async fn verify(State(state): State<AppState>, Path(oid): Path<String>) -> StatusCode {
    if !is_canonical_oid(&oid) {
        return StatusCode::BAD_REQUEST;
    }
    if state.store.contains(&oid) {
        StatusCode::OK
    } else {
        StatusCode::NOT_FOUND
    }
}
