mod loopback;
pub mod oauth;
pub mod services;
pub mod store;
#[cfg(test)]
mod tests;

use crate::accounts::oauth::{OAuth2Transport, OAuthErrorKind, OAuthTokenSet, OAuthTransport};
use crate::accounts::services::{build_http_client, AuthServices, ServiceEndpoints};
use crate::accounts::store::{
    is_valid_account_id, load_accounts, normalize_guid, save_accounts, save_file_client_id,
    AccountMetadata, KeyringSecretStore, SecretStore,
};
use oauth2::StandardDeviceAuthorizationResponse;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tokio::time::Instant as TokioInstant;

pub const AUTH_PROGRESS_EVENT: &str = "microsoft-auth-progress";
const CLIENT_ID_ENV: &str = "LUMEN_MICROSOFT_CLIENT_ID";
const SESSION_REFRESH_MARGIN_MS: u64 = 5 * 60 * 1000;
const BROWSER_LOGIN_TIMEOUT_SECONDS: u64 = 600;

static NEXT_FLOW_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    SignedOut,
    Restoring,
    Authenticated,
    NeedsReauth,
    Error,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OAuthConfigSource {
    Environment,
    Build,
    File,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OAuthConfigState {
    pub client_id: String,
    pub configured: bool,
    pub source: OAuthConfigSource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountState {
    pub accounts: Vec<AccountMetadata>,
    pub active_account_id: Option<String>,
    pub session_status: SessionStatus,
    pub last_error: Option<String>,
    pub oauth_config: OAuthConfigState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLoginSession {
    pub flow_id: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in_seconds: u64,
    pub interval_seconds: u64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserLoginSession {
    pub flow_id: String,
    pub authorization_url: String,
    pub expires_in_seconds: u64,
    pub message: String,
    pub browser_opened: bool,
    pub browser_open_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthProgressEvent {
    pub flow_id: String,
    pub stage: String,
    pub message: String,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct LaunchIdentity {
    pub account_id: String,
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub xuid: String,
    pub user_type: String,
}

impl std::fmt::Debug for LaunchIdentity {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LaunchIdentity")
            .field("account_id", &self.account_id)
            .field("name", &self.name)
            .field("uuid", &self.uuid)
            .field("access_token", &"<redacted>")
            .field("xuid", &self.xuid)
            .field("user_type", &self.user_type)
            .finish()
    }
}

struct ActiveSession {
    account_id: String,
    minecraft_access_token: String,
    xuid: String,
    expires_at: u64,
}

struct FlowEntry {
    client_id: String,
    cancel: Arc<AtomicBool>,
    kind: FlowKind,
}

enum FlowKind {
    Device(StandardDeviceAuthorizationResponse),
    Browser(Arc<BrowserFlowData>),
}

struct BrowserFlowData {
    authorization_url: String,
    redirect_uri: String,
    csrf_state: String,
    pkce_verifier: String,
    listener: Arc<loopback::LoopbackListener>,
    expires_at: TokioInstant,
}

struct RuntimeState {
    session: Option<ActiveSession>,
    flows: HashMap<String, FlowEntry>,
    active_flow: Option<String>,
    completing_flow: Option<String>,
    last_status: Option<SessionStatus>,
    last_error: Option<String>,
}

impl RuntimeState {
    fn new() -> Self {
        Self {
            session: None,
            flows: HashMap::new(),
            active_flow: None,
            completing_flow: None,
            last_status: None,
            last_error: None,
        }
    }
}

pub trait LoginPageOpener: Send + Sync {
    fn open(&self, url: &str) -> Result<(), String>;
}

pub struct SystemLoginPageOpener;

impl LoginPageOpener for SystemLoginPageOpener {
    fn open(&self, url: &str) -> Result<(), String> {
        open::that_detached(url)
            .map_err(|_| "无法自动打开默认浏览器，请手动复制并访问验证地址".to_string())
    }
}

pub struct AccountManager {
    data_root: PathBuf,
    env_client_id: Option<String>,
    build_client_id: Option<String>,
    services: AuthServices,
    oauth: Arc<dyn OAuthTransport>,
    secret_store: Arc<dyn SecretStore>,
    opener: Arc<dyn LoginPageOpener>,
    runtime: Mutex<RuntimeState>,
    operation_lock: tokio::sync::Mutex<()>,
}

struct ProgressContext<'a> {
    app: Option<&'a AppHandle>,
    flow_id: &'a str,
    cancel: Option<&'a AtomicBool>,
}

impl ProgressContext<'_> {
    fn silent() -> ProgressContext<'static> {
        ProgressContext {
            app: None,
            flow_id: "",
            cancel: None,
        }
    }
}

struct IdentityResult {
    profile: services::MinecraftProfile,
    minecraft_access_token: String,
    xuid: String,
    minecraft_expires_in_seconds: u64,
}

struct RefreshedAccount {
    metadata: AccountMetadata,
    session: ActiveSession,
}

struct RefreshFailure {
    needs_reauth: bool,
    message: String,
}

impl AccountManager {
    pub fn new(data_root: PathBuf) -> Result<Self, String> {
        let http = build_http_client()?;
        let services = AuthServices::new(http.clone(), ServiceEndpoints::default());
        let oauth = OAuth2Transport::new(http);
        let env_client_id = std::env::var(CLIENT_ID_ENV).ok();
        Ok(Self {
            data_root,
            env_client_id,
            build_client_id: option_env!("LUMEN_MICROSOFT_CLIENT_ID").map(str::to_string),
            services,
            oauth: Arc::new(oauth),
            secret_store: Arc::new(KeyringSecretStore::new()),
            opener: Arc::new(SystemLoginPageOpener),
            runtime: Mutex::new(RuntimeState::new()),
            operation_lock: tokio::sync::Mutex::new(()),
        })
    }

    #[cfg(test)]
    pub fn new_with_dependencies(
        data_root: PathBuf,
        services: AuthServices,
        oauth: Arc<dyn OAuthTransport>,
        secret_store: Arc<dyn SecretStore>,
        opener: Arc<dyn LoginPageOpener>,
    ) -> Self {
        Self {
            data_root,
            env_client_id: None,
            build_client_id: None,
            services,
            oauth,
            secret_store,
            opener,
            runtime: Mutex::new(RuntimeState::new()),
            operation_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub fn account_state(&self) -> Result<AccountState, String> {
        self.build_state()
    }

    pub fn oauth_config(&self) -> Result<OAuthConfigState, String> {
        resolve_oauth_config(
            &self.data_root,
            self.env_client_id.as_deref(),
            self.build_client_id.as_deref(),
        )
    }

    pub fn set_client_id(&self, client_id: &str) -> Result<OAuthConfigState, String> {
        save_file_client_id(&self.data_root, client_id)?;
        self.oauth_config()
    }

    pub async fn start_device_login(
        &self,
        app: Option<&AppHandle>,
    ) -> Result<DeviceLoginSession, String> {
        let config = self.oauth_config()?;
        let client_id = configured_client_id(&config)?;
        let flow_id = new_flow_id()?;
        {
            let mut runtime = self.lock_runtime()?;
            if runtime.active_flow.is_some() || runtime.completing_flow.is_some() {
                return Err("已有 Microsoft 登录流程正在进行，请先完成或取消当前登录".to_string());
            }
            runtime.active_flow = Some(flow_id.clone());
        }

        let details = match self.oauth.request_device_code(&client_id).await {
            Ok(details) => details,
            Err(error) => {
                self.clear_flow(&flow_id);
                let message = error.message;
                self.emit_progress(
                    app,
                    AuthProgressEvent {
                        flow_id,
                        stage: "failed".to_string(),
                        message: "请求 Microsoft 登录代码失败".to_string(),
                        error: Some(message.clone()),
                    },
                );
                return Err(message);
            }
        };

        let verification_uri = details.verification_uri().to_string();
        if let Err(message) = validate_verification_uri(&verification_uri) {
            self.clear_flow(&flow_id);
            return Err(message);
        }
        let user_code = details.user_code().secret().to_string();
        let expires_in_seconds = details.expires_in().as_secs();
        let interval_seconds = details.interval().as_secs().max(1);
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut runtime = self.lock_runtime()?;
            if runtime.active_flow.as_deref() != Some(flow_id.as_str()) {
                return Err("Microsoft 登录流程已取消".to_string());
            }
            runtime.flows.insert(
                flow_id.clone(),
                FlowEntry {
                    client_id,
                    cancel,
                    kind: FlowKind::Device(details),
                },
            );
        }
        self.emit_progress(
            app,
            AuthProgressEvent {
                flow_id: flow_id.clone(),
                stage: "waiting_for_user".to_string(),
                message: "等待在 Microsoft 官方页面输入一次性代码并完成登录".to_string(),
                error: None,
            },
        );
        Ok(DeviceLoginSession {
            flow_id,
            user_code,
            verification_uri,
            expires_in_seconds,
            interval_seconds,
            message: "请在浏览器中打开验证页面并输入下方代码，完成后此窗口会自动继续".to_string(),
        })
    }

    pub async fn start_browser_login(
        &self,
        app: Option<&AppHandle>,
    ) -> Result<BrowserLoginSession, String> {
        let config = self.oauth_config()?;
        let client_id = configured_client_id(&config)?;
        let flow_id = new_flow_id()?;
        {
            let mut runtime = self.lock_runtime()?;
            if runtime.active_flow.is_some() || runtime.completing_flow.is_some() {
                return Err("已有 Microsoft 登录流程正在进行，请先完成或取消当前登录".to_string());
            }
            runtime.active_flow = Some(flow_id.clone());
        }

        let prepared = async {
            let (listener, redirect_uri) = loopback::bind_loopback().await?;
            let request = self
                .oauth
                .create_authorization_request(&client_id, &redirect_uri)
                .map_err(|error| error.message)?;
            validate_verification_uri(&request.authorization_url)?;
            Ok::<_, String>((listener, request))
        }
        .await;
        let (listener, request) = match prepared {
            Ok(prepared) => prepared,
            Err(message) => {
                self.clear_flow(&flow_id);
                self.emit_progress(
                    app,
                    AuthProgressEvent {
                        flow_id,
                        stage: "failed".to_string(),
                        message: "无法发起 Microsoft 网页登录".to_string(),
                        error: Some(message.clone()),
                    },
                );
                return Err(message);
            }
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let expires_at = TokioInstant::now()
            .checked_add(Duration::from_secs(BROWSER_LOGIN_TIMEOUT_SECONDS))
            .ok_or_else(|| "无法计算 Microsoft 登录有效期".to_string())?;
        {
            let mut runtime = self.lock_runtime()?;
            if runtime.active_flow.as_deref() != Some(flow_id.as_str()) {
                return Err("Microsoft 登录流程已取消".to_string());
            }
            runtime.flows.insert(
                flow_id.clone(),
                FlowEntry {
                    client_id,
                    cancel,
                    kind: FlowKind::Browser(Arc::new(BrowserFlowData {
                        authorization_url: request.authorization_url.clone(),
                        redirect_uri: request.redirect_uri,
                        csrf_state: request.csrf_state,
                        pkce_verifier: request.pkce_verifier,
                        listener,
                        expires_at,
                    })),
                },
            );
        }

        let (browser_opened, browser_open_error) =
            match self.opener.open(&request.authorization_url) {
                Ok(()) => (true, None),
                Err(message) => (false, Some(message)),
            };
        let message = if browser_opened {
            "已在系统浏览器中打开 Microsoft 登录页，完成授权后将自动返回 LUMEN"
        } else {
            "未能自动打开系统浏览器，请点击“重新打开浏览器”后继续完成登录"
        };
        self.emit_progress(
            app,
            AuthProgressEvent {
                flow_id: flow_id.clone(),
                stage: "waiting_for_user".to_string(),
                message: message.to_string(),
                error: None,
            },
        );
        Ok(BrowserLoginSession {
            flow_id,
            authorization_url: request.authorization_url,
            expires_in_seconds: BROWSER_LOGIN_TIMEOUT_SECONDS,
            message: message.to_string(),
            browser_opened,
            browser_open_error,
        })
    }

    pub async fn complete_device_login(
        &self,
        flow_id: &str,
        app: Option<&AppHandle>,
    ) -> Result<AccountState, String> {
        let _operation = self.operation_lock.lock().await;
        let (client_id, details, cancel) = {
            let mut runtime = self.lock_runtime()?;
            if runtime.active_flow.as_deref() != Some(flow_id) {
                return Err("Microsoft 登录流程不存在或已经结束".to_string());
            }
            if runtime.completing_flow.is_some() {
                return Err("已有 Microsoft 登录流程正在验证".to_string());
            }
            let prepared = {
                let entry = runtime
                    .flows
                    .get(flow_id)
                    .ok_or_else(|| "Microsoft 登录流程尚未准备完成，请稍后重试".to_string())?;
                let details = match &entry.kind {
                    FlowKind::Device(details) => details.clone(),
                    FlowKind::Browser(_) => return Err("当前登录流程不是设备代码模式".to_string()),
                };
                (entry.client_id.clone(), details, entry.cancel.clone())
            };
            runtime.completing_flow = Some(flow_id.to_string());
            prepared
        };

        let outcome = self
            .finish_device_login(flow_id, &client_id, details, cancel, app)
            .await;
        self.clear_flow(flow_id);
        self.finish_flow(flow_id, app, outcome)
    }

    pub async fn complete_browser_login(
        &self,
        flow_id: &str,
        app: Option<&AppHandle>,
    ) -> Result<AccountState, String> {
        let _operation = self.operation_lock.lock().await;
        let (client_id, data, cancel) = {
            let mut runtime = self.lock_runtime()?;
            if runtime.active_flow.as_deref() != Some(flow_id) {
                return Err("Microsoft 登录流程不存在或已经结束".to_string());
            }
            if runtime.completing_flow.is_some() {
                return Err("已有 Microsoft 登录流程正在验证".to_string());
            }
            let prepared = {
                let entry = runtime
                    .flows
                    .get(flow_id)
                    .ok_or_else(|| "Microsoft 登录流程尚未准备完成，请稍后重试".to_string())?;
                let data = match &entry.kind {
                    FlowKind::Browser(data) => data.clone(),
                    FlowKind::Device(_) => return Err("当前登录流程不是网页授权模式".to_string()),
                };
                (entry.client_id.clone(), data, entry.cancel.clone())
            };
            runtime.completing_flow = Some(flow_id.to_string());
            prepared
        };

        let outcome = self
            .finish_browser_login(flow_id, &client_id, data, cancel, app)
            .await;
        self.clear_flow(flow_id);
        self.finish_flow(flow_id, app, outcome)
    }

    fn finish_flow(
        &self,
        flow_id: &str,
        app: Option<&AppHandle>,
        outcome: Result<AccountState, (String, bool)>,
    ) -> Result<AccountState, String> {
        match outcome {
            Ok(state) => {
                if let Some(main_window) = app.and_then(|app| app.get_webview_window("main")) {
                    let _ = main_window.unminimize();
                    let _ = main_window.show();
                    let _ = main_window.set_focus();
                }
                self.emit_progress(
                    app,
                    AuthProgressEvent {
                        flow_id: flow_id.to_string(),
                        stage: "completed".to_string(),
                        message: "Microsoft 账号登录成功".to_string(),
                        error: None,
                    },
                );
                Ok(state)
            }
            Err((message, cancelled)) => {
                self.emit_progress(
                    app,
                    AuthProgressEvent {
                        flow_id: flow_id.to_string(),
                        stage: if cancelled { "cancelled" } else { "failed" }.to_string(),
                        message: if cancelled {
                            "登录已取消".to_string()
                        } else {
                            "Microsoft 账号登录失败".to_string()
                        },
                        error: if cancelled {
                            None
                        } else {
                            Some(message.clone())
                        },
                    },
                );
                Err(message)
            }
        }
    }

    async fn finish_device_login(
        &self,
        flow_id: &str,
        client_id: &str,
        details: StandardDeviceAuthorizationResponse,
        cancel: Arc<AtomicBool>,
        app: Option<&AppHandle>,
    ) -> Result<AccountState, (String, bool)> {
        let context = ProgressContext {
            app,
            flow_id,
            cancel: Some(cancel.as_ref()),
        };
        self.emit_progress(
            app,
            AuthProgressEvent {
                flow_id: flow_id.to_string(),
                stage: "waiting_for_user".to_string(),
                message: "正在等待 Microsoft 完成登录确认".to_string(),
                error: None,
            },
        );
        let token = match self
            .oauth
            .poll_device_token(client_id, details, cancel.clone())
            .await
        {
            Ok(token) => token,
            Err(error) => return Err((error.message, error.kind == OAuthErrorKind::Cancelled)),
        };
        ensure_not_cancelled(&context)?;
        self.finish_oauth_login(token, &context).await
    }

    async fn finish_browser_login(
        &self,
        flow_id: &str,
        client_id: &str,
        data: Arc<BrowserFlowData>,
        cancel: Arc<AtomicBool>,
        app: Option<&AppHandle>,
    ) -> Result<AccountState, (String, bool)> {
        let context = ProgressContext {
            app,
            flow_id,
            cancel: Some(cancel.as_ref()),
        };
        self.emit_progress(
            app,
            AuthProgressEvent {
                flow_id: flow_id.to_string(),
                stage: "waiting_for_user".to_string(),
                message: "正在等待 Microsoft 官方登录页返回授权结果".to_string(),
                error: None,
            },
        );
        let grant = match loopback::wait_for_callback(
            data.listener.clone(),
            &data.csrf_state,
            cancel.as_ref(),
            data.expires_at,
        )
        .await
        {
            Ok(grant) => grant,
            Err(error) => return Err((error.message, error.kind == OAuthErrorKind::Cancelled)),
        };
        if let Err(error) = ensure_not_cancelled(&context) {
            grant
                .respond(false, "Microsoft 登录已取消，请返回 LUMEN")
                .await;
            return Err(error);
        }
        if let Err(error) = check_stage(
            &context,
            "exchanging_token",
            "已收到 Microsoft 授权结果，正在交换登录凭据",
        ) {
            grant
                .respond(false, "Microsoft 登录已取消，请返回 LUMEN")
                .await;
            return Err(error);
        }
        let token = match self
            .oauth
            .exchange_authorization_code(
                client_id,
                &data.redirect_uri,
                grant.code(),
                &data.pkce_verifier,
            )
            .await
        {
            Ok(token) => token,
            Err(error) => {
                grant
                    .respond(false, "Microsoft 登录凭据交换失败，请返回 LUMEN 查看原因")
                    .await;
                return Err((error.message, error.kind == OAuthErrorKind::Cancelled));
            }
        };
        if let Err(error) = ensure_not_cancelled(&context) {
            grant
                .respond(false, "Microsoft 登录已取消，请返回 LUMEN")
                .await;
            return Err(error);
        }
        let outcome = self.finish_oauth_login(token, &context).await;
        match &outcome {
            Ok(_) => {
                grant
                    .respond(true, "Microsoft 账号已授权，可以关闭此页面并返回 LUMEN")
                    .await;
            }
            Err((_, true)) => {
                grant
                    .respond(false, "Microsoft 登录已取消，请返回 LUMEN")
                    .await;
            }
            Err(_) => {
                grant
                    .respond(false, "Microsoft 登录未能完成，请返回 LUMEN 查看原因")
                    .await;
            }
        }
        outcome
    }

    async fn finish_oauth_login(
        &self,
        token: OAuthTokenSet,
        context: &ProgressContext<'_>,
    ) -> Result<AccountState, (String, bool)> {
        if token.access_token.trim().is_empty() {
            return Err((
                "Microsoft 登录响应缺少 Access Token，请重新登录".to_string(),
                false,
            ));
        }
        let refresh_token = token.refresh_token.ok_or_else(|| {
            (
                "Microsoft 登录响应未返回 Refresh Token，请确认应用已启用公共客户端流并允许 offline_access"
                    .to_string(),
                false,
            )
        })?;
        let identity = self
            .identity_from_microsoft_token(&token.access_token, context)
            .await?;
        ensure_not_cancelled(&context)?;
        self.emit_progress(
            context.app,
            AuthProgressEvent {
                flow_id: context.flow_id.to_string(),
                stage: "saving".to_string(),
                message: "正在将 Refresh Token 保存到 Windows 凭据管理器".to_string(),
                error: None,
            },
        );
        let now = now_millis().map_err(|message| (message, false))?;
        let expires_at = now.saturating_add(
            token
                .expires_in_seconds
                .min(identity.minecraft_expires_in_seconds)
                .saturating_mul(1000),
        );
        let metadata = AccountMetadata {
            id: identity.profile.id.clone(),
            uuid: identity.profile.id.clone(),
            name: identity.profile.name.clone(),
            skin_url: identity.profile.skin_url.clone(),
            cape_url: identity.profile.cape_url.clone(),
            added_at: now,
            last_authenticated_at: now,
            last_profile_at: now,
        };
        self.persist_login(metadata, &refresh_token)
            .map_err(|message| (message, false))?;

        {
            let mut runtime = self.lock_runtime().map_err(|message| (message, false))?;
            runtime.session = Some(ActiveSession {
                account_id: identity.profile.id.clone(),
                minecraft_access_token: identity.minecraft_access_token,
                xuid: identity.xuid,
                expires_at,
            });
            runtime.last_status = Some(SessionStatus::Authenticated);
            runtime.last_error = None;
        }
        self.build_state().map_err(|message| (message, false))
    }

    async fn identity_from_microsoft_token(
        &self,
        microsoft_access_token: &str,
        context: &ProgressContext<'_>,
    ) -> Result<IdentityResult, (String, bool)> {
        check_stage(
            context,
            "microsoft_token",
            "Microsoft 身份验证成功，正在验证 Xbox Live",
        )?;
        let xbox = self
            .services
            .authenticate_xbox(microsoft_access_token)
            .await
            .map_err(|message| (message, false))?;

        check_stage(context, "xsts", "Xbox Live 验证成功，正在获取 XSTS 授权")?;
        let xsts = self
            .services
            .authorize_xsts(&xbox.token)
            .await
            .map_err(|message| (message, false))?;
        if xbox.user_hash != xsts.user_hash {
            return Err((
                "Xbox Live 与 XSTS 返回的用户标识不一致，已停止登录，请重新尝试".to_string(),
                false,
            ));
        }
        let xuid = if xsts.xuid.is_empty() {
            xbox.xuid.clone()
        } else {
            xsts.xuid.clone()
        };

        check_stage(
            context,
            "minecraft_auth",
            "XSTS 授权成功，正在登录 Minecraft 服务",
        )?;
        let minecraft = self
            .services
            .login_minecraft(&xsts.token, &xsts.user_hash)
            .await
            .map_err(|message| (message, false))?;

        check_stage(
            context,
            "profile",
            "正在确认 Minecraft 游戏所有权并读取玩家档案",
        )?;
        self.services
            .check_entitlement(&minecraft.access_token)
            .await
            .map_err(|message| (message, false))?;
        ensure_not_cancelled(context)?;
        let profile = self
            .services
            .fetch_profile(&minecraft.access_token)
            .await
            .map_err(|message| (message, false))?;
        Ok(IdentityResult {
            profile,
            minecraft_access_token: minecraft.access_token,
            xuid,
            minecraft_expires_in_seconds: minecraft.expires_in_seconds,
        })
    }

    fn persist_login(
        &self,
        mut metadata: AccountMetadata,
        refresh_token: &str,
    ) -> Result<(), String> {
        let mut persisted = load_accounts(&self.data_root)?;
        if let Some(existing) = persisted
            .accounts
            .iter_mut()
            .find(|account| account.id == metadata.id)
        {
            metadata.added_at = existing.added_at;
            *existing = metadata.clone();
        } else {
            persisted.accounts.push(metadata.clone());
        }
        persisted.active_account_id = Some(metadata.id.clone());

        let previous_secret = self.secret_store.get(&metadata.id)?;
        self.secret_store.set(&metadata.id, refresh_token)?;
        if let Err(error) = save_accounts(&self.data_root, &persisted) {
            match previous_secret {
                Some(previous) => {
                    let _ = self.secret_store.set(&metadata.id, &previous);
                }
                None => {
                    let _ = self.secret_store.delete(&metadata.id);
                }
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn cancel_device_login(&self, flow_id: &str) -> bool {
        self.cancel_login(flow_id)
    }

    pub fn cancel_login(&self, flow_id: &str) -> bool {
        let Ok(mut runtime) = self.runtime.lock() else {
            return false;
        };
        if runtime.active_flow.as_deref() != Some(flow_id) {
            return false;
        }
        if let Some(entry) = runtime.flows.get(flow_id) {
            entry.cancel.store(true, Ordering::SeqCst);
            if runtime.completing_flow.as_deref() != Some(flow_id) {
                runtime.flows.remove(flow_id);
                runtime.active_flow = None;
            }
            return true;
        }
        false
    }

    pub fn open_login_page(&self, flow_id: &str) -> Result<(), String> {
        let verification_uri = {
            let runtime = self.lock_runtime()?;
            if runtime.active_flow.as_deref() != Some(flow_id) {
                return Err("Microsoft 登录流程不存在或已经结束".to_string());
            }
            runtime
                .flows
                .get(flow_id)
                .map(|entry| match &entry.kind {
                    FlowKind::Device(details) => details.verification_uri().to_string(),
                    FlowKind::Browser(data) => data.authorization_url.clone(),
                })
                .ok_or_else(|| "Microsoft 登录流程尚未准备完成".to_string())?
        };
        validate_verification_uri(&verification_uri)?;
        self.opener.open(&verification_uri)
    }

    pub async fn restore_session(&self, force: bool) -> Result<AccountState, String> {
        let _operation = self.operation_lock.lock().await;
        let persisted = load_accounts(&self.data_root)?;
        let Some(active_id) = persisted.active_account_id.clone() else {
            let mut runtime = self.lock_runtime()?;
            runtime.session = None;
            runtime.last_status = Some(SessionStatus::SignedOut);
            runtime.last_error = None;
            drop(runtime);
            return self.build_state();
        };

        if !force && self.has_fresh_session(&active_id)? {
            return self.build_state();
        }

        let config = self.oauth_config()?;
        let client_id = match configured_client_id(&config) {
            Ok(client_id) => client_id,
            Err(message) => {
                let mut runtime = self.lock_runtime()?;
                runtime.session = None;
                runtime.last_status = Some(SessionStatus::Error);
                runtime.last_error = Some(message);
                drop(runtime);
                return self.build_state();
            }
        };

        {
            let mut runtime = self.lock_runtime()?;
            runtime.last_status = Some(SessionStatus::Restoring);
            runtime.last_error = None;
        }

        match self.refresh_account_data(&active_id, &client_id).await {
            Ok(refreshed) => match self.persist_refreshed_account(&refreshed, &active_id, false) {
                Ok(()) => {
                    let mut runtime = self.lock_runtime()?;
                    runtime.session = Some(refreshed.session);
                    runtime.last_status = Some(SessionStatus::Authenticated);
                    runtime.last_error = None;
                    drop(runtime);
                    self.build_state()
                }
                Err(message) => {
                    self.set_failure_status(SessionStatus::Error, message);
                    self.build_state()
                }
            },
            Err(failure) => {
                let status = if failure.needs_reauth {
                    SessionStatus::NeedsReauth
                } else {
                    SessionStatus::Error
                };
                self.set_failure_status(status, failure.message);
                self.build_state()
            }
        }
    }

    pub async fn switch_account(&self, account_id: &str) -> Result<AccountState, String> {
        let _operation = self.operation_lock.lock().await;
        let persisted = load_accounts(&self.data_root)?;
        if !persisted
            .accounts
            .iter()
            .any(|account| account.id == account_id)
        {
            return Err("要切换的 Minecraft 账号不存在".to_string());
        }
        let config = self.oauth_config()?;
        let client_id = configured_client_id(&config)?;
        let refreshed = self
            .refresh_account_data(account_id, &client_id)
            .await
            .map_err(|failure| failure.message)?;
        self.persist_refreshed_account(&refreshed, account_id, true)?;
        {
            let mut runtime = self.lock_runtime()?;
            runtime.session = Some(refreshed.session);
            runtime.last_status = Some(SessionStatus::Authenticated);
            runtime.last_error = None;
        }
        self.build_state()
    }

    async fn refresh_account_data(
        &self,
        account_id: &str,
        client_id: &str,
    ) -> Result<RefreshedAccount, RefreshFailure> {
        if !is_valid_account_id(account_id) {
            return Err(RefreshFailure {
                needs_reauth: false,
                message: "Minecraft 账号标识无效".to_string(),
            });
        }
        let persisted = load_accounts(&self.data_root).map_err(|message| RefreshFailure {
            needs_reauth: false,
            message,
        })?;
        let existing = persisted
            .accounts
            .iter()
            .find(|account| account.id == account_id)
            .cloned()
            .ok_or_else(|| RefreshFailure {
                needs_reauth: false,
                message: "要刷新的 Minecraft 账号不存在".to_string(),
            })?;
        let refresh_token = self
            .secret_store
            .get(account_id)
            .map_err(|message| RefreshFailure {
                needs_reauth: false,
                message,
            })?
            .ok_or_else(|| RefreshFailure {
                needs_reauth: true,
                message: "本地登录凭据不存在，请重新登录 Microsoft 账号".to_string(),
            })?;

        let token = self
            .oauth
            .refresh_token(client_id, &refresh_token)
            .await
            .map_err(map_refresh_failure)?;
        if let Some(rotated) = token.refresh_token.as_deref() {
            let still_exists = load_accounts(&self.data_root)
                .map_err(|message| RefreshFailure {
                    needs_reauth: false,
                    message,
                })?
                .accounts
                .iter()
                .any(|account| account.id == account_id);
            if !still_exists {
                return Err(RefreshFailure {
                    needs_reauth: false,
                    message: "要刷新的 Minecraft 账号已被移除，未写入新的安全凭据".to_string(),
                });
            }
            self.secret_store
                .set(account_id, rotated)
                .map_err(|message| RefreshFailure {
                    needs_reauth: false,
                    message: format!("更新安全凭据失败：{message}"),
                })?;
        }
        let identity = self
            .identity_from_microsoft_token(&token.access_token, &ProgressContext::silent())
            .await
            .map_err(|(message, _)| RefreshFailure {
                needs_reauth: false,
                message,
            })?;
        if identity.profile.id != account_id {
            let _ = self.secret_store.delete(account_id);
            return Err(RefreshFailure {
                needs_reauth: true,
                message: "刷新后的 Minecraft 档案与已保存账号不一致，请重新登录".to_string(),
            });
        }
        let now = now_millis().map_err(|message| RefreshFailure {
            needs_reauth: false,
            message,
        })?;
        let expires_at = now.saturating_add(
            token
                .expires_in_seconds
                .min(identity.minecraft_expires_in_seconds)
                .saturating_mul(1000),
        );
        Ok(RefreshedAccount {
            metadata: AccountMetadata {
                id: identity.profile.id.clone(),
                uuid: identity.profile.id.clone(),
                name: identity.profile.name,
                skin_url: identity.profile.skin_url,
                cape_url: identity.profile.cape_url,
                added_at: existing.added_at,
                last_authenticated_at: now,
                last_profile_at: now,
            },
            session: ActiveSession {
                account_id: identity.profile.id,
                minecraft_access_token: identity.minecraft_access_token,
                xuid: identity.xuid,
                expires_at,
            },
        })
    }

    fn persist_refreshed_account(
        &self,
        refreshed: &RefreshedAccount,
        active_id: &str,
        switch_active: bool,
    ) -> Result<(), String> {
        let mut persisted = load_accounts(&self.data_root)?;
        let target = persisted
            .accounts
            .iter_mut()
            .find(|account| account.id == active_id)
            .ok_or_else(|| "已保存的 Minecraft 账号不存在".to_string())?;
        *target = refreshed.metadata.clone();
        if switch_active {
            persisted.active_account_id = Some(active_id.to_string());
        }
        save_accounts(&self.data_root, &persisted)
    }

    pub async fn launch_identity(&self) -> Result<LaunchIdentity, String> {
        let persisted = load_accounts(&self.data_root)?;
        let Some(active_id) = persisted.active_account_id.clone() else {
            return Err("请先登录 Microsoft 正版账号再启动游戏".to_string());
        };
        let metadata = persisted
            .accounts
            .iter()
            .find(|account| account.id == active_id)
            .cloned()
            .ok_or_else(|| "当前活动 Minecraft 账号不存在，请重新登录".to_string())?;
        let now = now_millis()?;
        {
            let runtime = self.lock_runtime()?;
            if let Some(session) = runtime.session.as_ref().filter(|session| {
                session.account_id == active_id
                    && session.expires_at > now + SESSION_REFRESH_MARGIN_MS
            }) {
                return Ok(identity_from_session(&metadata, session));
            }
        }

        let restored = self.restore_session(true).await?;
        if restored.session_status != SessionStatus::Authenticated {
            return Err(restored
                .last_error
                .unwrap_or_else(|| "Microsoft 账号登录状态无效，请重新登录".to_string()));
        }
        let persisted = load_accounts(&self.data_root)?;
        let active_id = persisted
            .active_account_id
            .ok_or_else(|| "当前没有活动 Minecraft 账号，请先登录".to_string())?;
        let metadata = persisted
            .accounts
            .iter()
            .find(|account| account.id == active_id)
            .cloned()
            .ok_or_else(|| "当前活动 Minecraft 账号不存在，请重新登录".to_string())?;
        let runtime = self.lock_runtime()?;
        let session = runtime
            .session
            .as_ref()
            .filter(|session| session.account_id == active_id)
            .ok_or_else(|| "无法取得有效的 Minecraft 启动会话，请重新登录".to_string())?;
        Ok(identity_from_session(&metadata, session))
    }

    pub async fn logout_account(&self, account_id: &str) -> Result<AccountState, String> {
        let _operation = self.operation_lock.lock().await;
        let mut persisted = load_accounts(&self.data_root)?;
        if !persisted
            .accounts
            .iter()
            .any(|account| account.id == account_id)
        {
            return Err("要退出的 Minecraft 账号不存在".to_string());
        }
        self.secret_store.delete(account_id)?;
        persisted
            .accounts
            .retain(|account| account.id != account_id);
        let removed_active = persisted.active_account_id.as_deref() == Some(account_id);
        if removed_active {
            persisted.active_account_id = None;
        }
        save_accounts(&self.data_root, &persisted)?;
        if removed_active {
            let mut runtime = self.lock_runtime()?;
            runtime.session = None;
            runtime.last_status = Some(SessionStatus::SignedOut);
            runtime.last_error = None;
        }
        self.build_state()
    }

    fn build_state(&self) -> Result<AccountState, String> {
        let persisted = load_accounts(&self.data_root)?;
        let oauth_config = self.oauth_config()?;
        let active_account_id = persisted
            .active_account_id
            .clone()
            .filter(|id| persisted.accounts.iter().any(|account| &account.id == id));
        let now = now_millis()?;
        let runtime = self.lock_runtime()?;
        let (session_status, last_error) = if active_account_id.is_none() {
            (SessionStatus::SignedOut, None)
        } else {
            let active_id = active_account_id.as_deref().unwrap_or_default();
            if runtime.session.as_ref().is_some_and(|session| {
                session.account_id == active_id
                    && session.expires_at > now + SESSION_REFRESH_MARGIN_MS
            }) {
                (SessionStatus::Authenticated, None)
            } else {
                match runtime.last_status {
                    Some(SessionStatus::NeedsReauth) => {
                        (SessionStatus::NeedsReauth, runtime.last_error.clone())
                    }
                    Some(SessionStatus::Error) => {
                        (SessionStatus::Error, runtime.last_error.clone())
                    }
                    _ => (SessionStatus::Restoring, None),
                }
            }
        };
        Ok(AccountState {
            accounts: persisted.accounts,
            active_account_id,
            session_status,
            last_error,
            oauth_config,
        })
    }

    fn has_fresh_session(&self, account_id: &str) -> Result<bool, String> {
        let now = now_millis()?;
        let runtime = self.lock_runtime()?;
        Ok(runtime.session.as_ref().is_some_and(|session| {
            session.account_id == account_id && session.expires_at > now + SESSION_REFRESH_MARGIN_MS
        }))
    }

    fn set_failure_status(&self, status: SessionStatus, message: String) {
        if let Ok(mut runtime) = self.runtime.lock() {
            runtime.session = None;
            runtime.last_status = Some(status);
            runtime.last_error = Some(message);
        }
    }

    fn clear_flow(&self, flow_id: &str) {
        if let Ok(mut runtime) = self.runtime.lock() {
            runtime.flows.remove(flow_id);
            if runtime.active_flow.as_deref() == Some(flow_id) {
                runtime.active_flow = None;
            }
            if runtime.completing_flow.as_deref() == Some(flow_id) {
                runtime.completing_flow = None;
            }
        }
    }

    fn lock_runtime(&self) -> Result<std::sync::MutexGuard<'_, RuntimeState>, String> {
        self.runtime
            .lock()
            .map_err(|_| "账号会话锁暂时不可用，请重启启动器".to_string())
    }

    fn emit_progress(&self, app: Option<&AppHandle>, event: AuthProgressEvent) {
        if let Some(app) = app {
            let _ = app.emit(AUTH_PROGRESS_EVENT, event);
        }
    }
}

fn identity_from_session(metadata: &AccountMetadata, session: &ActiveSession) -> LaunchIdentity {
    LaunchIdentity {
        account_id: metadata.id.clone(),
        name: metadata.name.clone(),
        uuid: metadata.uuid.clone(),
        access_token: session.minecraft_access_token.clone(),
        xuid: session.xuid.clone(),
        user_type: "msa".to_string(),
    }
}

fn configured_client_id(config: &OAuthConfigState) -> Result<String, String> {
    if config.configured && !config.client_id.is_empty() {
        Ok(config.client_id.clone())
    } else {
        Err(
            "此 LUMEN 构建尚未内置 Microsoft 应用 Client ID。请使用包含 LUMEN 官方应用注册信息的发行版本，或由开发者在构建时设置 LUMEN_MICROSOFT_CLIENT_ID"
                .to_string(),
        )
    }
}

fn resolve_oauth_config(
    data_root: &Path,
    env_value: Option<&str>,
    build_value: Option<&str>,
) -> Result<OAuthConfigState, String> {
    if let Some(client_id) = env_value.and_then(normalize_guid) {
        return Ok(OAuthConfigState {
            client_id,
            configured: true,
            source: OAuthConfigSource::Environment,
        });
    }
    if let Some(client_id) = build_value.and_then(normalize_guid) {
        return Ok(OAuthConfigState {
            client_id,
            configured: true,
            source: OAuthConfigSource::Build,
        });
    }
    if let Some(client_id) = store::load_file_client_id(data_root)? {
        return Ok(OAuthConfigState {
            client_id,
            configured: true,
            source: OAuthConfigSource::File,
        });
    }
    Ok(OAuthConfigState {
        client_id: String::new(),
        configured: false,
        source: OAuthConfigSource::Missing,
    })
}

fn map_refresh_failure(error: oauth::OAuthError) -> RefreshFailure {
    RefreshFailure {
        needs_reauth: error.kind == OAuthErrorKind::NeedsReauth,
        message: error.message,
    }
}

fn check_stage(
    context: &ProgressContext<'_>,
    stage: &str,
    message: &str,
) -> Result<(), (String, bool)> {
    if context
        .cancel
        .is_some_and(|cancel| cancel.load(Ordering::SeqCst))
    {
        return Err(("登录已取消".to_string(), true));
    }
    if let Some(app) = context.app {
        app.emit(
            AUTH_PROGRESS_EVENT,
            AuthProgressEvent {
                flow_id: context.flow_id.to_string(),
                stage: stage.to_string(),
                message: message.to_string(),
                error: None,
            },
        )
        .ok();
    }
    Ok(())
}

fn ensure_not_cancelled(context: &ProgressContext<'_>) -> Result<(), (String, bool)> {
    if context
        .cancel
        .is_some_and(|cancel| cancel.load(Ordering::SeqCst))
    {
        Err(("登录已取消".to_string(), true))
    } else {
        Ok(())
    }
}

fn validate_verification_uri(uri: &str) -> Result<(), String> {
    let parsed =
        oauth2::url::Url::parse(uri).map_err(|_| "Microsoft 返回的登录验证地址无效".to_string())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "Microsoft 登录验证地址缺少主机名".to_string())?
        .to_ascii_lowercase();
    let allowed_host = host == "microsoft.com"
        || host.ends_with(".microsoft.com")
        || host == "live.com"
        || host.ends_with(".live.com")
        || host == "aka.ms"
        || host == "microsoftonline.com"
        || host.ends_with(".microsoftonline.com");
    if parsed.scheme() != "https" || !allowed_host {
        return Err("Microsoft 返回的登录验证地址不属于官方域名".to_string());
    }
    Ok(())
}

fn new_flow_id() -> Result<String, String> {
    let millis = now_millis()?;
    let sequence = NEXT_FLOW_ID.fetch_add(1, Ordering::Relaxed);
    Ok(format!("msa-{millis:x}-{sequence:x}"))
}

fn now_millis() -> Result<u64, String> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("系统时间异常，无法处理账号数据：{error}"))?
        .as_millis();
    u64::try_from(millis).map_err(|_| "系统时间超出支持范围".to_string())
}
