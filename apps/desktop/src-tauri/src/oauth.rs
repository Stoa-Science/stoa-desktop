// apps/desktop/src-tauri/src/oauth.rs
//! RFC 8252 native desktop OAuth loopback listener and external URL validation.

use std::sync::Mutex;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

pub const AUTH_CALLBACK_EVENT: &str = "stoa-auth-callback";

const LOOPBACK_TOTAL_TIMEOUT: Duration = Duration::from_secs(300);
const CONNECTION_READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_REQUEST_BYTES: usize = 16 * 1024;

const SUCCESS_RESPONSE: &[u8] = concat!(
    "HTTP/1.1 200 OK\r\n",
    "Content-Type: text/html; charset=utf-8\r\n",
    "Cache-Control: no-store\r\n",
    "Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n",
    "X-Content-Type-Options: nosniff\r\n",
    "Connection: close\r\n\r\n",
    "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">",
    "<title>Stoa sign-in</title>",
    "<style>body{font-family:system-ui,sans-serif;max-width:34rem;margin:4rem auto;padding:0 1.25rem;line-height:1.5;color:#1c1917;background:#fafaf9;}</style>",
    "</head><body><h1>Sign-in received</h1>",
    "<p>Return to the Stoa desktop window. You can close this tab.</p>",
    "</body></html>"
)
.as_bytes();

const NOT_FOUND_RESPONSE: &[u8] = concat!(
    "HTTP/1.1 404 Not Found\r\n",
    "Content-Type: text/plain; charset=utf-8\r\n",
    "Cache-Control: no-store\r\n",
    "X-Content-Type-Options: nosniff\r\n",
    "Connection: close\r\n\r\n",
    "Not found"
)
.as_bytes();

/// Managed state holding the cancellation channel for the active one-shot loopback server.
#[derive(Default)]
pub struct OAuthLoopbackState {
    cancel: Mutex<Option<oneshot::Sender<()>>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthCallbackPayload {
    pub url: String,
}

/// Allow only HTTPS URLs or loopback HTTP URLs without embedded credentials or control chars.
pub fn validate_external_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|character| character.is_control()) {
        return Err("That link could not be opened.".into());
    }
    let url = Url::parse(trimmed).map_err(|_| "That link could not be opened.".to_string())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("That link could not be opened.".into());
    }
    let Some(host) = url.host_str() else {
        return Err("That link could not be opened.".into());
    };
    match url.scheme() {
        "https" => Ok(url.to_string()),
        "http" if matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]") => {
            Ok(url.to_string())
        }
        _ => Err("That link could not be opened.".into()),
    }
}

pub fn cancel_oauth_loopback(state: &OAuthLoopbackState) {
    let mut guard = state
        .cancel
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(previous) = guard.take() {
        let _ = previous.send(());
    }
}

pub async fn start_oauth_loopback(
    app: AppHandle,
    state: &OAuthLoopbackState,
) -> Result<String, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|_| "Could not start the local sign-in listener.".to_string())?;
    let port = listener
        .local_addr()
        .map_err(|_| "Could not determine the local sign-in port.".to_string())?
        .port();
    let redirect_url = format!("http://127.0.0.1:{port}/auth/callback");

    let (cancel_tx, cancel_rx) = oneshot::channel::<()>();
    {
        let mut guard = state
            .cancel
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(previous) = guard.replace(cancel_tx) {
            let _ = previous.send(());
        }
    }

    tauri::async_runtime::spawn(async move {
        serve_loopback_once(listener, port, cancel_rx, move |callback_url| {
            let _ = app.emit(
                AUTH_CALLBACK_EVENT,
                OAuthCallbackPayload { url: callback_url },
            );
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        })
        .await;
    });

    Ok(redirect_url)
}

async fn read_http_headers(stream: &mut TcpStream) -> Option<String> {
    let mut buffer = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            break;
        }
        if buffer.len().saturating_add(read) > MAX_REQUEST_BYTES {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8(buffer).ok()
}

fn parse_callback_target(raw_request: &str, expected_host: &str) -> Option<String> {
    let mut lines = raw_request.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    let version = parts.next()?;
    if method != "GET" || !version.starts_with("HTTP/1.") {
        return None;
    }

    let mut host_matches = false;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("host") {
                host_matches = value.trim().eq_ignore_ascii_case(expected_host);
            }
        }
    }
    if !host_matches || !target.starts_with('/') {
        return None;
    }

    let full = format!("http://{expected_host}{target}");
    let url = Url::parse(&full).ok()?;
    if url.path() != "/auth/callback" {
        return None;
    }
    let has_callback_param = url.query_pairs().any(|(key, value)| {
        !value.is_empty()
            && matches!(
                key.as_ref(),
                "code" | "token_hash" | "error" | "error_description"
            )
    });
    if !has_callback_param {
        return None;
    }
    Some(url.to_string())
}

async fn serve_loopback_once<F>(
    listener: TcpListener,
    port: u16,
    mut cancel_rx: oneshot::Receiver<()>,
    on_callback: F,
) where
    F: FnOnce(String) + Send + 'static,
{
    let expected_host = format!("127.0.0.1:{port}");
    let mut on_callback = Some(on_callback);
    let _ = tokio::time::timeout(LOOPBACK_TOTAL_TIMEOUT, async {
        loop {
            let accepted = tokio::select! {
                _ = &mut cancel_rx => break,
                result = listener.accept() => result,
            };
            let Ok((mut stream, _)) = accepted else {
                break;
            };
            let raw = tokio::time::timeout(
                CONNECTION_READ_TIMEOUT,
                read_http_headers(&mut stream),
            )
            .await
            .ok()
            .flatten();

            if let Some(callback_url) = raw
                .as_deref()
                .and_then(|request| parse_callback_target(request, &expected_host))
            {
                let _ = stream.write_all(SUCCESS_RESPONSE).await;
                let _ = stream.flush().await;
                let _ = stream.shutdown().await;
                if let Some(callback) = on_callback.take() {
                    callback(callback_url);
                }
                break;
            }

            let _ = stream.write_all(NOT_FOUND_RESPONSE).await;
            let _ = stream.flush().await;
            let _ = stream.shutdown().await;
        }
    })
    .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn validates_external_urls_strictly() {
        assert!(validate_external_url("https://staging.example.test/p/123").is_ok());
        assert!(validate_external_url("http://127.0.0.1:5173/p/123").is_ok());
        assert!(validate_external_url("http://localhost:54321/auth/v1/authorize").is_ok());
        assert!(validate_external_url("http://example.com/auth").is_err());
        assert!(validate_external_url("file:///etc/passwd").is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("https://user:pass@staging.example.test").is_err());
        assert!(validate_external_url("https://staging.example.test\r\nX: y").is_err());
    }

    #[tokio::test]
    async fn loopback_ignores_noise_and_captures_valid_callback_once() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (_cancel_tx, cancel_rx) = oneshot::channel();
        let (done_tx, done_rx) = oneshot::channel();

        let server = tokio::spawn(async move {
            serve_loopback_once(listener, port, cancel_rx, move |url| {
                let _ = done_tx.send(url);
            })
            .await;
        });

        // 1. Noise request (/favicon.ico) gets 404 and does not consume listener.
        let mut s1 = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s1.write_all(
            format!("GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n").as_bytes(),
        )
        .await
        .unwrap();
        let mut r1 = String::new();
        s1.read_to_string(&mut r1).await.unwrap();
        assert!(r1.starts_with("HTTP/1.1 404"));

        // 2. Wrong Host header gets 404 and does not consume listener.
        let mut s2 = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s2.write_all(
            b"GET /auth/callback?code=evil HTTP/1.1\r\nHost: evil.example\r\n\r\n",
        )
        .await
        .unwrap();
        let mut r2 = String::new();
        s2.read_to_string(&mut r2).await.unwrap();
        assert!(r2.starts_with("HTTP/1.1 404"));

        // 3. Valid callback with matching Host succeeds, never echoes code, and stops listener.
        let mut s3 = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s3.write_all(
            format!(
                "GET /auth/callback?code=pkce_secret_123&sb_flow_id=flow_9 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        let mut r3 = String::new();
        s3.read_to_string(&mut r3).await.unwrap();
        assert!(r3.starts_with("HTTP/1.1 200"));
        assert!(r3.contains("Cache-Control: no-store"));
        assert!(!r3.contains("pkce_secret_123"));
        assert!(!r3.contains("Access-Control-Allow-Origin"));

        let captured = done_rx.await.unwrap();
        assert_eq!(
            captured,
            format!("http://127.0.0.1:{port}/auth/callback?code=pkce_secret_123&sb_flow_id=flow_9")
        );
        server.await.unwrap();
    }

    #[tokio::test]
    async fn cancellation_stops_loopback_listener() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        let server = tokio::spawn(async move {
            serve_loopback_once(listener, port, cancel_rx, |_| {}).await;
        });
        cancel_tx.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
    }
}
