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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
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
        serve_loopback_once(listener, port, cancel_rx, move |payload| {
            let _ = app.emit(AUTH_CALLBACK_EVENT, payload);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        })
        .await;
    });

    Ok(redirect_url)
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .map(|pos| pos + 4)
}

fn parse_content_length(header_bytes: &[u8]) -> Option<usize> {
    let text = std::str::from_utf8(header_bytes).ok()?;
    for line in text.split("\r\n").skip(1) {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                return value.trim().parse::<usize>().ok();
            }
        }
    }
    None
}

async fn read_http_request(stream: &mut TcpStream) -> Option<String> {
    let mut buffer = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let mut header_end: Option<usize> = None;
    let mut target_len: Option<usize> = None;
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            break;
        }
        if buffer.len().saturating_add(read) > MAX_REQUEST_BYTES {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if header_end.is_none() {
            if let Some(end) = find_header_end(&buffer) {
                header_end = Some(end);
                let content_len = parse_content_length(&buffer[..end]).unwrap_or(0);
                let needed = end.checked_add(content_len)?;
                if needed > MAX_REQUEST_BYTES {
                    return None;
                }
                target_len = Some(needed);
            }
        }
        if let Some(needed) = target_len {
            if buffer.len() >= needed {
                break;
            }
        }
    }
    String::from_utf8(buffer).ok()
}

fn parse_callback_payload(raw_request: &str, expected_host: &str) -> Option<OAuthCallbackPayload> {
    let (headers_part, body_part) = raw_request.split_once("\r\n\r\n")?;
    let mut lines = headers_part.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?;
    let target = parts.next()?;
    let version = parts.next()?;
    if !version.starts_with("HTTP/1.") {
        return None;
    }

    let mut host_matches = false;
    let mut is_form_urlencoded = false;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let trimmed_name = name.trim();
            let trimmed_val = value.trim();
            if trimmed_name.eq_ignore_ascii_case("host") {
                host_matches = trimmed_val.eq_ignore_ascii_case(expected_host);
            } else if trimmed_name.eq_ignore_ascii_case("content-type") {
                is_form_urlencoded = trimmed_val
                    .to_ascii_lowercase()
                    .starts_with("application/x-www-form-urlencoded");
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

    if method == "GET" {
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
        return Some(OAuthCallbackPayload {
            url: url.to_string(),
            access_token: None,
            refresh_token: None,
            state: None,
        });
    }

    if method == "POST" && is_form_urlencoded {
        let form_url = Url::parse(&format!("http://{expected_host}/auth/callback?{body_part}")).ok()?;
        let mut access_token: Option<String> = None;
        let mut refresh_token: Option<String> = None;
        let mut state: Option<String> = None;
        for (key, value) in form_url.query_pairs() {
            if value.is_empty() {
                continue;
            }
            match key.as_ref() {
                "access_token" => access_token = Some(value.into_owned()),
                "refresh_token" => refresh_token = Some(value.into_owned()),
                "state" => state = Some(value.into_owned()),
                _ => {}
            }
        }
        if access_token.is_some() && refresh_token.is_some() && state.is_some() {
            return Some(OAuthCallbackPayload {
                url: format!("http://{expected_host}/auth/callback"),
                access_token,
                refresh_token,
                state,
            });
        }
    }

    None
}

async fn serve_loopback_once<F>(
    listener: TcpListener,
    port: u16,
    mut cancel_rx: oneshot::Receiver<()>,
    on_callback: F,
) where
    F: FnOnce(OAuthCallbackPayload) + Send + 'static,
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
                read_http_request(&mut stream),
            )
            .await
            .ok()
            .flatten();

            if let Some(payload) = raw
                .as_deref()
                .and_then(|request| parse_callback_payload(request, &expected_host))
            {
                let _ = stream.write_all(SUCCESS_RESPONSE).await;
                let _ = stream.flush().await;
                let _ = stream.shutdown().await;
                if let Some(callback) = on_callback.take() {
                    callback(payload);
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
            captured.url,
            format!("http://127.0.0.1:{port}/auth/callback?code=pkce_secret_123&sb_flow_id=flow_9")
        );
        assert!(captured.access_token.is_none());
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

    #[tokio::test]
    async fn loopback_captures_post_session_handoff() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (_cancel_tx, cancel_rx) = oneshot::channel();
        let (done_tx, done_rx) = oneshot::channel();

        let server = tokio::spawn(async move {
            serve_loopback_once(listener, port, cancel_rx, move |payload| {
                let _ = done_tx.send(payload);
            })
            .await;
        });

        let body = "access_token=at_123&refresh_token=rt_456&state=nonce_abcdef123456";
        let req = format!(
            "POST /auth/callback HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).await.unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));

        let captured = done_rx.await.unwrap();
        assert_eq!(captured.access_token.as_deref(), Some("at_123"));
        assert_eq!(captured.refresh_token.as_deref(), Some("rt_456"));
        assert_eq!(captured.state.as_deref(), Some("nonce_abcdef123456"));
        server.await.unwrap();
    }
}
