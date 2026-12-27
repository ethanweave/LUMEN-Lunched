use crate::accounts::oauth::{OAuthError, OAuthErrorKind};
use oauth2::url::form_urlencoded;
use std::net::{Ipv6Addr, SocketAddrV6};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

const MAX_REQUEST_BYTES: usize = 16 * 1024;
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECTION_POLL_INTERVAL: Duration = Duration::from_millis(200);

pub(super) struct LoopbackListener {
    ipv4: TcpListener,
    ipv6: Option<TcpListener>,
    port: u16,
}

impl LoopbackListener {
    pub(super) fn port(&self) -> u16 {
        self.port
    }

    async fn accept(&self) -> std::io::Result<TcpStream> {
        if let Some(ipv6) = &self.ipv6 {
            tokio::select! {
                result = self.ipv4.accept() => result.map(|(stream, _)| stream),
                result = ipv6.accept() => result.map(|(stream, _)| stream),
            }
        } else {
            self.ipv4.accept().await.map(|(stream, _)| stream)
        }
    }
}

pub(super) async fn bind_loopback() -> Result<(Arc<LoopbackListener>, String), String> {
    let ipv4 = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|_| "无法启动本地登录回调服务，请检查本机网络后重试".to_string())?;
    let port = ipv4
        .local_addr()
        .map_err(|_| "无法确定本地登录回调端口".to_string())?
        .port();
    let ipv6 = TcpListener::bind(SocketAddrV6::new(Ipv6Addr::LOCALHOST, port, 0, 0))
        .await
        .ok();
    Ok((
        Arc::new(LoopbackListener { ipv4, ipv6, port }),
        format!("http://localhost:{port}/callback"),
    ))
}

pub(super) async fn wait_for_callback(
    listener: Arc<LoopbackListener>,
    expected_state: &str,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<CallbackGrant, OAuthError> {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(cancelled());
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(timeout());
        }
        let wait = deadline
            .saturating_duration_since(now)
            .min(CONNECTION_POLL_INTERVAL);
        match tokio::time::timeout(wait, listener.accept()).await {
            Err(_) => continue,
            Ok(Err(_)) => {
                return Err(oauth_error(
                    OAuthErrorKind::Other,
                    "接收 Microsoft 登录回调失败，请重新登录",
                ))
            }
            Ok(Ok(stream)) => {
                if let Some(result) =
                    handle_connection(stream, listener.port(), expected_state).await
                {
                    return result;
                }
            }
        }
    }
}

pub(super) struct CallbackGrant {
    code: String,
    stream: TcpStream,
}

impl CallbackGrant {
    pub(super) fn code(&self) -> &str {
        &self.code
    }

    pub(super) async fn respond(mut self, success: bool, message: &str) {
        let _ = write_response(&mut self.stream, 200, success, message).await;
    }
}

async fn handle_connection(
    mut stream: TcpStream,
    port: u16,
    expected_state: &str,
) -> Option<Result<CallbackGrant, OAuthError>> {
    let request = match read_request(&mut stream).await {
        Ok(request) => request,
        Err(()) => {
            let _ = write_response(&mut stream, 400, false, "登录回调请求无效").await;
            return None;
        }
    };
    let mut parts = request.request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let target = parts.next().unwrap_or_default();
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    if path != "/callback" {
        let _ = write_response(&mut stream, 404, false, "未找到登录回调地址").await;
        return None;
    }
    if method != "GET" {
        let _ = write_response(&mut stream, 405, false, "登录回调请求方法无效").await;
        return Some(Err(oauth_error(
            OAuthErrorKind::Other,
            "Microsoft 登录回调请求方法无效，请重新登录",
        )));
    }
    if !host_header_is_loopback(request.host.as_deref(), Some(port)) {
        let _ = write_response(&mut stream, 400, false, "登录回调来源校验失败").await;
        return Some(Err(oauth_error(
            OAuthErrorKind::Other,
            "Microsoft 登录回调来源校验失败，请重新登录",
        )));
    }

    let result = parse_callback_target(target, expected_state);
    match result {
        Ok(code) => {
            return Some(Ok(CallbackGrant { code, stream }));
        }
        Err(error) => {
            if error.kind == OAuthErrorKind::Cancelled {
                let _ = write_response(&mut stream, 200, false, "Microsoft 登录已取消").await;
            } else {
                let _ = write_response(&mut stream, 400, false, "Microsoft 登录未能完成").await;
            }
            Some(Err(error))
        }
    }
}

struct HttpRequest {
    request_line: String,
    host: Option<String>,
}

async fn read_request(stream: &mut TcpStream) -> Result<HttpRequest, ()> {
    let mut buffer = Vec::with_capacity(2048);
    let mut chunk = [0_u8; 2048];
    let header_end = tokio::time::timeout(REQUEST_READ_TIMEOUT, async {
        loop {
            let read = stream.read(&mut chunk).await.map_err(|_| ())?;
            if read == 0 {
                return Err(());
            }
            buffer.extend_from_slice(&chunk[..read]);
            if let Some(index) = find_bytes(&buffer, b"\r\n\r\n") {
                return Ok(index);
            }
            if buffer.len() >= MAX_REQUEST_BYTES {
                return Err(());
            }
        }
    })
    .await
    .map_err(|_| ())??;

    let header = std::str::from_utf8(&buffer[..header_end]).map_err(|_| ())?;
    let mut lines = header.split("\r\n");
    let request_line = lines.next().ok_or(())?.to_string();
    let mut host = None;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("host") {
                host = Some(value.trim().to_string());
                break;
            }
        }
    }
    Ok(HttpRequest { request_line, host })
}

fn host_header_is_loopback(host: Option<&str>, port: Option<u16>) -> bool {
    let Some(host) = host else {
        return false;
    };
    let Some(port) = port else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == format!("localhost:{port}")
        || host == format!("127.0.0.1:{port}")
        || host == format!("[::1]:{port}")
}

fn parse_callback_target(target: &str, expected_state: &str) -> Result<String, OAuthError> {
    let Some((path, query)) = target.split_once('?') else {
        return Err(oauth_error(
            OAuthErrorKind::Other,
            "Microsoft 登录回调不完整，请重新登录",
        ));
    };
    if path != "/callback" {
        return Err(oauth_error(
            OAuthErrorKind::Other,
            "Microsoft 登录回调地址无效，请重新登录",
        ));
    }

    let mut code = None;
    let mut state = None;
    let mut error = None;
    let mut error_description = false;
    for (key, value) in form_urlencoded::parse(query.as_bytes()) {
        let key = key.as_ref();
        let value = value.as_ref();
        match key {
            "code" => set_once(&mut code, value, "授权码")?,
            "state" => set_once(&mut state, value, "登录状态")?,
            "error" => set_once(&mut error, value, "错误代码")?,
            "error_description" => {
                if error_description {
                    return Err(invalid_callback());
                }
                error_description = true;
            }
            "error_uri" | "session_state" | "correlation_id" => {}
            _ => {}
        }
    }

    let state = state
        .filter(|value| !value.is_empty())
        .ok_or_else(invalid_callback)?;
    if state.len() > 512 || !constant_time_eq(state.as_bytes(), expected_state.as_bytes()) {
        return Err(oauth_error(
            OAuthErrorKind::Other,
            "Microsoft 登录状态校验失败，已拒绝本次回调，请重新登录",
        ));
    }
    if let Some(error) = error {
        if code.is_some() {
            return Err(invalid_callback());
        }
        return Err(map_callback_error(&error));
    }
    let code = code.filter(|value| !value.is_empty()).ok_or_else(|| {
        oauth_error(
            OAuthErrorKind::Other,
            "Microsoft 登录回调缺少授权码，请重新登录",
        )
    })?;
    if code.len() > 8192 {
        return Err(invalid_callback());
    }
    Ok(code)
}

fn set_once(slot: &mut Option<String>, value: &str, label: &str) -> Result<(), OAuthError> {
    if slot.is_some() {
        return Err(oauth_error(
            OAuthErrorKind::Other,
            format!("Microsoft 登录回调包含重复的{label}，已拒绝本次登录"),
        ));
    }
    *slot = Some(value.to_string());
    Ok(())
}

fn map_callback_error(code: &str) -> OAuthError {
    match code {
        "access_denied" | "authorization_declined" => {
            oauth_error(OAuthErrorKind::Cancelled, "已取消 Microsoft 账号授权")
        }
        "interaction_required" | "consent_required" | "login_required" => oauth_error(
            OAuthErrorKind::NeedsReauth,
            "Microsoft 要求重新确认登录，请重新尝试",
        ),
        "server_error" | "temporarily_unavailable" => oauth_error(
            OAuthErrorKind::Other,
            "Microsoft 登录服务暂时不可用，请稍后重试",
        ),
        "invalid_client" | "unauthorized_client" => oauth_error(
            OAuthErrorKind::Other,
            "LUMEN 的 Microsoft 应用配置无效，请确认已启用公共客户端登录",
        ),
        "invalid_scope" => oauth_error(
            OAuthErrorKind::Other,
            "LUMEN 的 Microsoft 应用尚未配置所需权限范围",
        ),
        "invalid_request" => oauth_error(
            OAuthErrorKind::Other,
            "Microsoft 登录请求或本地回调地址配置无效，请检查应用注册后重试",
        ),
        _ => oauth_error(OAuthErrorKind::Other, "Microsoft 登录未获授权，请重新登录"),
    }
}

fn invalid_callback() -> OAuthError {
    oauth_error(
        OAuthErrorKind::Other,
        "Microsoft 登录回调参数无效，请重新登录",
    )
}

fn cancelled() -> OAuthError {
    oauth_error(OAuthErrorKind::Cancelled, "登录已取消")
}

fn timeout() -> OAuthError {
    oauth_error(
        OAuthErrorKind::Other,
        "Microsoft 登录等待超时，请返回启动器重新登录",
    )
}

fn oauth_error(kind: OAuthErrorKind, message: impl Into<String>) -> OAuthError {
    OAuthError {
        kind,
        message: message.into(),
    }
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0_u8, |acc, (left, right)| acc | (left ^ right))
        == 0
}

async fn write_response(
    stream: &mut TcpStream,
    status: u16,
    success: bool,
    message: &str,
) -> Result<(), ()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let status_color = if success {
        "var(--status-success)"
    } else {
        "var(--status-error)"
    };
    let title = if success {
        "登录成功"
    } else if message.contains("取消") {
        "登录已取消"
    } else {
        "登录未能完成"
    };
    let body = format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>LUMEN · {title}</title><style>:root{{color-scheme:light;--canvas:#f5f5f7;--surface:#ffffff;--border:#d8d8dd;--primary:#1d1d1f;--secondary:#5f5f66;--status-success:#1d1d1f;--status-error:#c90016}}@media(prefers-color-scheme:dark){{:root{{color-scheme:dark;--canvas:#1c1c1e;--surface:#2c2c2e;--border:#48484a;--primary:#f5f5f7;--secondary:#a8a8ad;--status-success:#f5f5f7;--status-error:#ff6961}}}}*{{box-sizing:border-box}}body{{margin:0;min-height:100vh;display:grid;place-items:center;background:var(--canvas);color:var(--primary);font-family:\"Segoe UI Variable Text\",\"Segoe UI Variable\",\"Microsoft YaHei UI\",\"Microsoft YaHei\",sans-serif}}main{{width:min(420px,calc(100vw - 40px));padding:32px;border:1px solid var(--border);border-radius:14px;background:var(--surface);box-shadow:0 16px 44px rgba(0,0,0,.12);text-align:center}}b{{display:block;font-size:23px;margin:14px 0 8px;font-weight:600}}p{{margin:0;color:var(--secondary);font-size:14px;line-height:1.6}}.dot{{width:32px;height:3px;border-radius:999px;background:{status_color};margin:0 auto 18px}}</style></head><body><main><div class=\"dot\"></div><b>{title}</b><p>{message}。可关闭此页面并返回 LUMEN Launcher。</p></main></body></html>"
    );
    let headers = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nX-Content-Type-Options: nosniff\r\n\r\n",
        body.len()
    );
    tokio::time::timeout(REQUEST_READ_TIMEOUT, async {
        stream.write_all(headers.as_bytes()).await?;
        stream.write_all(body.as_bytes()).await?;
        stream.shutdown().await
    })
    .await
    .map_err(|_| ())?
    .map_err(|_| ())
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_callback_and_rejects_state_or_duplicate_errors() {
        assert!(host_header_is_loopback(
            Some("localhost:43123"),
            Some(43123)
        ));
        assert!(host_header_is_loopback(
            Some("127.0.0.1:43123"),
            Some(43123)
        ));
        assert!(host_header_is_loopback(Some("[::1]:43123"), Some(43123)));
        assert!(!host_header_is_loopback(
            Some("evil.example:43123"),
            Some(43123)
        ));
        assert!(!host_header_is_loopback(
            Some("localhost:43124"),
            Some(43123)
        ));
        assert_eq!(
            parse_callback_target(
                "/callback?code=abc%2Bdef&state=expected&session_state=ignored",
                "expected"
            )
            .unwrap(),
            "abc+def"
        );
        assert!(parse_callback_target("/callback?code=a&state=wrong", "expected").is_err());
        assert!(
            parse_callback_target("/callback?code=a&code=b&state=expected", "expected").is_err()
        );
        assert!(parse_callback_target(
            "/callback?code=a&state=expected&error=access_denied",
            "expected"
        )
        .is_err());
        let denied =
            parse_callback_target("/callback?error=access_denied&state=expected", "expected")
                .unwrap_err();
        assert_eq!(denied.kind, OAuthErrorKind::Cancelled);
    }

    #[tokio::test]
    async fn loopback_receives_code_and_returns_static_page() {
        let (listener, redirect_uri) = bind_loopback().await.unwrap();
        let port = listener.port();
        let state = "state-fixture".to_string();
        let cancel = Arc::new(AtomicBool::new(false));
        let task = tokio::spawn({
            let listener = listener.clone();
            let cancel = cancel.clone();
            async move {
                wait_for_callback(
                    listener,
                    &state,
                    &cancel,
                    Instant::now() + Duration::from_secs(5),
                )
                .await
            }
        });
        tokio::task::yield_now().await;
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request = format!(
            "GET /callback?code=code-fixture&state=state-fixture HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let grant = task.await.unwrap().unwrap();
        assert_eq!(grant.code(), "code-fixture");
        grant.respond(true, "Microsoft 账号已授权").await;
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        assert!(response.starts_with("HTTP/1.1 200 OK"));
        assert!(response.contains("Microsoft 账号已授权"));
        assert!(!response.contains("code-fixture"));
        assert!(redirect_uri.starts_with("http://localhost:"));
        assert!(redirect_uri.ends_with("/callback"));
    }

    #[tokio::test]
    async fn loopback_timeout_is_explicit_and_cancel_is_fast() {
        let (listener, _) = bind_loopback().await.unwrap();
        let cancel = AtomicBool::new(false);
        let error =
            match wait_for_callback(listener.clone(), "state", &cancel, Instant::now()).await {
                Err(error) => error,
                Ok(_) => panic!("expired callback listener must time out"),
            };
        assert!(error.message.contains("等待超时"));
        assert_eq!(error.kind, OAuthErrorKind::Other);

        cancel.store(true, Ordering::SeqCst);
        let error = match wait_for_callback(
            listener,
            "state",
            &cancel,
            Instant::now() + Duration::from_secs(5),
        )
        .await
        {
            Err(error) => error,
            Ok(_) => panic!("cancelled callback listener must stop"),
        };
        assert_eq!(error.kind, OAuthErrorKind::Cancelled);
    }
}
