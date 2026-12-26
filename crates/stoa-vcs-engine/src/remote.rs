// crates/stoa-vcs-engine/src/remote.rs
//! Streaming desktop publisher for S3-compatible Stoa object storage.
//! Computes SHA-256 and streams file bytes in constant memory (64 KiB chunks)
//! so multi-gigabyte research datasets never buffer in memory or webview IPC.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue, CONTENT_LENGTH};
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::fs::File;
use tokio::io::AsyncReadExt;
use tokio_util::io::ReaderStream;

use crate::error::{Error, Result};

const CHUNK_BYTES: usize = 64 * 1024;
const CONNECT_TIMEOUT_SECS: u64 = 30;
const CONTROL_TIMEOUT_SECS: u64 = 30;
const UPLOAD_TIMEOUT_SECS: u64 = 1800;

/// Connection settings for the Stoa Supabase Edge Function control plane.
#[derive(Debug, Clone)]
pub struct RemotePublishConfig {
    pub api_url: String,
    pub anon_key: String,
    pub access_token: String,
}

/// One workspace file scheduled for publication.
#[derive(Debug, Clone)]
pub struct RemoteArtifactSpec {
    pub path: String,
    pub kind: String,
    pub declared_mime: Option<String>,
    pub local_path: PathBuf,
}

/// Metadata shared across all artifacts in a published desktop revision.
#[derive(Debug, Clone)]
pub struct RemotePublishRequest {
    pub project_id: String,
    pub commit_hash: String,
    pub commit_summary: Option<String>,
    pub license: String,
    pub language_code: String,
    pub artifacts: Vec<RemoteArtifactSpec>,
}

/// Summary returned to the desktop UI after a remote publish attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePublishReport {
    pub uploaded_count: usize,
    pub deduped_count: usize,
    pub skipped_disabled: bool,
}

#[derive(Debug, Deserialize)]
struct PublishingStatusResponse {
    enabled: bool,
    desktop_upload_max_bytes: u64,
}

#[derive(Debug, Serialize)]
struct UploadIntentPayload<'a> {
    project_id: &'a str,
    path: &'a str,
    kind: &'a str,
    sha256: &'a str,
    size_bytes: u64,
    declared_mime: Option<&'a str>,
    client_kind: &'static str,
}

#[derive(Debug, Deserialize)]
struct UploadIntentResponse {
    ok: bool,
    upload_id: Option<String>,
    #[serde(default)]
    deduped: bool,
    upload_url: Option<String>,
    #[serde(default)]
    required_headers: HashMap<String, String>,
    error: Option<String>,
}

#[derive(Debug, Serialize)]
struct UploadFinalizePayload<'a> {
    upload_id: &'a str,
    commit_hash: &'a str,
    commit_summary: Option<&'a str>,
    license: &'a str,
    language_code: &'a str,
}

#[derive(Debug, Deserialize)]
struct UploadFinalizeResponse {
    ok: bool,
    error: Option<String>,
}

fn validate_safe_http_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| Error::Remote("invalid remote url".into()))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::Remote("credentials in url are not allowed".into()));
    }
    let host = url
        .host_str()
        .ok_or_else(|| Error::Remote("remote url is missing a host".into()))?;
    match url.scheme() {
        "https" => Ok(url),
        "http" if matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]") => Ok(url),
        _ => Err(Error::Remote(
            "remote publishing requires an https endpoint".into(),
        )),
    }
}

async fn stream_sha256_and_size(path: &Path) -> Result<(String, u64)> {
    let mut file = File::open(path).await?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; CHUNK_BYTES];
    let mut total: u64 = 0;

    loop {
        let count = file.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
        total = total
            .checked_add(count as u64)
            .ok_or_else(|| Error::Remote("file size overflow".into()))?;
    }

    Ok((hex::encode(hasher.finalize()), total))
}

async fn fetch_publishing_status(
    client: &Client,
    base_url: &str,
    anon_key: &str,
) -> Result<Option<PublishingStatusResponse>> {
    let url = format!("{base_url}/functions/v1/publishing-status");
    let response = client
        .get(url)
        .timeout(Duration::from_secs(CONTROL_TIMEOUT_SECS))
        .header("apikey", anon_key)
        .bearer_auth(anon_key)
        .send()
        .await
        .map_err(|err| Error::Remote(format!("publishing status request failed: {err}")))?;

    if matches!(
        response.status(),
        StatusCode::NOT_FOUND | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(Error::Remote(format!(
            "publishing status returned {}",
            response.status()
        )));
    }

    let status: PublishingStatusResponse = response
        .json()
        .await
        .map_err(|_| Error::Remote("publishing status response was invalid".into()))?;
    if !status.enabled {
        return Ok(None);
    }
    Ok(Some(status))
}

fn map_control_error(code: Option<&str>, fallback: &str) -> Error {
    let message = match code.unwrap_or_default() {
        "file_too_large" => "One of the files exceeds the desktop upload limit.",
        "quota_exceeded" => "This project has reached its remote storage quota.",
        "project_halted" => "Publishing is disabled while this project is halted.",
        "license_required" => "Choose a license before publishing files to the porch.",
        "artifact_taken_down" => {
            "A file path cannot be overwritten because an earlier version is under review or removed."
        }
        "forbidden" | "sign_in" => "Sign in as the project lead to publish files.",
        _ => fallback,
    };
    Error::Remote(message.to_string())
}

async fn stream_put_object(
    client: &Client,
    upload_url: &str,
    required_headers: &HashMap<String, String>,
    local_path: &Path,
    expected_size: u64,
) -> Result<()> {
    let validated_url = validate_safe_http_url(upload_url)?;
    let file = File::open(local_path).await?;
    let current_size = file.metadata().await?.len();
    if current_size != expected_size {
        return Err(Error::Remote(
            "A file changed while uploading. Save and publish again.".into(),
        ));
    }

    let stream = ReaderStream::with_capacity(file, CHUNK_BYTES);
    let mut builder = client
        .put(validated_url)
        .timeout(Duration::from_secs(UPLOAD_TIMEOUT_SECS))
        .header(CONTENT_LENGTH, expected_size)
        .body(reqwest::Body::wrap_stream(stream));

    for (name, value) in required_headers {
        if name.eq_ignore_ascii_case("content-length") {
            continue;
        }
        let header_name = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| Error::Remote("invalid upload header name".into()))?;
        let header_value = HeaderValue::from_str(value)
            .map_err(|_| Error::Remote("invalid upload header value".into()))?;
        builder = builder.header(header_name, header_value);
    }

    let response = builder
        .send()
        .await
        .map_err(|err| Error::Remote(format!("file upload transfer failed: {err}")))?;

    if !response.status().is_success() {
        return Err(Error::Remote(format!(
            "file upload rejected with status {}",
            response.status()
        )));
    }
    Ok(())
}

/// Probe remote publishing status and stream-publish each non-empty workspace artifact.
pub async fn publish_workspace_artifacts(
    config: &RemotePublishConfig,
    request: &RemotePublishRequest,
) -> Result<RemotePublishReport> {
    let validated_base = validate_safe_http_url(&config.api_url)?;
    let base_url = validated_base.as_str().trim_end_matches('/');

    let client = Client::builder()
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .build()
        .map_err(|err| Error::Remote(format!("could not initialize http client: {err}")))?;

    let Some(status) = fetch_publishing_status(&client, base_url, &config.anon_key).await? else {
        return Ok(RemotePublishReport {
            uploaded_count: 0,
            deduped_count: 0,
            skipped_disabled: true,
        });
    };

    let mut uploaded_count = 0usize;
    let mut deduped_count = 0usize;

    for spec in &request.artifacts {
        let (sha256, size_bytes) = stream_sha256_and_size(&spec.local_path).await?;
        if size_bytes == 0 {
            continue;
        }
        if size_bytes > status.desktop_upload_max_bytes {
            return Err(Error::Remote(
                "One of the files exceeds the desktop upload limit.".into(),
            ));
        }

        let intent_res = client
            .post(format!("{base_url}/functions/v1/upload-intent"))
            .timeout(Duration::from_secs(CONTROL_TIMEOUT_SECS))
            .header("apikey", &config.anon_key)
            .bearer_auth(&config.access_token)
            .json(&UploadIntentPayload {
                project_id: &request.project_id,
                path: &spec.path,
                kind: &spec.kind,
                sha256: &sha256,
                size_bytes,
                declared_mime: spec.declared_mime.as_deref(),
                client_kind: "desktop",
            })
            .send()
            .await
            .map_err(|err| Error::Remote(format!("upload intent failed: {err}")))?;

        let intent_status = intent_res.status();
        let intent_body: UploadIntentResponse = intent_res
            .json()
            .await
            .map_err(|_| Error::Remote("upload intent response was invalid".into()))?;

        if intent_status == StatusCode::SERVICE_UNAVAILABLE
            && intent_body.error.as_deref() == Some("publishing_disabled")
            && uploaded_count == 0
            && deduped_count == 0
        {
            return Ok(RemotePublishReport {
                uploaded_count: 0,
                deduped_count: 0,
                skipped_disabled: true,
            });
        }
        if !intent_status.is_success() || !intent_body.ok {
            return Err(map_control_error(
                intent_body.error.as_deref(),
                "Could not prepare remote upload.",
            ));
        }
        let upload_id = intent_body
            .upload_id
            .ok_or_else(|| Error::Remote("upload intent missing id".into()))?;

        if intent_body.deduped {
            deduped_count += 1;
        } else {
            let upload_url = intent_body
                .upload_url
                .ok_or_else(|| Error::Remote("upload intent missing destination".into()))?;
            stream_put_object(
                &client,
                &upload_url,
                &intent_body.required_headers,
                &spec.local_path,
                size_bytes,
            )
            .await?;
            uploaded_count += 1;
        }

        let finalize_res = client
            .post(format!("{base_url}/functions/v1/upload-finalize"))
            .timeout(Duration::from_secs(CONTROL_TIMEOUT_SECS))
            .header("apikey", &config.anon_key)
            .bearer_auth(&config.access_token)
            .json(&UploadFinalizePayload {
                upload_id: &upload_id,
                commit_hash: &request.commit_hash,
                commit_summary: request.commit_summary.as_deref(),
                license: &request.license,
                language_code: &request.language_code,
            })
            .send()
            .await
            .map_err(|err| Error::Remote(format!("upload finalize failed: {err}")))?;

        let finalize_status = finalize_res.status();
        let finalize_body: UploadFinalizeResponse = finalize_res
            .json()
            .await
            .map_err(|_| Error::Remote("upload finalize response was invalid".into()))?;
        if !finalize_status.is_success() || !finalize_body.ok {
            return Err(map_control_error(
                finalize_body.error.as_deref(),
                "Could not verify the uploaded file.",
            ));
        }
    }

    Ok(RemotePublishReport {
        uploaded_count,
        deduped_count,
        skipped_disabled: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use axum::body::Bytes;
    use axum::extract::State;
    use axum::http::HeaderMap;
    use axum::routing::{get, post, put};
    use axum::{Json, Router};
    use serde_json::{json, Value};
    use tokio::net::TcpListener;

    #[derive(Default)]
    struct MockState {
        enabled: bool,
        deduped: bool,
        base_url: String,
        intent_bodies: Vec<Value>,
        put_bodies: Vec<Vec<u8>>,
        put_checksums: Vec<String>,
        finalize_bodies: Vec<Value>,
    }

    async fn spawn_mock(enabled: bool, deduped: bool) -> (String, Arc<Mutex<MockState>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}");
        let state = Arc::new(Mutex::new(MockState {
            enabled,
            deduped,
            base_url: base_url.clone(),
            ..Default::default()
        }));

        let app = Router::new()
            .route(
                "/functions/v1/publishing-status",
                get(|State(state): State<Arc<Mutex<MockState>>>| async move {
                    let guard = state.lock().unwrap();
                    Json(json!({
                        "enabled": guard.enabled,
                        "moderation_enabled": false,
                        "web_upload_max_bytes": 104_857_600u64,
                        "desktop_upload_max_bytes": 5_368_709_120u64,
                        "project_quota_bytes": 1_073_741_824u64
                    }))
                }),
            )
            .route(
                "/functions/v1/upload-intent",
                post(
                    |State(state): State<Arc<Mutex<MockState>>>, Json(body): Json<Value>| async move {
                        let mut guard = state.lock().unwrap();
                        guard.intent_bodies.push(body);
                        if guard.deduped {
                            Json(json!({
                                "ok": true,
                                "upload_id": "11111111-1111-1111-1111-111111111111",
                                "deduped": true,
                                "expires_at": "2026-12-25T00:00:00Z"
                            }))
                        } else {
                            let target = format!("{}/s3-put-target", guard.base_url);
                            Json(json!({
                                "ok": true,
                                "upload_id": "22222222-2222-2222-2222-222222222222",
                                "deduped": false,
                                "upload_url": target,
                                "method": "PUT",
                                "required_headers": {
                                    "content-type": "application/octet-stream",
                                    "x-amz-checksum-sha256": "test-checksum-token"
                                },
                                "expires_at": "2026-12-25T00:00:00Z"
                            }))
                        }
                    },
                ),
            )
            .route(
                "/s3-put-target",
                put(
                    |State(state): State<Arc<Mutex<MockState>>>, headers: HeaderMap, body: Bytes| async move {
                        let mut guard = state.lock().unwrap();
                        if let Some(val) = headers.get("x-amz-checksum-sha256") {
                            guard
                                .put_checksums
                                .push(val.to_str().unwrap_or_default().to_string());
                        }
                        guard.put_bodies.push(body.to_vec());
                        StatusCode::OK
                    },
                ),
            )
            .route(
                "/functions/v1/upload-finalize",
                post(
                    |State(state): State<Arc<Mutex<MockState>>>, Json(body): Json<Value>| async move {
                        let mut guard = state.lock().unwrap();
                        guard.finalize_bodies.push(body);
                        Json(json!({
                            "ok": true,
                            "commit_hash": "0123456789abcdef0123456789abcdef01234567"
                        }))
                    },
                ),
            )
            .with_state(Arc::clone(&state));

        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        (base_url, state)
    }

    #[test]
    fn rejects_non_loopback_http_urls() {
        assert!(validate_safe_http_url("https://example.supabase.co").is_ok());
        assert!(validate_safe_http_url("http://127.0.0.1:54321").is_ok());
        assert!(validate_safe_http_url("http://localhost:54321").is_ok());
        assert!(validate_safe_http_url("http://example.com/upload").is_err());
        assert!(validate_safe_http_url("https://user:pass@example.com").is_err());
    }

    #[tokio::test]
    async fn skips_quietly_when_publishing_is_disabled() {
        let (base_url, state) = spawn_mock(false, false).await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("readings.csv");
        std::fs::write(&file, b"site,value\nridge,42\n").unwrap();

        let report = publish_workspace_artifacts(
            &RemotePublishConfig {
                api_url: base_url,
                anon_key: "anon-key".into(),
                access_token: "user-jwt".into(),
            },
            &RemotePublishRequest {
                project_id: "00000000-0000-0000-0000-000000000001".into(),
                commit_hash: "0123456789abcdef0123456789abcdef01234567".into(),
                commit_summary: Some("Initial readings".into()),
                license: "cc-by-4.0".into(),
                language_code: "en".into(),
                artifacts: vec![RemoteArtifactSpec {
                    path: "datasets/readings.csv".into(),
                    kind: "dataset".into(),
                    declared_mime: Some("text/csv".into()),
                    local_path: file,
                }],
            },
        )
        .await
        .unwrap();

        assert_eq!(
            report,
            RemotePublishReport {
                uploaded_count: 0,
                deduped_count: 0,
                skipped_disabled: true,
            }
        );
        let guard = state.lock().unwrap();
        assert!(guard.intent_bodies.is_empty());
        assert!(guard.put_bodies.is_empty());
    }

    #[tokio::test]
    async fn streams_fresh_upload_with_required_headers_and_finalizes() {
        let (base_url, state) = spawn_mock(true, false).await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("survey.bin");
        // Larger than one 64 KiB chunk to exercise multi-chunk streaming.
        let payload = vec![0x3Cu8; 150_000];
        std::fs::write(&file, &payload).unwrap();
        let expected_hash = crate::sha256_hex(&payload);

        let report = publish_workspace_artifacts(
            &RemotePublishConfig {
                api_url: base_url,
                anon_key: "anon-key".into(),
                access_token: "user-jwt".into(),
            },
            &RemotePublishRequest {
                project_id: "00000000-0000-0000-0000-000000000001".into(),
                commit_hash: "0123456789abcdef0123456789abcdef01234567".into(),
                commit_summary: Some("Field survey".into()),
                license: "cc-by-4.0".into(),
                language_code: "en".into(),
                artifacts: vec![RemoteArtifactSpec {
                    path: "datasets/survey.bin".into(),
                    kind: "dataset".into(),
                    declared_mime: Some("application/octet-stream".into()),
                    local_path: file,
                }],
            },
        )
        .await
        .unwrap();

        assert_eq!(
            report,
            RemotePublishReport {
                uploaded_count: 1,
                deduped_count: 0,
                skipped_disabled: false,
            }
        );

        let guard = state.lock().unwrap();
        assert_eq!(guard.intent_bodies.len(), 1);
        assert_eq!(guard.intent_bodies[0]["client_kind"], "desktop");
        assert_eq!(guard.intent_bodies[0]["sha256"], expected_hash);
        assert_eq!(guard.intent_bodies[0]["size_bytes"], 150_000);
        assert_eq!(guard.put_bodies.len(), 1);
        assert_eq!(guard.put_bodies[0], payload);
        assert_eq!(guard.put_checksums, vec!["test-checksum-token".to_string()]);
        assert_eq!(guard.finalize_bodies.len(), 1);
        assert_eq!(
            guard.finalize_bodies[0]["upload_id"],
            "22222222-2222-2222-2222-222222222222"
        );
        assert_eq!(guard.finalize_bodies[0]["license"], "cc-by-4.0");
        assert_eq!(guard.finalize_bodies[0]["language_code"], "en");
    }

    #[tokio::test]
    async fn skips_put_when_intent_is_deduped() {
        let (base_url, state) = spawn_mock(true, true).await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("manuscript.md");
        std::fs::write(&file, b"# Open porch notes\n").unwrap();

        let report = publish_workspace_artifacts(
            &RemotePublishConfig {
                api_url: base_url,
                anon_key: "anon-key".into(),
                access_token: "user-jwt".into(),
            },
            &RemotePublishRequest {
                project_id: "00000000-0000-0000-0000-000000000001".into(),
                commit_hash: "0123456789abcdef0123456789abcdef01234567".into(),
                commit_summary: None,
                license: "cc0-1.0".into(),
                language_code: "en".into(),
                artifacts: vec![RemoteArtifactSpec {
                    path: "manuscript/manuscript.md".into(),
                    kind: "manuscript".into(),
                    declared_mime: Some("text/markdown".into()),
                    local_path: file,
                }],
            },
        )
        .await
        .unwrap();

        assert_eq!(
            report,
            RemotePublishReport {
                uploaded_count: 0,
                deduped_count: 1,
                skipped_disabled: false,
            }
        );

        let guard = state.lock().unwrap();
        assert_eq!(guard.intent_bodies.len(), 1);
        assert!(guard.put_bodies.is_empty());
        assert_eq!(guard.finalize_bodies.len(), 1);
        assert_eq!(
            guard.finalize_bodies[0]["upload_id"],
            "11111111-1111-1111-1111-111111111111"
        );
    }
}
