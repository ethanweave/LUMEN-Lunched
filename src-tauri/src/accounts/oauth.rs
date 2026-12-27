use oauth2::basic::{BasicClient, BasicErrorResponse, BasicErrorResponseType, BasicTokenType};
use oauth2::{
    AuthType, AuthUrl, AuthorizationCode, ClientId, CsrfToken, DeviceAuthorizationUrl,
    DeviceCodeErrorResponse, DeviceCodeErrorResponseType, EmptyExtraTokenFields, EndpointNotSet,
    EndpointSet, HttpClientError, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl,
    RequestTokenError, Scope, StandardDeviceAuthorizationResponse, StandardTokenResponse,
    TokenResponse, TokenUrl,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const DEVICE_CODE_URL: &str =
    "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode";
pub const AUTHORIZE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize";
pub const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const XBOX_SCOPE: &str = "XboxLive.signin";
const OFFLINE_SCOPE: &str = "offline_access";

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthErrorKind {
    Cancelled,
    NeedsReauth,
    Network,
    Other,
}

#[derive(Debug, Clone)]
pub struct OAuthError {
    pub kind: OAuthErrorKind,
    pub message: String,
}

impl OAuthError {
    fn cancelled() -> Self {
        Self {
            kind: OAuthErrorKind::Cancelled,
            message: "登录已取消".to_string(),
        }
    }

    fn network() -> Self {
        Self {
            kind: OAuthErrorKind::Network,
            message: "无法连接 Microsoft 登录服务，请检查网络后重试".to_string(),
        }
    }

    fn other(message: impl Into<String>) -> Self {
        Self {
            kind: OAuthErrorKind::Other,
            message: message.into(),
        }
    }
}

pub struct OAuthTokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in_seconds: u64,
}

pub struct AuthorizationCodeRequest {
    pub authorization_url: String,
    pub csrf_state: String,
    pub pkce_verifier: String,
    pub redirect_uri: String,
}

pub trait OAuthTransport: Send + Sync {
    fn create_authorization_request(
        &self,
        client_id: &str,
        redirect_uri: &str,
    ) -> Result<AuthorizationCodeRequest, OAuthError>;

    fn exchange_authorization_code<'a>(
        &'a self,
        client_id: &'a str,
        redirect_uri: &'a str,
        code: &'a str,
        pkce_verifier: &'a str,
    ) -> BoxFuture<'a, Result<OAuthTokenSet, OAuthError>>;

    fn request_device_code<'a>(
        &'a self,
        client_id: &'a str,
    ) -> BoxFuture<'a, Result<StandardDeviceAuthorizationResponse, OAuthError>>;

    fn poll_device_token<'a>(
        &'a self,
        client_id: &'a str,
        details: StandardDeviceAuthorizationResponse,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, Result<OAuthTokenSet, OAuthError>>;

    fn refresh_token<'a>(
        &'a self,
        client_id: &'a str,
        refresh_token: &'a str,
    ) -> BoxFuture<'a, Result<OAuthTokenSet, OAuthError>>;
}

pub struct OAuth2Transport {
    http: reqwest::Client,
    authorize_url: String,
    device_code_url: String,
    token_url: String,
}

impl OAuth2Transport {
    pub fn new(http: reqwest::Client) -> Self {
        Self {
            http,
            authorize_url: AUTHORIZE_URL.to_string(),
            device_code_url: DEVICE_CODE_URL.to_string(),
            token_url: TOKEN_URL.to_string(),
        }
    }

    fn device_client(&self, client_id: &str) -> Result<OAuthClient, OAuthError> {
        let client_id = ClientId::new(client_id.to_string());
        let device_url = DeviceAuthorizationUrl::new(self.device_code_url.clone())
            .map_err(|_| OAuthError::other("Microsoft 登录端点配置无效"))?;
        let token_url = TokenUrl::new(self.token_url.clone())
            .map_err(|_| OAuthError::other("Microsoft Token 端点配置无效"))?;
        Ok(BasicClient::new(client_id)
            .set_device_authorization_url(device_url)
            .set_token_uri(token_url)
            .set_auth_type(AuthType::RequestBody))
    }

    fn authorization_client(
        &self,
        client_id: &str,
        redirect_uri: &str,
    ) -> Result<OAuthAuthorizationClient, OAuthError> {
        let auth_url = AuthUrl::new(self.authorize_url.clone())
            .map_err(|_| OAuthError::other("Microsoft 授权端点配置无效"))?;
        let token_url = TokenUrl::new(self.token_url.clone())
            .map_err(|_| OAuthError::other("Microsoft Token 端点配置无效"))?;
        let redirect = RedirectUrl::new(redirect_uri.to_string())
            .map_err(|_| OAuthError::other("Microsoft 本地回环回调地址无效"))?;
        Ok(BasicClient::new(ClientId::new(client_id.to_string()))
            .set_auth_uri(auth_url)
            .set_token_uri(token_url)
            .set_redirect_uri(redirect)
            .set_auth_type(AuthType::RequestBody))
    }
}

type OAuthClient = BasicClient<
    oauth2::EndpointNotSet,
    oauth2::EndpointSet,
    oauth2::EndpointNotSet,
    oauth2::EndpointNotSet,
    oauth2::EndpointSet,
>;

type OAuthAuthorizationClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

impl OAuthTransport for OAuth2Transport {
    fn create_authorization_request(
        &self,
        client_id: &str,
        redirect_uri: &str,
    ) -> Result<AuthorizationCodeRequest, OAuthError> {
        let client = self.authorization_client(client_id, redirect_uri)?;
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (authorization_url, csrf_state) = client
            .authorize_url(CsrfToken::new_random)
            .add_scope(Scope::new(XBOX_SCOPE.to_string()))
            .add_scope(Scope::new(OFFLINE_SCOPE.to_string()))
            .add_extra_param("prompt", "select_account")
            .set_pkce_challenge(challenge)
            .url();
        Ok(AuthorizationCodeRequest {
            authorization_url: authorization_url.to_string(),
            csrf_state: csrf_state.secret().to_string(),
            pkce_verifier: verifier.secret().to_string(),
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
        let client_id = client_id.to_string();
        let redirect_uri = redirect_uri.to_string();
        let code = code.to_string();
        let pkce_verifier = pkce_verifier.to_string();
        let http = self.http.clone();
        Box::pin(async move {
            let client = self.authorization_client(&client_id, &redirect_uri)?;
            let response = client
                .exchange_code(AuthorizationCode::new(code))
                .set_pkce_verifier(PkceCodeVerifier::new(pkce_verifier))
                .request_async(&http)
                .await
                .map_err(map_authorization_code_error)?;
            Ok(token_set_from_response(response))
        })
    }

    fn request_device_code<'a>(
        &'a self,
        client_id: &'a str,
    ) -> BoxFuture<'a, Result<StandardDeviceAuthorizationResponse, OAuthError>> {
        let client_id = client_id.to_string();
        let http = self.http.clone();
        Box::pin(async move {
            let client = self.device_client(&client_id)?;
            client
                .exchange_device_code()
                .add_scope(Scope::new(XBOX_SCOPE.to_string()))
                .add_scope(Scope::new(OFFLINE_SCOPE.to_string()))
                .request_async(&http)
                .await
                .map_err(map_device_authorization_error)
        })
    }

    fn poll_device_token<'a>(
        &'a self,
        client_id: &'a str,
        details: StandardDeviceAuthorizationResponse,
        cancel: Arc<AtomicBool>,
    ) -> BoxFuture<'a, Result<OAuthTokenSet, OAuthError>> {
        let client_id = client_id.to_string();
        let http = self.http.clone();
        Box::pin(async move {
            let client = self.device_client(&client_id)?;
            let request = client
                .exchange_device_access_token(&details)
                .set_max_backoff_interval(Duration::from_secs(10));
            let polling =
                request.request_async(&http, |duration| tokio::time::sleep(duration), None);
            let cancelled = async move {
                let mut ticker = tokio::time::interval(Duration::from_millis(150));
                loop {
                    ticker.tick().await;
                    if cancel.load(Ordering::SeqCst) {
                        break;
                    }
                }
            };
            let result = tokio::select! {
                result = polling => result.map_err(map_device_token_error),
                _ = cancelled => Err(OAuthError::cancelled()),
            };
            result.map(token_set_from_response)
        })
    }

    fn refresh_token<'a>(
        &'a self,
        client_id: &'a str,
        refresh_token: &'a str,
    ) -> BoxFuture<'a, Result<OAuthTokenSet, OAuthError>> {
        let client_id = client_id.to_string();
        let refresh_token = refresh_token.to_string();
        let http = self.http.clone();
        Box::pin(async move {
            let client = self.device_client(&client_id)?;
            let response = client
                .exchange_refresh_token(&oauth2::RefreshToken::new(refresh_token))
                .add_scope(Scope::new(XBOX_SCOPE.to_string()))
                .add_scope(Scope::new(OFFLINE_SCOPE.to_string()))
                .request_async(&http)
                .await
                .map_err(map_refresh_error)?;
            Ok(token_set_from_response(response))
        })
    }
}

fn token_set_from_response(
    response: StandardTokenResponse<EmptyExtraTokenFields, BasicTokenType>,
) -> OAuthTokenSet {
    OAuthTokenSet {
        access_token: response.access_token().secret().to_string(),
        refresh_token: response
            .refresh_token()
            .map(|token| token.secret().to_string())
            .filter(|token| !token.is_empty()),
        expires_in_seconds: response
            .expires_in()
            .map(|duration| duration.as_secs())
            .unwrap_or(3600),
    }
}

fn map_device_authorization_error(
    error: RequestTokenError<HttpClientError<reqwest::Error>, BasicErrorResponse>,
) -> OAuthError {
    match error {
        RequestTokenError::ServerResponse(response) => {
            map_basic_error(response.error(), "请求 Microsoft 一次性登录代码失败")
        }
        RequestTokenError::Request(_) => OAuthError::network(),
        RequestTokenError::Parse(_, _) => {
            OAuthError::other("Microsoft Device Code 响应格式异常，请稍后重试")
        }
        RequestTokenError::Other(_) => {
            OAuthError::other("Microsoft 登录服务返回了异常响应，请稍后重试")
        }
    }
}

fn map_authorization_code_error(
    error: RequestTokenError<HttpClientError<reqwest::Error>, BasicErrorResponse>,
) -> OAuthError {
    match error {
        RequestTokenError::ServerResponse(response) => match response.error() {
            BasicErrorResponseType::InvalidGrant => OAuthError::other(
                "Microsoft 授权码无效、已过期、已使用或回调地址不匹配，请重新登录",
            ),
            BasicErrorResponseType::InvalidRequest => {
                OAuthError::other("Microsoft 授权码交换请求无效，请检查应用回调地址后重试")
            }
            code => map_basic_error(code, "Microsoft 授权码交换失败"),
        },
        RequestTokenError::Request(_) => OAuthError::network(),
        RequestTokenError::Parse(_, _) => {
            OAuthError::other("Microsoft 授权码交换响应格式异常，请重新登录")
        }
        RequestTokenError::Other(_) => {
            OAuthError::other("Microsoft 授权码交换服务返回异常，请稍后重试")
        }
    }
}

fn map_refresh_error(
    error: RequestTokenError<HttpClientError<reqwest::Error>, BasicErrorResponse>,
) -> OAuthError {
    match error {
        RequestTokenError::ServerResponse(response) => {
            map_basic_error(response.error(), "Microsoft 登录凭据刷新失败")
        }
        RequestTokenError::Request(_) => OAuthError::network(),
        RequestTokenError::Parse(_, _) => {
            OAuthError::other("Microsoft 令牌刷新响应格式异常，请稍后重试")
        }
        RequestTokenError::Other(_) => {
            OAuthError::other("Microsoft 令牌刷新服务返回异常，请稍后重试")
        }
    }
}

fn map_basic_error(code: &BasicErrorResponseType, context: &str) -> OAuthError {
    match code {
        BasicErrorResponseType::InvalidGrant => OAuthError {
            kind: OAuthErrorKind::NeedsReauth,
            message: "Microsoft 登录凭据已过期或失效，请重新登录".to_string(),
        },
        BasicErrorResponseType::InvalidClient => {
            OAuthError::other("Microsoft 应用 Client ID 无效，或尚未启用公共客户端流")
        }
        BasicErrorResponseType::InvalidScope => {
            OAuthError::other("Microsoft 应用未配置所需权限范围（XboxLive.signin offline_access）")
        }
        BasicErrorResponseType::UnauthorizedClient => {
            OAuthError::other("Microsoft 应用不允许使用此登录方式，请启用公共客户端流")
        }
        BasicErrorResponseType::Extension(extension) => match extension.as_str() {
            "interaction_required" | "consent_required" | "login_required" => OAuthError {
                kind: OAuthErrorKind::NeedsReauth,
                message: "Microsoft 要求重新确认登录，请重新登录".to_string(),
            },
            "temporarily_unavailable" | "server_error" => {
                OAuthError::other("Microsoft 登录服务暂时不可用，请稍后重试")
            }
            _ => OAuthError::other(format!("{context}，请稍后重试")),
        },
        _ => OAuthError::other(format!("{context}，请稍后重试")),
    }
}

fn map_device_token_error(
    error: RequestTokenError<HttpClientError<reqwest::Error>, DeviceCodeErrorResponse>,
) -> OAuthError {
    match error {
        RequestTokenError::ServerResponse(response) => match response.error() {
            DeviceCodeErrorResponseType::AccessDenied => {
                OAuthError::other("已拒绝 Microsoft 登录请求")
            }
            DeviceCodeErrorResponseType::ExpiredToken => {
                OAuthError::other("一次性登录代码已过期，请重新开始登录")
            }
            DeviceCodeErrorResponseType::Basic(BasicErrorResponseType::Extension(extension)) => {
                match extension.as_str() {
                    "authorization_declined" => OAuthError::other("已拒绝 Microsoft 登录请求"),
                    "bad_verification_code" => {
                        OAuthError::other("Microsoft 登录代码无效，请重新开始登录")
                    }
                    _ => OAuthError::other("Microsoft 登录失败，请稍后重试"),
                }
            }
            DeviceCodeErrorResponseType::Basic(code) => map_basic_error(code, "Microsoft 登录失败"),
            _ => OAuthError::other("Microsoft 登录未获授权，请重新开始登录"),
        },
        RequestTokenError::Request(_) => OAuthError::network(),
        RequestTokenError::Parse(_, _) => {
            OAuthError::other("Microsoft 登录响应格式异常，请重新开始登录")
        }
        RequestTokenError::Other(_) => OAuthError::other("Microsoft 登录服务返回异常，请稍后重试"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oauth2::DeviceCodeErrorResponse;

    type DevicePollError =
        RequestTokenError<HttpClientError<reqwest::Error>, DeviceCodeErrorResponse>;
    type BasicError = RequestTokenError<HttpClientError<reqwest::Error>, BasicErrorResponse>;

    #[test]
    fn authorization_request_uses_pkce_and_official_consumer_endpoint() {
        let transport = OAuth2Transport::new(reqwest::Client::new());
        let request = transport
            .create_authorization_request(
                "11111111-2222-4333-8444-555555555555",
                "http://localhost:43210/callback",
            )
            .unwrap();
        let url = oauth2::url::Url::parse(&request.authorization_url).unwrap();
        let query = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            url.origin().ascii_serialization(),
            "https://login.microsoftonline.com"
        );
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(query["redirect_uri"], "http://localhost:43210/callback");
        assert_eq!(query["scope"], "XboxLive.signin offline_access");
        assert_eq!(query["state"], request.csrf_state);
        assert!(query["code_challenge"].len() >= 43);
        assert!(!request.authorization_url.contains(&request.pkce_verifier));
    }

    #[tokio::test]
    async fn exchanges_authorization_code_with_pkce_at_token_endpoint() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let token_url = format!("http://{}/token", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let header_end = loop {
                let mut chunk = [0_u8; 1024];
                let read = stream.read(&mut chunk).await.unwrap();
                assert!(read > 0);
                request.extend_from_slice(&chunk[..read]);
                if let Some(index) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                    break index + 4;
                }
            };
            let headers = std::str::from_utf8(&request[..header_end]).unwrap();
            let content_length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            while request.len() < header_end + content_length {
                let mut chunk = [0_u8; 1024];
                let read = stream.read(&mut chunk).await.unwrap();
                assert!(read > 0);
                request.extend_from_slice(&chunk[..read]);
            }
            let body = String::from_utf8_lossy(&request[header_end..header_end + content_length])
                .to_string();
            let response_body = r#"{"access_token":"oauth-access","token_type":"Bearer","expires_in":3600,"refresh_token":"oauth-refresh"}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            body
        });
        let transport = OAuth2Transport {
            http: reqwest::Client::new(),
            authorize_url: AUTHORIZE_URL.to_string(),
            device_code_url: DEVICE_CODE_URL.to_string(),
            token_url,
        };
        let token = transport
            .exchange_authorization_code(
                "11111111-2222-4333-8444-555555555555",
                "http://localhost:43210/callback",
                "code-fixture",
                "pkce-verifier-fixture",
            )
            .await
            .unwrap();
        assert_eq!(token.access_token, "oauth-access");
        assert_eq!(token.refresh_token.as_deref(), Some("oauth-refresh"));
        assert_eq!(token.expires_in_seconds, 3600);
        let body = server.await.unwrap();
        let form = oauth2::url::form_urlencoded::parse(body.as_bytes())
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["code"], "code-fixture");
        assert_eq!(form["code_verifier"], "pkce-verifier-fixture");
        assert_eq!(form["redirect_uri"], "http://localhost:43210/callback");
        assert_eq!(form["client_id"], "11111111-2222-4333-8444-555555555555");
        assert!(!form.contains_key("client_secret"));
    }

    #[tokio::test]
    async fn refresh_exchange_uses_public_client_form_and_drops_empty_rotation() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let token_url = format!("http://{}/token", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let header_end = loop {
                let mut chunk = [0_u8; 1024];
                let read = stream.read(&mut chunk).await.unwrap();
                assert!(read > 0);
                request.extend_from_slice(&chunk[..read]);
                if let Some(index) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                    break index + 4;
                }
            };
            let headers = std::str::from_utf8(&request[..header_end]).unwrap();
            let content_length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            while request.len() < header_end + content_length {
                let mut chunk = [0_u8; 1024];
                let read = stream.read(&mut chunk).await.unwrap();
                assert!(read > 0);
                request.extend_from_slice(&chunk[..read]);
            }
            let body = String::from_utf8_lossy(&request[header_end..header_end + content_length])
                .to_string();
            let response_body = r#"{"access_token":"refreshed-access","token_type":"Bearer","expires_in":3600,"refresh_token":""}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            body
        });
        let transport = OAuth2Transport {
            http: reqwest::Client::new(),
            authorize_url: AUTHORIZE_URL.to_string(),
            device_code_url: DEVICE_CODE_URL.to_string(),
            token_url,
        };
        let token = transport
            .refresh_token("11111111-2222-4333-8444-555555555555", "refresh-fixture")
            .await
            .unwrap();
        assert_eq!(token.access_token, "refreshed-access");
        assert_eq!(token.refresh_token, None);
        assert_eq!(token.expires_in_seconds, 3600);

        let body = server.await.unwrap();
        let form = oauth2::url::form_urlencoded::parse(body.as_bytes())
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(form["grant_type"], "refresh_token");
        assert_eq!(form["refresh_token"], "refresh-fixture");
        assert_eq!(form["client_id"], "11111111-2222-4333-8444-555555555555");
        assert_eq!(form["scope"], "XboxLive.signin offline_access");
        assert!(!form.contains_key("client_secret"));
    }

    #[test]
    fn maps_device_and_refresh_errors_without_leaking_server_descriptions() {
        let expired: DevicePollError =
            RequestTokenError::ServerResponse(DeviceCodeErrorResponse::new(
                DeviceCodeErrorResponseType::ExpiredToken,
                Some("secret-server-description".to_string()),
                None,
            ));
        let expired = map_device_token_error(expired);
        assert!(expired.message.contains("过期"));
        assert!(!expired.message.contains("secret-server-description"));

        let declined: DevicePollError =
            RequestTokenError::ServerResponse(DeviceCodeErrorResponse::new(
                DeviceCodeErrorResponseType::Basic(BasicErrorResponseType::Extension(
                    "authorization_declined".to_string(),
                )),
                None,
                None,
            ));
        assert!(map_device_token_error(declined).message.contains("拒绝"));

        let invalid_grant: BasicError = RequestTokenError::ServerResponse(BasicErrorResponse::new(
            BasicErrorResponseType::InvalidGrant,
            Some("refresh-token-should-not-appear".to_string()),
            None,
        ));
        let error = map_refresh_error(invalid_grant);
        assert_eq!(error.kind, OAuthErrorKind::NeedsReauth);
        assert!(error.message.contains("重新登录"));
        assert!(!error.message.contains("refresh-token-should-not-appear"));

        let invalid_client: BasicError = RequestTokenError::ServerResponse(
            BasicErrorResponse::new(BasicErrorResponseType::InvalidClient, None, None),
        );
        let error = map_refresh_error(invalid_client);
        assert!(error.message.contains("Client ID"));

        let invalid_code: BasicError = RequestTokenError::ServerResponse(BasicErrorResponse::new(
            BasicErrorResponseType::InvalidGrant,
            None,
            None,
        ));
        let error = map_authorization_code_error(invalid_code);
        assert!(error.message.contains("授权码"));
        assert!(!error.message.contains("凭据已过期"));

        let unknown_extension: BasicError =
            RequestTokenError::ServerResponse(BasicErrorResponse::new(
                BasicErrorResponseType::Extension(
                    "secret-extension-token-should-not-leak".to_string(),
                ),
                None,
                None,
            ));
        let error = map_refresh_error(unknown_extension);
        assert!(!error.message.contains("secret-extension-token"));

        let unknown_device_extension: DevicePollError =
            RequestTokenError::ServerResponse(DeviceCodeErrorResponse::new(
                DeviceCodeErrorResponseType::Basic(BasicErrorResponseType::Extension(
                    "secret-device-extension-should-not-leak".to_string(),
                )),
                None,
                None,
            ));
        let error = map_device_token_error(unknown_device_extension);
        assert!(!error.message.contains("secret-device-extension"));
    }
}
