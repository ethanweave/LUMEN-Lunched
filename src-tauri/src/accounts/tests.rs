use super::*;
use crate::accounts::oauth::{
    BoxFuture, OAuthError, OAuthErrorKind, OAuthTokenSet, OAuthTransport,
};
use crate::accounts::services::{build_http_client, AuthServices, ServiceEndpoints};
use crate::accounts::store::{
    accounts_file, oauth_config_file, KeyringSecretStore, MemorySecretStore, SecretStore,
};
use oauth2::StandardDeviceAuthorizationResponse;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const TEST_CLIENT_ID: &str = "11111111-2222-4333-8444-555555555555";
const ENV_CLIENT_ID: &str = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
const FILE_CLIENT_ID: &str = "12222222-3333-4444-8555-666666666666";
const BUILD_CLIENT_ID: &str = "13333333-4444-4555-8666-777777777777";
const ACCOUNT_A: &str = "0123456789abcdef0123456789abcdef";
const ACCOUNT_B: &str = "fedcba9876543210fedcba9876543210";
const DEVICE_CODE_FIXTURE: &str = "test-device-code-secret";
const MS_ACCESS_A: &str = "test-ms-access-a";
const REFRESH_A_1: &str = "test-refresh-a-1";
const REFRESH_A_2: &str = "test-refresh-a-2";
const REFRESH_A_3: &str = "test-refresh-a-3";
const REFRESH_B_1: &str = "test-refresh-b-1";
const TEST_XUID: &str = "2535412345678901";

struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "lumen-account-tests-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create test root");
        Self { path }
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone)]
struct TokenSpec {
    access: String,
    refresh: Option<String>,
    expires_in: u64,
}

impl TokenSpec {
    fn new(access: &str, refresh: Option<&str>) -> Self {
        Self {
            access: access.to_string(),
            refresh: refresh.map(str::to_string),
            expires_in: 3600,
        }
    }
}

enum PollMode {
    Immediate(TokenSpec),
    WaitForCancel,
    Error(OAuthError),
}

struct MockOAuthState {
    authorization_request: Option<(String, String, String, String)>,
    authorization_exchanges: Vec<(String, String, String, String)>,
    authorization_token: Option<Result<TokenSpec, OAuthError>>,
    device_requests: usize,
    poll_modes: VecDeque<PollMode>,
    refresh_results: VecDeque<Result<TokenSpec, OAuthError>>,
    refresh_inputs: Vec<String>,
    refresh_calls: usize,
    refresh_delay_ms: u64,
}

struct MockOAuthTransport {
    state: Mutex<MockOAuthState>,
}

impl MockOAuthTransport {
    fn new(
        poll_modes: impl IntoIterator<Item = PollMode>,
        refresh_results: impl IntoIterator<Item = Result<TokenSpec, OAuthError>>,
    ) -> Self {
        Self {
            state: Mutex::new(MockOAuthState {
                authorization_request: None,
                authorization_exchanges: Vec::new(),
                authorization_token: None,
                device_requests: 0,
                poll_modes: poll_modes.into_iter().collect(),
                refresh_results: refresh_results.into_iter().collect(),
                refresh_inputs: Vec::new(),
                refresh_calls: 0,
                refresh_delay_ms: 0,
            }),
        }
    }

    fn device_requests(&self) -> usize {
        self.state.lock().unwrap().device_requests
    }

    fn configure_authorization_token(&self, spec: TokenSpec) {
        self.state.lock().unwrap().authorization_token = Some(Ok(spec));
    }

    fn configure_authorization_error(&self, error: OAuthError) {
        self.state.lock().unwrap().authorization_token = Some(Err(error));
    }

    fn authorization_request(&self) -> Option<(String, String, String, String)> {
        self.state.lock().unwrap().authorization_request.clone()
    }

    fn authorization_exchanges(&self) -> Vec<(String, String, String, String)> {
        self.state.lock().unwrap().authorization_exchanges.clone()
    }

    fn refresh_calls(&self) -> usize {
        self.state.lock().unwrap().refresh_calls
    }

    fn refresh_inputs(&self) -> Vec<String> {
        self.state.lock().unwrap().refresh_inputs.clone()
    }

    fn set_refresh_delay_ms(&self, delay_ms: u64) {
        self.state.lock().unwrap().refresh_delay_ms = delay_ms;
    }
}

impl OAuthTransport for MockOAuthTransport {
    fn create_authorization_request(
        &self,
        client_id: &str,
        redirect_uri: &str,
    ) -> Result<crate::accounts::oauth::AuthorizationCodeRequest, OAuthError> {
        let state = "mock-csrf-state".to_string();
        let verifier = "mock-pkce-verifier-abcdefghijklmnopqrstuvwxyz-1234567890".to_string();
        let query = oauth2::url::form_urlencoded::Serializer::new(String::new())
            .append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("state", &state)
            .finish();
        self.state.lock().unwrap().authorization_request = Some((
            client_id.to_string(),
            redirect_uri.to_string(),
            state.clone(),
            verifier.clone(),
        ));
        Ok(crate::accounts::oauth::AuthorizationCodeRequest {
            authorization_url: format!(
                "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize?{query}"
            ),
            csrf_state: state,
            pkce_verifier: verifier,
            redirect_uri: redirect_uri.to_string(),
        })
    }

    fn exchange_authorization_code<'a>(
        &'a self,
        client_id: &'a str,
        redirect_uri: &'a str,
        code: &'a str,
        pkce_verifier: &'a str,
    ) -> BoxFuture<'a, Result<OAuthTokenSet, OAuthError>> {
        Box::pin(async move {
            let result = {
                let mut state = self.state.lock().unwrap();
                state.authorization_exchanges.push((
                    client_id.to_string(),
                    redirect_uri.to_string(),
                    code.to_string(),
                    pkce_verifier.to_string(),
                ));
                state.authorization_token.take()
            };
            match result {
                Some(Ok(spec)) => Ok(OAuthTokenSet {
                    access_token: spec.access,
                    refresh_token: spec.refresh,
                    expires_in_seconds: spec.expires_in,
                }),
                Some(Err(error)) => Err(error),
                None => Err(OAuthError {
                    kind: OAuthErrorKind::Other,
                    message: "测试授权码 Token 队列为空".to_string(),
                }),
            }
        })
    }

    fn request_device_code<'a>(
        &'a self,
        _client_id: &'a str,
    ) -> BoxFuture<'a, Result<StandardDeviceAuthorizationResponse, OAuthError>> {
        Box::pin(async move {
            self.state.lock().unwrap().device_requests += 1;
            serde_json::from_value(json!({
                "device_code": DEVICE_CODE_FIXTURE,
                "user_code": "ABCD-EFGH",
                "verification_uri": "https://microsoft.com/devicelogin",
                "expires_in": 900,
                "interval": 1
            }))
            .map_err(|_| OAuthError {
                kind: OAuthErrorKind::Other,
                message: "测试 Device Code 响应构造失败".to_string(),
            })
        })
    }

    fn poll_device_token<'a>(
        &'a self,
        _client_id: &'a str,
        _details: StandardDeviceAuthorizationResponse,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, Result<OAuthTokenSet, OAuthError>> {
        Box::pin(async move {
            let mode = self.state.lock().unwrap().poll_modes.pop_front();
            match mode {
                Some(PollMode::Immediate(spec)) => Ok(OAuthTokenSet {
                    access_token: spec.access,
                    refresh_token: spec.refresh,
                    expires_in_seconds: spec.expires_in,
                }),
                Some(PollMode::WaitForCancel) => loop {
                    if cancel.load(Ordering::SeqCst) {
                        return Err(OAuthError {
                            kind: OAuthErrorKind::Cancelled,
                            message: "登录已取消".to_string(),
                        });
                    }
                    tokio::time::sleep(Duration::from_millis(15)).await;
                },
                Some(PollMode::Error(error)) => Err(error),
                None => Err(OAuthError {
                    kind: OAuthErrorKind::Other,
                    message: "测试 OAuth 队列为空".to_string(),
                }),
            }
        })
    }

    fn refresh_token<'a>(
        &'a self,
        _client_id: &'a str,
        refresh_token: &'a str,
    ) -> BoxFuture<'a, Result<OAuthTokenSet, OAuthError>> {
        Box::pin(async move {
            let (delay_ms, result) = {
                let mut state = self.state.lock().unwrap();
                state.refresh_inputs.push(refresh_token.to_string());
                state.refresh_calls += 1;
                (state.refresh_delay_ms, state.refresh_results.pop_front())
            };
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            match result {
                Some(Ok(spec)) => Ok(OAuthTokenSet {
                    access_token: spec.access,
                    refresh_token: spec.refresh,
                    expires_in_seconds: spec.expires_in,
                }),
                Some(Err(error)) => Err(error),
                None => Err(OAuthError {
                    kind: OAuthErrorKind::Other,
                    message: "测试刷新队列为空".to_string(),
                }),
            }
        })
    }
}

struct FakeOpener {
    urls: Mutex<Vec<String>>,
    fail_next: AtomicBool,
}

impl FakeOpener {
    fn new() -> Self {
        Self {
            urls: Mutex::new(Vec::new()),
            fail_next: AtomicBool::new(false),
        }
    }

    fn urls(&self) -> Vec<String> {
        self.urls.lock().unwrap().clone()
    }

    fn fail_next(&self) {
        self.fail_next.store(true, Ordering::SeqCst);
    }
}

impl LoginPageOpener for FakeOpener {
    fn open(&self, url: &str) -> Result<(), String> {
        self.urls.lock().unwrap().push(url.to_string());
        if self.fail_next.swap(false, Ordering::SeqCst) {
            Err("无法自动打开默认浏览器".to_string())
        } else {
            Ok(())
        }
    }
}

#[derive(Clone)]
struct RequestLog {
    method: String,
    path: String,
    authorization: Option<String>,
    contract_version: Option<String>,
    accept: Option<String>,
    body: String,
}

struct MockServiceState {
    xsts_error: Option<u64>,
    xsts_error_without_code: bool,
    empty_entitlements: bool,
    unknown_entitlements: bool,
    minecraft_login_missing_expiry: bool,
    profile_404: bool,
    profile_id: String,
    profile_name: String,
    xsts_user_hash: String,
    invalid_app_registration: bool,
    requests: Vec<RequestLog>,
}

struct MockMinecraftService {
    base_url: String,
    state: Arc<Mutex<MockServiceState>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockMinecraftService {
    fn new(profile_id: &str, profile_name: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock service");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let address = listener.local_addr().expect("mock address");
        let state = Arc::new(Mutex::new(MockServiceState {
            xsts_error: None,
            xsts_error_without_code: false,
            empty_entitlements: false,
            unknown_entitlements: false,
            minecraft_login_missing_expiry: false,
            profile_404: false,
            profile_id: profile_id.to_string(),
            profile_name: profile_name.to_string(),
            xsts_user_hash: "test-user-hash".to_string(),
            invalid_app_registration: false,
            requests: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_state = state.clone();
        let thread_stop = stop.clone();
        let handle = thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => handle_mock_connection(stream, &thread_state),
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Self {
            base_url: format!("http://{address}"),
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn endpoints(&self) -> ServiceEndpoints {
        ServiceEndpoints {
            xbox_live: format!("{}/xbox", self.base_url),
            xsts: format!("{}/xsts", self.base_url),
            minecraft_login: format!("{}/mc/login", self.base_url),
            minecraft_entitlements: format!("{}/mc/entitlements", self.base_url),
            minecraft_profile: format!("{}/mc/profile", self.base_url),
        }
    }

    fn set_xsts_error(&self, code: Option<u64>) {
        self.state.lock().unwrap().xsts_error = code;
    }

    fn set_xsts_error_without_code(&self, missing: bool) {
        self.state.lock().unwrap().xsts_error_without_code = missing;
    }

    fn set_empty_entitlements(&self, empty: bool) {
        self.state.lock().unwrap().empty_entitlements = empty;
    }

    fn set_unknown_entitlements(&self, unknown: bool) {
        self.state.lock().unwrap().unknown_entitlements = unknown;
    }

    fn set_minecraft_login_missing_expiry(&self, missing: bool) {
        self.state.lock().unwrap().minecraft_login_missing_expiry = missing;
    }

    fn set_profile_404(&self, not_found: bool) {
        self.state.lock().unwrap().profile_404 = not_found;
    }

    fn set_xsts_user_hash(&self, user_hash: &str) {
        self.state.lock().unwrap().xsts_user_hash = user_hash.to_string();
    }

    fn set_invalid_app_registration(&self, invalid: bool) {
        self.state.lock().unwrap().invalid_app_registration = invalid;
    }

    fn set_profile(&self, id: &str, name: &str) {
        let mut state = self.state.lock().unwrap();
        state.profile_id = id.to_string();
        state.profile_name = name.to_string();
    }

    fn requests(&self) -> Vec<RequestLog> {
        self.state.lock().unwrap().requests.clone()
    }
}

impl Drop for MockMinecraftService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn handle_mock_connection(mut stream: TcpStream, state: &Arc<Mutex<MockServiceState>>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 2048];
    let header_end = loop {
        match stream.read(&mut chunk) {
            Ok(0) => return,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(index) = find_bytes(&buffer, b"\r\n\r\n") {
                    break index + 4;
                }
                if buffer.len() > 64 * 1024 {
                    return;
                }
            }
            Err(_) => return,
        }
    };
    let header_text = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut line_parts = request_line.split_whitespace();
    let method = line_parts.next().unwrap_or_default().to_string();
    let path = line_parts.next().unwrap_or_default().to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    while buffer.len() < header_end + content_length {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(_) => break,
        }
    }
    let body =
        String::from_utf8_lossy(&buffer[header_end..buffer.len().min(header_end + content_length)])
            .to_string();
    let authorization = headers.get("authorization").cloned();
    let contract_version = headers.get("x-xbl-contract-version").cloned();
    let accept = headers.get("accept").cloned();

    let mut service = state.lock().unwrap();
    service.requests.push(RequestLog {
        method,
        path: path.clone(),
        authorization,
        contract_version,
        accept,
        body: body.clone(),
    });
    let profile_id = service.profile_id.clone();
    let profile_name = service.profile_name.clone();
    let xsts_error = service.xsts_error;
    let xsts_error_without_code = service.xsts_error_without_code;
    let empty_entitlements = service.empty_entitlements;
    let unknown_entitlements = service.unknown_entitlements;
    let minecraft_login_missing_expiry = service.minecraft_login_missing_expiry;
    let profile_404 = service.profile_404;
    let xsts_user_hash = service.xsts_user_hash.clone();
    let invalid_app_registration = service.invalid_app_registration;

    let (status, body) = match path.as_str() {
        "/xbox" => (
            200,
            json!({
                "Token": "test-xbox-token",
                "DisplayClaims": { "xui": [{ "uhs": "test-user-hash", "xid": TEST_XUID }] }
            }),
        ),
        "/xsts" if xsts_error.is_some() => (
            401,
            json!({ "XErr": xsts_error.unwrap_or_default(), "Message": "mock xsts error" }),
        ),
        "/xsts" if xsts_error_without_code => {
            (401, json!({ "Message": "mock xsts error without XErr" }))
        }
        "/xsts" => (
            200,
            json!({
                "Token": "test-xsts-token",
                "DisplayClaims": { "xui": [{ "uhs": xsts_user_hash, "xid": TEST_XUID }] }
            }),
        ),
        "/mc/login" if invalid_app_registration => (
            403,
            json!({
                "error": "Invalid app registration",
                "errorMessage": "server-error-message-should-not-leak"
            }),
        ),
        "/mc/login" if minecraft_login_missing_expiry => (
            200,
            json!({ "access_token": "test-minecraft-access-token" }),
        ),
        "/mc/login" => (
            200,
            json!({ "access_token": "test-minecraft-access-token", "expires_in": 86400 }),
        ),
        "/mc/entitlements" if empty_entitlements => (200, json!({ "items": [] })),
        "/mc/entitlements" if unknown_entitlements => (
            200,
            json!({ "items": [{ "name": "unrelated_game_entitlement" }] }),
        ),
        "/mc/entitlements" => (
            200,
            json!({ "items": [{ "name": "game_minecraft", "signature": "test-sig" }] }),
        ),
        "/mc/profile" if profile_404 => (404, json!({ "error": "NOT_FOUND" })),
        "/mc/profile" => (
            200,
            json!({
                "id": profile_id,
                "name": profile_name,
                "skins": [
                    { "id": "1", "state": "INACTIVE", "url": "http://textures.minecraft.net/texture/inactive" },
                    { "id": "2", "state": "ACTIVE", "url": "http://textures.minecraft.net/texture/active" }
                ],
                "capes": []
            }),
        ),
        _ => (404, json!({ "error": "not_found" })),
    };
    let payload = serde_json::to_vec(&body).unwrap_or_default();
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Error",
    };
    let headers = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    let _ = stream.write_all(headers.as_bytes());
    let _ = stream.write_all(&payload);
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

struct TestHarness {
    root: TempRoot,
    server: MockMinecraftService,
    secret: Arc<MemorySecretStore>,
    oauth: Arc<MockOAuthTransport>,
    opener: Arc<FakeOpener>,
}

impl TestHarness {
    fn new(
        label: &str,
        profile_id: &str,
        poll_modes: impl IntoIterator<Item = PollMode>,
        refresh_results: impl IntoIterator<Item = Result<TokenSpec, OAuthError>>,
    ) -> Self {
        Self {
            root: TempRoot::new(label),
            server: MockMinecraftService::new(profile_id, "TestPlayer"),
            secret: Arc::new(MemorySecretStore::new()),
            oauth: Arc::new(MockOAuthTransport::new(poll_modes, refresh_results)),
            opener: Arc::new(FakeOpener::new()),
        }
    }

    fn manager(&self) -> AccountManager {
        let http = build_http_client().expect("test http client");
        let services = AuthServices::new(http, self.server.endpoints());
        AccountManager::new_with_dependencies(
            self.root.path.clone(),
            services,
            self.oauth.clone(),
            self.secret.clone(),
            self.opener.clone(),
        )
    }

    fn configure_client(&self, manager: &AccountManager) {
        manager
            .set_client_id(TEST_CLIENT_ID)
            .expect("configure test client id");
    }
}

fn oauth_error(kind: OAuthErrorKind, message: &str) -> OAuthError {
    OAuthError {
        kind,
        message: message.to_string(),
    }
}

#[test]
fn oauth_config_priority_and_guid_validation_are_deterministic() {
    let root = TempRoot::new("config");
    let env = resolve_oauth_config(&root.path, Some(ENV_CLIENT_ID), Some(BUILD_CLIENT_ID)).unwrap();
    assert_eq!(env.source, OAuthConfigSource::Environment);
    assert_eq!(env.client_id, ENV_CLIENT_ID);

    let saved = save_file_client_id(&root.path, FILE_CLIENT_ID).unwrap();
    assert_eq!(saved, FILE_CLIENT_ID);
    let from_file = resolve_oauth_config(&root.path, None, Some(BUILD_CLIENT_ID)).unwrap();
    assert_eq!(from_file.source, OAuthConfigSource::Build);
    assert_eq!(from_file.client_id, BUILD_CLIENT_ID);

    let legacy_file = resolve_oauth_config(&root.path, None, None).unwrap();
    assert_eq!(legacy_file.source, OAuthConfigSource::File);
    assert_eq!(legacy_file.client_id, FILE_CLIENT_ID);

    fs::remove_file(oauth_config_file(&root.path)).unwrap();
    let from_build = resolve_oauth_config(&root.path, None, Some(BUILD_CLIENT_ID)).unwrap();
    assert_eq!(from_build.source, OAuthConfigSource::Build);
    assert_eq!(from_build.client_id, BUILD_CLIENT_ID);

    let missing = resolve_oauth_config(&root.path, None, None).unwrap();
    assert!(!missing.configured);
    assert_eq!(missing.source, OAuthConfigSource::Missing);
    assert!(configured_client_id(&missing)
        .unwrap_err()
        .contains("LUMEN_MICROSOFT_CLIENT_ID"));

    assert!(save_file_client_id(&root.path, "not-a-guid").is_err());
    assert!(save_file_client_id(&root.path, "11111111-2222-3333-8444-55555555555g").is_err());
    assert!(save_file_client_id(&root.path, &TEST_CLIENT_ID.to_ascii_uppercase()).is_ok());
    assert!(!oauth_config_file(&root.path)
        .as_os_str()
        .to_string_lossy()
        .is_empty());
}

#[test]
fn url_and_xsts_error_mapping_cover_supported_cases() {
    assert!(validate_verification_uri("https://microsoft.com/devicelogin").is_ok());
    assert!(validate_verification_uri("https://www.microsoft.com/link").is_ok());
    assert!(validate_verification_uri("http://microsoft.com/devicelogin").is_err());
    assert!(validate_verification_uri("https://microsoft.com.evil.example/login").is_err());
    assert!(validate_verification_uri("https://example.com/device").is_err());

    assert!(services::map_xsts_error(2148916233).contains("Xbox 档案"));
    assert!(services::map_xsts_error(2148916235).contains("国家或地区"));
    assert!(services::map_xsts_error(2148916236).contains("成年验证"));
    assert!(services::map_xsts_error(2148916238).contains("家庭"));
    assert!(services::map_xsts_error(42).contains("XErr 42"));
}

#[tokio::test]
async fn browser_pkce_login_completes_full_chain_and_clears_callback() {
    const AUTH_CODE_FIXTURE: &str = "authorization-code-fixture";

    let harness = TestHarness::new("browser-login", ACCOUNT_A, [], []);
    harness
        .oauth
        .configure_authorization_token(TokenSpec::new(MS_ACCESS_A, Some(REFRESH_A_1)));
    let manager = harness.manager();
    harness.configure_client(&manager);

    let session = manager.start_browser_login(None).await.unwrap();
    assert!(session.browser_opened);
    assert!(session.browser_open_error.is_none());
    assert_eq!(session.expires_in_seconds, 600);
    assert!(manager.start_browser_login(None).await.is_err());

    let opened = harness.opener.urls();
    assert_eq!(opened.len(), 1);
    assert!(
        opened[0].starts_with("https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize?")
    );
    assert_eq!(session.authorization_url, opened[0]);
    let (client_id, redirect_uri, state, verifier) = harness.oauth.authorization_request().unwrap();
    assert_eq!(client_id, TEST_CLIENT_ID);
    assert!(verifier.len() >= 43);
    let redirect = oauth2::url::Url::parse(&redirect_uri).unwrap();
    assert_eq!(redirect.host_str(), Some("localhost"));
    assert_eq!(redirect.path(), "/callback");
    let port = redirect.port().unwrap();

    let callback = tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "GET /callback?code={AUTH_CODE_FIXTURE}&state={state} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    });
    let (account_state, response) = tokio::join!(
        manager.complete_browser_login(&session.flow_id, None),
        callback
    );
    let account_state = account_state.unwrap();
    let response = response.unwrap();
    assert!(response.starts_with("HTTP/1.1 200 OK"));
    assert!(response.contains("Microsoft 账号已授权"));
    assert!(!response.contains(AUTH_CODE_FIXTURE));

    assert_eq!(account_state.session_status, SessionStatus::Authenticated);
    assert_eq!(account_state.active_account_id.as_deref(), Some(ACCOUNT_A));
    assert_eq!(account_state.accounts[0].name, "TestPlayer");
    assert_eq!(
        harness.secret.get(ACCOUNT_A).unwrap().as_deref(),
        Some(REFRESH_A_1)
    );
    let exchanges = harness.oauth.authorization_exchanges();
    assert_eq!(
        exchanges,
        vec![(
            TEST_CLIENT_ID.to_string(),
            redirect_uri,
            AUTH_CODE_FIXTURE.to_string(),
            verifier.clone(),
        )]
    );
    assert_eq!(
        harness
            .server
            .requests()
            .iter()
            .map(|request| request.path.as_str())
            .collect::<Vec<_>>(),
        vec![
            "/xbox",
            "/xsts",
            "/mc/login",
            "/mc/entitlements",
            "/mc/profile"
        ]
    );
    let accounts_text = fs::read_to_string(accounts_file(&harness.root.path)).unwrap();
    assert!(!accounts_text.contains(REFRESH_A_1));
    assert!(!accounts_text.contains(MS_ACCESS_A));
    assert!(!accounts_text.contains(AUTH_CODE_FIXTURE));
    assert!(!accounts_text.contains(&verifier));
    assert!(manager
        .complete_browser_login(&session.flow_id, None)
        .await
        .is_err());
    assert!(!manager.cancel_device_login(&session.flow_id));
}

#[tokio::test]
async fn browser_login_open_failure_and_cancel_clear_listener_without_tokens() {
    let harness = TestHarness::new("browser-open-fail", ACCOUNT_A, [], []);
    harness
        .oauth
        .configure_authorization_token(TokenSpec::new(MS_ACCESS_A, Some(REFRESH_A_1)));
    let manager = Arc::new(harness.manager());
    harness.configure_client(&manager);
    harness.opener.fail_next();

    let session = manager.start_browser_login(None).await.unwrap();
    assert!(!session.browser_opened);
    assert!(session
        .browser_open_error
        .as_deref()
        .is_some_and(|message| message.contains("无法自动打开")));
    manager.open_login_page(&session.flow_id).unwrap();
    assert_eq!(harness.opener.urls().len(), 2);

    let flow_id = session.flow_id.clone();
    let completing_manager = manager.clone();
    let completion = tokio::spawn(async move {
        completing_manager
            .complete_browser_login(&flow_id, None)
            .await
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(manager.cancel_login(&session.flow_id));
    let error = completion.await.unwrap().unwrap_err();
    assert!(error.contains("登录已取消"));
    assert!(!manager.cancel_login(&session.flow_id));
    assert!(harness.oauth.authorization_exchanges().is_empty());
    assert!(harness.server.requests().is_empty());
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
}

#[tokio::test]
async fn browser_callback_denial_maps_reason_and_never_exchanges_code() {
    let harness = TestHarness::new("browser-denied", ACCOUNT_A, [], []);
    harness
        .oauth
        .configure_authorization_token(TokenSpec::new(MS_ACCESS_A, Some(REFRESH_A_1)));
    let manager = harness.manager();
    harness.configure_client(&manager);
    let session = manager.start_browser_login(None).await.unwrap();
    let (_, redirect_uri, state, _) = harness.oauth.authorization_request().unwrap();
    let redirect = oauth2::url::Url::parse(&redirect_uri).unwrap();
    let port = redirect.port().unwrap();

    let callback = tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "GET /callback?error=access_denied&state={state} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    });
    let (result, response) = tokio::join!(
        manager.complete_browser_login(&session.flow_id, None),
        callback
    );
    let error = result.unwrap_err();
    let response = response.unwrap();
    assert!(error.contains("取消 Microsoft 账号授权"));
    assert!(response.contains("Microsoft 登录已取消"));
    assert!(harness.oauth.authorization_exchanges().is_empty());
    assert!(harness.server.requests().is_empty());
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!manager.cancel_device_login(&session.flow_id));
}

#[tokio::test]
async fn browser_code_exchange_failure_is_clear_and_retryable() {
    let harness = TestHarness::new("browser-exchange-error", ACCOUNT_A, [], []);
    harness.oauth.configure_authorization_error(oauth_error(
        OAuthErrorKind::Network,
        "无法连接 Microsoft 登录服务，请检查网络后重试",
    ));
    let manager = harness.manager();
    harness.configure_client(&manager);
    let session = manager.start_browser_login(None).await.unwrap();
    let (_, redirect_uri, state, _) = harness.oauth.authorization_request().unwrap();
    let redirect = oauth2::url::Url::parse(&redirect_uri).unwrap();
    let port = redirect.port().unwrap();

    let callback = tokio::task::spawn_blocking(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "GET /callback?code=exchange-error-code&state={state} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    });
    let (result, response) = tokio::join!(
        manager.complete_browser_login(&session.flow_id, None),
        callback
    );
    let error = result.unwrap_err();
    assert!(error.contains("无法连接 Microsoft 登录服务"));
    let response = response.unwrap();
    assert!(response.contains("登录未能完成"));
    assert!(response.contains("登录凭据交换失败"));
    assert_eq!(harness.oauth.authorization_exchanges().len(), 1);
    assert!(harness.server.requests().is_empty());
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
    assert!(!manager.cancel_device_login(&session.flow_id));

    let restarted = manager.start_browser_login(None).await.unwrap();
    assert!(manager.cancel_login(&restarted.flow_id));
}

#[tokio::test]
async fn device_login_completes_full_chain_and_persists_no_tokens_on_disk() {
    let harness = TestHarness::new(
        "login",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    assert_eq!(flow.user_code, "ABCD-EFGH");
    assert_eq!(flow.verification_uri, "https://microsoft.com/devicelogin");
    assert_eq!(flow.expires_in_seconds, 900);
    assert!(manager.open_login_page("missing-flow").is_err());
    manager.open_login_page(&flow.flow_id).unwrap();
    assert_eq!(
        harness.opener.urls(),
        vec!["https://microsoft.com/devicelogin".to_string()]
    );

    assert!(manager.start_device_login(None).await.is_err());
    let state = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap();
    assert_eq!(state.session_status, SessionStatus::Authenticated);
    assert_eq!(state.active_account_id.as_deref(), Some(ACCOUNT_A));
    assert_eq!(state.accounts.len(), 1);
    assert_eq!(state.accounts[0].name, "TestPlayer");
    assert_eq!(state.accounts[0].id, ACCOUNT_A);
    assert_eq!(
        state.accounts[0].skin_url.as_deref(),
        Some("https://textures.minecraft.net/texture/active")
    );
    assert!(harness.secret.contains(ACCOUNT_A));
    assert_eq!(
        harness.secret.get(ACCOUNT_A).unwrap().as_deref(),
        Some(REFRESH_A_1)
    );
    assert!(manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .is_err());

    let accounts_path = accounts_file(&harness.root.path);
    let accounts_text = fs::read_to_string(&accounts_path).unwrap();
    assert!(!accounts_text.contains(REFRESH_A_1));
    assert!(!accounts_text.contains(MS_ACCESS_A));
    assert!(!accounts_text.contains("test-minecraft-access-token"));
    assert!(!accounts_text.contains(DEVICE_CODE_FIXTURE));
    let stored: Value = serde_json::from_str(&accounts_text).unwrap();
    assert_eq!(stored["accounts"][0]["uuid"], ACCOUNT_A);
    assert_eq!(stored["activeAccountId"], ACCOUNT_A);

    let requests = harness.server.requests();
    let paths: Vec<&str> = requests
        .iter()
        .map(|request| request.path.as_str())
        .collect();
    assert_eq!(
        paths,
        vec![
            "/xbox",
            "/xsts",
            "/mc/login",
            "/mc/entitlements",
            "/mc/profile"
        ]
    );
    let methods: Vec<&str> = requests
        .iter()
        .map(|request| request.method.as_str())
        .collect();
    assert_eq!(methods, vec!["POST", "POST", "POST", "GET", "GET"]);
    assert!(requests[0].body.contains(&format!("d={MS_ACCESS_A}")));
    assert!(requests[2]
        .body
        .contains("XBL3.0 x=test-user-hash;test-xsts-token"));
    assert_eq!(
        requests[3].authorization.as_deref(),
        Some("Bearer test-minecraft-access-token")
    );
    assert_eq!(requests[0].contract_version.as_deref(), Some("1"));
    assert_eq!(requests[0].accept.as_deref(), Some("application/json"));
    assert_eq!(requests[1].contract_version.as_deref(), Some("1"));
    assert_eq!(requests[1].accept.as_deref(), Some("application/json"));
    assert_eq!(
        requests[4].authorization.as_deref(),
        Some("Bearer test-minecraft-access-token")
    );

    let identity = manager.launch_identity().await.unwrap();
    assert_eq!(identity.name, "TestPlayer");
    assert_eq!(identity.uuid, ACCOUNT_A);
    assert_eq!(identity.xuid, TEST_XUID);
    assert_eq!(identity.access_token, "test-minecraft-access-token");
    assert_eq!(identity.user_type, "msa");
    assert!(!format!("{identity:?}").contains("test-minecraft-access-token"));
}

#[tokio::test]
async fn launch_identity_refreshes_restored_session_and_requires_login() {
    let harness = TestHarness::new(
        "launch-identity",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [Ok(TokenSpec::new(
            "test-ms-refresh-launch",
            Some(REFRESH_A_2),
        ))],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap();

    let restarted = harness.manager();
    let identity = restarted.launch_identity().await.unwrap();
    assert_eq!(identity.name, "TestPlayer");
    assert_eq!(identity.uuid, ACCOUNT_A);
    assert_eq!(identity.xuid, TEST_XUID);
    assert_eq!(identity.access_token, "test-minecraft-access-token");
    assert_eq!(harness.oauth.refresh_calls(), 1);

    restarted.logout_account(ACCOUNT_A).await.unwrap();
    let error = restarted.launch_identity().await.unwrap_err();
    assert!(error.contains("登录"));
    assert!(!error.contains("test-minecraft-access-token"));
}

#[tokio::test]
async fn mismatched_xbox_and_xsts_user_hash_blocks_minecraft_login() {
    let harness = TestHarness::new(
        "xsts-mismatch",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    harness.server.set_xsts_user_hash("different-user-hash");

    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("用户标识不一致"));
    assert!(!error.contains(REFRESH_A_1));
    assert_eq!(
        harness
            .server
            .requests()
            .iter()
            .map(|request| request.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/xbox", "/xsts"]
    );
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
}

#[tokio::test]
async fn xsts_error_without_code_falls_back_to_http_status() {
    let harness = TestHarness::new(
        "xsts-no-code",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    harness.server.set_xsts_error_without_code(true);

    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("HTTP 401"));
    assert!(!error.contains("XErr 0"));
    assert_eq!(
        harness
            .server
            .requests()
            .iter()
            .map(|request| request.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/xbox", "/xsts"]
    );
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
}

#[tokio::test]
async fn invalid_app_registration_has_actionable_error_without_token_leak() {
    let harness = TestHarness::new(
        "invalid-app-registration",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    harness.server.set_invalid_app_registration(true);

    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("Minecraft Services 身份认证阶段失败"));
    assert!(error.contains("Minecraft 应用审核"));
    assert!(error.contains("https://aka.ms/mce-reviewappid"));
    assert!(!error.contains("server-error-message-should-not-leak"));
    assert!(!error.contains(REFRESH_A_1));
    assert!(!error.contains(MS_ACCESS_A));
    assert_eq!(harness.server.requests().len(), 3);
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(manager.account_state().unwrap().accounts.is_empty());
}

#[tokio::test]
async fn minecraft_login_without_expiry_does_not_persist_credentials() {
    let harness = TestHarness::new(
        "missing-minecraft-expiry",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    harness.server.set_minecraft_login_missing_expiry(true);

    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("缺少有效期"));
    assert!(!error.contains(REFRESH_A_1));
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
    assert_eq!(
        harness
            .server
            .requests()
            .iter()
            .map(|request| request.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/xbox", "/xsts", "/mc/login"]
    );
}

#[tokio::test]
async fn malformed_minecraft_profile_does_not_persist_credentials() {
    let harness = TestHarness::new(
        "malformed-profile",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    harness.server.set_profile("not-a-minecraft-uuid", "Player");

    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("UUID 格式异常"));
    assert!(!error.contains(REFRESH_A_1));
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
}

#[tokio::test]
async fn restored_session_refreshes_round_robin_and_rotates_refresh_token() {
    let harness = TestHarness::new(
        "restore",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [
            Ok(TokenSpec::new("test-ms-refresh-1", Some(REFRESH_A_2))),
            Ok(TokenSpec::new("test-ms-refresh-2", Some(REFRESH_A_3))),
        ],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap();

    let restarted = harness.manager();
    let before_restore = restarted.account_state().unwrap();
    assert_eq!(before_restore.session_status, SessionStatus::Restoring);
    assert_eq!(before_restore.accounts.len(), 1);

    let restored = restarted.restore_session(false).await.unwrap();
    assert_eq!(restored.session_status, SessionStatus::Authenticated);
    assert_eq!(
        harness.secret.get(ACCOUNT_A).unwrap().as_deref(),
        Some(REFRESH_A_2)
    );
    assert_eq!(harness.oauth.refresh_calls(), 1);
    assert_eq!(
        harness.oauth.refresh_inputs(),
        vec![REFRESH_A_1.to_string()]
    );

    let cached = restarted.restore_session(false).await.unwrap();
    assert_eq!(cached.session_status, SessionStatus::Authenticated);
    assert_eq!(harness.oauth.refresh_calls(), 1);

    let forced = restarted.restore_session(true).await.unwrap();
    assert_eq!(forced.session_status, SessionStatus::Authenticated);
    assert_eq!(harness.oauth.refresh_calls(), 2);
    assert_eq!(
        harness.oauth.refresh_inputs(),
        vec![REFRESH_A_1.to_string(), REFRESH_A_2.to_string()]
    );
    assert_eq!(
        harness.secret.get(ACCOUNT_A).unwrap().as_deref(),
        Some(REFRESH_A_3)
    );
}

#[tokio::test]
async fn rotated_refresh_token_survives_a_later_service_failure() {
    let harness = TestHarness::new(
        "restore-rotate-then-fail",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [
            Ok(TokenSpec::new("test-ms-refresh-rotated", Some(REFRESH_A_2))),
            Ok(TokenSpec::new(
                "test-ms-refresh-recovered",
                Some(REFRESH_A_3),
            )),
        ],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap();

    harness.server.set_xsts_error(Some(2148916233));
    let restarted = harness.manager();
    let failed = restarted.restore_session(false).await.unwrap();
    assert_eq!(failed.session_status, SessionStatus::Error);
    assert_eq!(failed.accounts.len(), 1);
    assert_eq!(failed.active_account_id.as_deref(), Some(ACCOUNT_A));
    assert_eq!(
        harness.secret.get(ACCOUNT_A).unwrap().as_deref(),
        Some(REFRESH_A_2)
    );

    harness.server.set_xsts_error(None);
    let recovered = restarted.restore_session(true).await.unwrap();
    assert_eq!(recovered.session_status, SessionStatus::Authenticated);
    assert_eq!(
        harness.oauth.refresh_inputs(),
        vec![REFRESH_A_1.to_string(), REFRESH_A_2.to_string()]
    );
    assert_eq!(
        harness.secret.get(ACCOUNT_A).unwrap().as_deref(),
        Some(REFRESH_A_3)
    );
}

#[tokio::test]
async fn logout_waits_for_inflight_refresh_and_removes_rotated_credential() {
    let harness = TestHarness::new(
        "refresh-logout-race",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [Ok(TokenSpec::new(
            "test-ms-refresh-racing",
            Some(REFRESH_A_2),
        ))],
    );
    let manager = Arc::new(harness.manager());
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap();

    let restarted = Arc::new(harness.manager());
    harness.oauth.set_refresh_delay_ms(250);
    let restore_manager = restarted.clone();
    let restore_task = tokio::spawn(async move { restore_manager.restore_session(true).await });
    for _ in 0..100 {
        if harness.oauth.refresh_calls() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(harness.oauth.refresh_calls(), 1);

    let logout_manager = restarted.clone();
    let mut logout_task =
        tokio::spawn(async move { logout_manager.logout_account(ACCOUNT_A).await });
    let early = tokio::time::timeout(Duration::from_millis(60), &mut logout_task).await;
    assert!(early.is_err(), "退出账号必须等待正在进行的刷新完成");

    let restored = restore_task.await.unwrap().unwrap();
    assert_eq!(restored.session_status, SessionStatus::Authenticated);

    let logged_out = logout_task.await.unwrap().unwrap();
    assert_eq!(logged_out.session_status, SessionStatus::SignedOut);
    assert!(logged_out.accounts.is_empty());
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(restarted.account_state().unwrap().accounts.is_empty());
}

#[tokio::test]
async fn refresh_failures_set_expected_statuses_without_losing_account() {
    let harness = TestHarness::new(
        "restore-failures",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [
            Err(oauth_error(
                OAuthErrorKind::NeedsReauth,
                "Microsoft 登录凭据已过期或失效，请重新登录",
            )),
            Err(oauth_error(
                OAuthErrorKind::Network,
                "无法连接 Microsoft 登录服务，请检查网络后重试",
            )),
        ],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap();

    let restarted = harness.manager();
    let needs_reauth = restarted.restore_session(false).await.unwrap();
    assert_eq!(needs_reauth.session_status, SessionStatus::NeedsReauth);
    assert_eq!(needs_reauth.accounts.len(), 1);
    assert_eq!(needs_reauth.active_account_id.as_deref(), Some(ACCOUNT_A));
    assert!(needs_reauth
        .last_error
        .as_deref()
        .unwrap_or_default()
        .contains("重新登录"));

    let network_error = restarted.restore_session(true).await.unwrap();
    assert_eq!(network_error.session_status, SessionStatus::Error);
    assert_eq!(network_error.accounts.len(), 1);
    assert!(network_error
        .last_error
        .as_deref()
        .unwrap_or_default()
        .contains("网络"));
}

#[tokio::test]
async fn refresh_profile_mismatch_removes_credential_and_requires_reauth() {
    let harness = TestHarness::new(
        "refresh-profile-mismatch",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [Ok(TokenSpec::new(
            "test-ms-refresh-mismatch",
            Some(REFRESH_A_2),
        ))],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap();

    harness.server.set_profile(ACCOUNT_B, "OtherPlayer");
    let restarted = harness.manager();
    let state = restarted.restore_session(true).await.unwrap();
    assert_eq!(state.session_status, SessionStatus::NeedsReauth);
    assert_eq!(state.active_account_id.as_deref(), Some(ACCOUNT_A));
    assert_eq!(state.accounts.len(), 1);
    assert!(state
        .last_error
        .as_deref()
        .unwrap_or_default()
        .contains("不一致"));
    assert!(!harness.secret.contains(ACCOUNT_A));
}

#[tokio::test]
async fn missing_saved_credential_marks_existing_account_needs_reauth() {
    let harness = TestHarness::new(
        "missing-saved-credential",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap();
    harness.secret.delete(ACCOUNT_A).unwrap();

    let restarted = harness.manager();
    let state = restarted.restore_session(false).await.unwrap();
    assert_eq!(state.session_status, SessionStatus::NeedsReauth);
    assert_eq!(state.accounts.len(), 1);
    assert!(state
        .last_error
        .as_deref()
        .unwrap_or_default()
        .contains("重新登录"));
}

#[tokio::test]
async fn switches_accounts_preserves_active_on_failure_and_logs_out_securely() {
    let harness = TestHarness::new(
        "switch",
        ACCOUNT_A,
        [
            PollMode::Immediate(TokenSpec::new(MS_ACCESS_A, Some(REFRESH_A_1))),
            PollMode::Immediate(TokenSpec::new("test-ms-access-b", Some(REFRESH_B_1))),
        ],
        [
            Err(oauth_error(
                OAuthErrorKind::NeedsReauth,
                "目标账号凭据已失效，请重新登录",
            )),
            Ok(TokenSpec::new("test-ms-refresh-a", Some(REFRESH_A_2))),
            Ok(TokenSpec::new(
                "test-ms-refresh-b",
                Some("test-refresh-b-2"),
            )),
        ],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);

    let first = manager.start_device_login(None).await.unwrap();
    manager
        .complete_device_login(&first.flow_id, None)
        .await
        .unwrap();
    harness.server.set_profile(ACCOUNT_B, "SecondPlayer");
    let second = manager.start_device_login(None).await.unwrap();
    let both = manager
        .complete_device_login(&second.flow_id, None)
        .await
        .unwrap();
    assert_eq!(both.accounts.len(), 2);
    assert_eq!(both.active_account_id.as_deref(), Some(ACCOUNT_B));
    assert_eq!(
        both.accounts
            .iter()
            .find(|account| account.id == ACCOUNT_A)
            .unwrap()
            .name,
        "TestPlayer"
    );
    assert!(harness.secret.contains(ACCOUNT_A));
    assert!(harness.secret.contains(ACCOUNT_B));

    harness.server.set_profile(ACCOUNT_A, "TestPlayer");
    assert!(manager.switch_account(ACCOUNT_A).await.is_err());
    let preserved = manager.account_state().unwrap();
    assert_eq!(preserved.session_status, SessionStatus::Authenticated);
    assert_eq!(preserved.active_account_id.as_deref(), Some(ACCOUNT_B));

    let switched = manager.switch_account(ACCOUNT_A).await.unwrap();
    assert_eq!(switched.session_status, SessionStatus::Authenticated);
    assert_eq!(switched.active_account_id.as_deref(), Some(ACCOUNT_A));
    assert_eq!(
        harness.secret.get(ACCOUNT_A).unwrap().as_deref(),
        Some(REFRESH_A_2)
    );

    let logged_out = manager.logout_account(ACCOUNT_A).await.unwrap();
    assert_eq!(logged_out.session_status, SessionStatus::SignedOut);
    assert_eq!(logged_out.accounts.len(), 1);
    assert_eq!(logged_out.accounts[0].id, ACCOUNT_B);
    assert_eq!(logged_out.active_account_id, None);
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(harness.secret.contains(ACCOUNT_B));
    assert!(!fs::read_to_string(accounts_file(&harness.root.path))
        .unwrap()
        .contains(REFRESH_A_2));

    harness.server.set_profile(ACCOUNT_B, "SecondPlayer");
    let switched_b = manager.switch_account(ACCOUNT_B).await.unwrap();
    assert_eq!(switched_b.active_account_id.as_deref(), Some(ACCOUNT_B));
    let empty = manager.logout_account(ACCOUNT_B).await.unwrap();
    assert!(empty.accounts.is_empty());
    assert_eq!(empty.session_status, SessionStatus::SignedOut);
    assert!(!harness.secret.contains(ACCOUNT_B));
}

#[tokio::test]
async fn xsts_entitlement_and_profile_failures_do_not_create_fake_accounts() {
    let harness = TestHarness::new(
        "service-failures",
        ACCOUNT_A,
        [
            PollMode::Immediate(TokenSpec::new("test-ms-access-x", Some("test-refresh-x"))),
            PollMode::Immediate(TokenSpec::new("test-ms-access-e", Some("test-refresh-e"))),
            PollMode::Immediate(TokenSpec::new("test-ms-access-p", Some("test-refresh-p"))),
        ],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);

    harness.server.set_xsts_error(Some(2148916233));
    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("尚未创建 Xbox 档案"));
    assert!(!error.contains("test-refresh-x"));
    assert!(!error.contains("test-ms-access-x"));
    assert!(manager.account_state().unwrap().accounts.is_empty());
    assert!(!harness.secret.contains(ACCOUNT_A));

    harness.server.set_xsts_error(None);
    harness.server.set_empty_entitlements(true);
    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("未拥有 Minecraft: Java Edition"));
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(manager.account_state().unwrap().accounts.is_empty());

    harness.server.set_empty_entitlements(false);
    harness.server.set_profile_404(true);
    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("尚未创建 Minecraft: Java Edition 档案"));
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
}

#[tokio::test]
async fn unknown_entitlements_do_not_prove_minecraft_ownership() {
    let harness = TestHarness::new(
        "unknown-entitlement",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(
            MS_ACCESS_A,
            Some(REFRESH_A_1),
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    harness.server.set_unknown_entitlements(true);

    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("未拥有 Minecraft: Java Edition"));
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
    assert_eq!(
        harness
            .server
            .requests()
            .iter()
            .map(|request| request.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/xbox", "/xsts", "/mc/login", "/mc/entitlements"]
    );
}

#[tokio::test]
async fn missing_refresh_token_is_rejected_before_persisting_credentials() {
    let harness = TestHarness::new(
        "missing-refresh",
        ACCOUNT_A,
        [PollMode::Immediate(TokenSpec::new(MS_ACCESS_A, None))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("Refresh Token"));
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
    assert_eq!(
        manager.account_state().unwrap().session_status,
        SessionStatus::SignedOut
    );
}

#[tokio::test]
async fn missing_client_id_blocks_login_before_any_network_call() {
    let harness = TestHarness::new("missing-client-id", ACCOUNT_A, [], []);
    let manager = harness.manager();
    let error = manager.start_device_login(None).await.unwrap_err();
    assert!(error.contains("Client ID"));
    assert!(error.contains("LUMEN_MICROSOFT_CLIENT_ID"));
    let browser_error = manager.start_browser_login(None).await.unwrap_err();
    assert!(browser_error.contains("Client ID"));
    assert_eq!(harness.oauth.device_requests(), 0);
    assert!(harness.oauth.authorization_request().is_none());
    assert!(harness.server.requests().is_empty());
    assert!(!harness.secret.contains(ACCOUNT_A));

    assert!(manager.set_client_id("not-a-real-guid").is_err());
    assert!(manager.start_device_login(None).await.is_err());
    assert!(manager.start_browser_login(None).await.is_err());
    assert_eq!(harness.oauth.device_requests(), 0);
    assert!(harness.oauth.authorization_request().is_none());
}

#[tokio::test]
async fn oauth_poll_error_is_reported_and_flow_is_cleared() {
    let harness = TestHarness::new(
        "poll-error",
        ACCOUNT_A,
        [PollMode::Error(oauth_error(
            OAuthErrorKind::Other,
            "一次性登录代码已过期，请重新开始登录",
        ))],
        [],
    );
    let manager = harness.manager();
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    let error = manager
        .complete_device_login(&flow.flow_id, None)
        .await
        .unwrap_err();
    assert!(error.contains("过期"));
    assert!(!manager.cancel_device_login(&flow.flow_id));
    assert!(harness.server.requests().is_empty());
    assert!(!harness.secret.contains(ACCOUNT_A));
}

#[tokio::test]
async fn device_code_cancel_aborts_flow_without_tokens_or_record() {
    let harness = TestHarness::new("cancel", ACCOUNT_A, [PollMode::WaitForCancel], []);
    let manager = Arc::new(harness.manager());
    harness.configure_client(&manager);
    let flow = manager.start_device_login(None).await.unwrap();
    let flow_id = flow.flow_id.clone();
    let completing_manager = manager.clone();
    let completion = tokio::spawn(async move {
        completing_manager
            .complete_device_login(&flow_id, None)
            .await
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(manager.cancel_device_login(&flow.flow_id));
    let error = completion.await.unwrap().unwrap_err();
    assert!(error.contains("登录已取消"));
    assert!(!manager.cancel_device_login(&flow.flow_id));
    assert!(!harness.secret.contains(ACCOUNT_A));
    assert!(!accounts_file(&harness.root.path).exists());
    assert_eq!(
        manager.account_state().unwrap().session_status,
        SessionStatus::SignedOut
    );
}

#[test]
fn corrupt_account_store_is_reported_without_leaking_content() {
    let root = TempRoot::new("corrupt");
    fs::create_dir_all(root.path.join("accounts")).unwrap();
    fs::write(
        accounts_file(&root.path),
        r#"{"schemaVersion":1,"activeAccountId":null,"accounts":[{"id":"secret-token-value","uuid":"secret-token-value","name":"Broken","skinUrl":null,"capeUrl":null,"addedAt":1,"lastAuthenticatedAt":1,"lastProfileAt":1}],"refreshToken":"should-not-echo"}"#,
    )
    .unwrap();
    let error = load_accounts(&root.path).unwrap_err();
    assert!(error.contains("无效的 Minecraft UUID"));
    assert!(!error.contains("should-not-echo"));
    assert!(!error.contains("secret-token-value"));
}

#[cfg(target_os = "windows")]
#[test]
fn windows_credential_manager_roundtrip_uses_system_store() {
    let service = format!("com.lumen.launcher.microsoft.test.{}", std::process::id());
    let store = KeyringSecretStore::with_service(service);
    let account_id = "abcdefabcdefabcdefabcdefabcdefab";
    let secret = "roundtrip-verification-only";
    let _ = store.delete(account_id);
    assert_eq!(store.get(account_id).unwrap(), None);
    store.set(account_id, secret).unwrap();
    assert_eq!(store.get(account_id).unwrap().as_deref(), Some(secret));
    store.delete(account_id).unwrap();
    assert_eq!(store.get(account_id).unwrap(), None);
}
