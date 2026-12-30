use crate::accounts::store::normalize_account_id;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

pub const XBOX_LIVE_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
pub const XSTS_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
pub const MINECRAFT_LOGIN_URL: &str =
    "https://api.minecraftservices.com/authentication/login_with_xbox";
pub const MINECRAFT_ENTITLEMENTS_URL: &str =
    "https://api.minecraftservices.com/entitlements/mcstore";
pub const MINECRAFT_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

#[derive(Clone)]
pub struct ServiceEndpoints {
    pub xbox_live: String,
    pub xsts: String,
    pub minecraft_login: String,
    pub minecraft_entitlements: String,
    pub minecraft_profile: String,
}

impl Default for ServiceEndpoints {
    fn default() -> Self {
        Self {
            xbox_live: XBOX_LIVE_URL.to_string(),
            xsts: XSTS_URL.to_string(),
            minecraft_login: MINECRAFT_LOGIN_URL.to_string(),
            minecraft_entitlements: MINECRAFT_ENTITLEMENTS_URL.to_string(),
            minecraft_profile: MINECRAFT_PROFILE_URL.to_string(),
        }
    }
}

pub struct XboxIdentity {
    pub token: String,
    pub user_hash: String,
    pub xuid: String,
}

pub struct XstsIdentity {
    pub token: String,
    pub user_hash: String,
    pub xuid: String,
}

pub struct MinecraftToken {
    pub access_token: String,
    pub expires_in_seconds: u64,
}

pub struct MinecraftProfile {
    pub id: String,
    pub name: String,
    pub skin_url: Option<String>,
    pub cape_url: Option<String>,
}

pub struct AuthServices {
    http: reqwest::Client,
    endpoints: ServiceEndpoints,
}

impl AuthServices {
    pub fn new(http: reqwest::Client, endpoints: ServiceEndpoints) -> Self {
        Self { http, endpoints }
    }

    pub async fn authenticate_xbox(
        &self,
        microsoft_access_token: &str,
    ) -> Result<XboxIdentity, String> {
        let request = XboxLiveRequest {
            properties: XboxLiveProperties {
                auth_method: "RPS",
                site_name: "user.auth.xboxlive.com",
                rps_ticket: format!("d={microsoft_access_token}"),
            },
            relying_party: "http://auth.xboxlive.com",
            token_type: "JWT",
        };
        let response = self
            .http
            .post(&self.endpoints.xbox_live)
            .header("x-xbl-contract-version", "1")
            .header("Accept", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|error| map_transport_error(&error, "Xbox Live 认证服务"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(map_xbox_live_status(status.as_u16()));
        }
        let payload: XboxTokenResponse = response
            .json()
            .await
            .map_err(|_| "Xbox Live 认证响应格式异常".to_string())?;
        let user_hash = payload
            .display_claims
            .xui
            .iter()
            .find_map(|claim| (!claim.uhs.trim().is_empty()).then(|| claim.uhs.trim().to_string()))
            .ok_or_else(|| "Xbox Live 响应缺少用户标识".to_string())?;
        let xuid = extract_xuid(&payload.display_claims.xui);
        if payload.token.trim().is_empty() {
            return Err("Xbox Live 响应缺少身份令牌".to_string());
        }
        Ok(XboxIdentity {
            token: payload.token,
            user_hash,
            xuid,
        })
    }

    pub async fn authorize_xsts(&self, xbox_token: &str) -> Result<XstsIdentity, String> {
        let request = XstsRequest {
            properties: XstsProperties {
                sandbox_id: "RETAIL",
                user_tokens: vec![xbox_token],
            },
            relying_party: "rp://api.minecraftservices.com/",
            token_type: "JWT",
        };
        let response = self
            .http
            .post(&self.endpoints.xsts)
            .header("x-xbl-contract-version", "1")
            .header("Accept", "application/json")
            .json(&request)
            .send()
            .await
            .map_err(|error| map_transport_error(&error, "Xbox XSTS 授权服务"))?;
        let status = response.status();
        if !status.is_success() {
            let xerr = response
                .json::<XstsErrorResponse>()
                .await
                .ok()
                .and_then(|body| body.xerr)
                .filter(|code| *code != 0);
            return Err(match xerr {
                Some(code) => map_xsts_error(code),
                None => format!("Xbox XSTS 授权失败（HTTP {}）", status.as_u16()),
            });
        }
        let payload: XboxTokenResponse = response
            .json()
            .await
            .map_err(|_| "Xbox XSTS 响应格式异常".to_string())?;
        let user_hash = payload
            .display_claims
            .xui
            .iter()
            .find_map(|claim| (!claim.uhs.trim().is_empty()).then(|| claim.uhs.trim().to_string()))
            .ok_or_else(|| "Xbox XSTS 响应缺少用户标识".to_string())?;
        let xuid = extract_xuid(&payload.display_claims.xui);
        if payload.token.trim().is_empty() {
            return Err("Xbox XSTS 响应缺少授权令牌".to_string());
        }
        Ok(XstsIdentity {
            token: payload.token,
            user_hash,
            xuid,
        })
    }

    pub async fn login_minecraft(
        &self,
        xsts_token: &str,
        user_hash: &str,
    ) -> Result<MinecraftToken, String> {
        let request = MinecraftLoginRequest {
            identity_token: format!("XBL3.0 x={user_hash};{xsts_token}"),
        };
        let response = self
            .http
            .post(&self.endpoints.minecraft_login)
            .json(&request)
            .send()
            .await
            .map_err(|error| map_transport_error(&error, "Minecraft 服务"))?;
        let status = response.status();
        if !status.is_success() {
            let code = response
                .json::<Value>()
                .await
                .ok()
                .and_then(|value| extract_minecraft_error_code(&value));
            if code.as_deref().is_some_and(is_invalid_app_registration) {
                return Err(
                    "Minecraft Services 身份认证阶段失败：Minecraft 服务尚未批准 LUMEN 的 Microsoft Entra 应用（Invalid app registration）。请完成 Mojang Minecraft 应用审核（https://aka.ms/mce-reviewappid）后重新尝试"
                        .to_string(),
                );
            }
            return Err(match status.as_u16() {
                401 => {
                    "Minecraft Services 身份认证阶段失败：服务拒绝了 Xbox 身份验证，请重新登录"
                        .to_string()
                }
                403 => match code {
                    Some(code) if !code.is_empty() => format!(
                        "Minecraft Services 身份认证阶段失败：服务拒绝了此应用或登录请求（{code}），请检查 Mojang 应用审核状态"
                    ),
                    _ => "Minecraft Services 身份认证阶段失败：服务拒绝了此应用或登录请求，请检查 Mojang 应用审核状态"
                        .to_string(),
                },
                429 => {
                    "Minecraft Services 身份认证阶段失败：请求过于频繁，请稍后重试".to_string()
                }
                _ => match code {
                    Some(code) if !code.is_empty() => {
                        format!("Minecraft Services 身份认证阶段失败（{code}）")
                    }
                    _ => format!(
                        "Minecraft Services 身份认证阶段失败（HTTP {}）",
                        status.as_u16()
                    ),
                },
            });
        }
        let payload: MinecraftLoginResponse = response
            .json()
            .await
            .map_err(|_| "Minecraft 身份验证响应格式异常".to_string())?;
        if payload.access_token.trim().is_empty() {
            return Err("Minecraft 身份验证响应缺少访问令牌".to_string());
        }
        if payload.expires_in == 0 {
            return Err("Minecraft 身份验证响应缺少有效期".to_string());
        }
        Ok(MinecraftToken {
            access_token: payload.access_token,
            expires_in_seconds: payload.expires_in.max(60),
        })
    }

    pub async fn check_entitlement(&self, minecraft_access_token: &str) -> Result<(), String> {
        let response = self
            .http
            .get(&self.endpoints.minecraft_entitlements)
            .bearer_auth(minecraft_access_token)
            .send()
            .await
            .map_err(|error| map_transport_error(&error, "Minecraft 所有权服务"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(match status.as_u16() {
                401 | 403 => "Minecraft 游戏所有权验证阶段失败：认证已失效，请重新登录".to_string(),
                429 => "Minecraft 游戏所有权验证阶段失败：请求过于频繁，请稍后重试".to_string(),
                _ => format!(
                    "Minecraft 游戏所有权验证阶段失败（HTTP {}）",
                    status.as_u16()
                ),
            });
        }
        let payload: EntitlementsResponse = response
            .json()
            .await
            .map_err(|_| "Minecraft 所有权响应格式异常".to_string())?;
        if !payload.items.iter().any(|item| {
            matches!(
                item.name.to_ascii_lowercase().as_str(),
                "game_minecraft" | "product_minecraft"
            )
        }) {
            return Err(
                "Minecraft 游戏所有权验证阶段失败：该 Microsoft 账号未拥有 Minecraft: Java Edition，无法创建正版档案"
                    .to_string(),
            );
        }
        Ok(())
    }

    pub async fn fetch_profile(
        &self,
        minecraft_access_token: &str,
    ) -> Result<MinecraftProfile, String> {
        let response = self
            .http
            .get(&self.endpoints.minecraft_profile)
            .bearer_auth(minecraft_access_token)
            .send()
            .await
            .map_err(|error| map_transport_error(&error, "Minecraft 档案服务"))?;
        let status = response.status();
        if !status.is_success() {
            return Err(match status.as_u16() {
                401 | 403 => "Minecraft 玩家档案阶段失败：认证已失效，请重新登录".to_string(),
                404 => {
                    "Minecraft 玩家档案阶段失败：该 Microsoft 账号尚未创建 Minecraft: Java Edition 档案"
                        .to_string()
                }
                429 => "Minecraft 玩家档案阶段失败：请求过于频繁，请稍后重试".to_string(),
                _ => format!(
                    "Minecraft 玩家档案阶段失败（HTTP {}）",
                    status.as_u16()
                ),
            });
        }
        let payload: ProfileResponse = response
            .json()
            .await
            .map_err(|_| "Minecraft 玩家档案响应格式异常".to_string())?;
        let id = normalize_account_id(&payload.id)
            .ok_or_else(|| "Minecraft 玩家档案 UUID 格式异常".to_string())?;
        let name = payload.name.trim().to_string();
        if name.is_empty() {
            return Err("Minecraft 玩家档案缺少用户名".to_string());
        }
        let skin_url = choose_texture_url(&payload.skins);
        let cape_url = choose_texture_url(&payload.capes);
        Ok(MinecraftProfile {
            id,
            name,
            skin_url,
            cape_url,
        })
    }
}

pub fn map_xsts_error(code: u64) -> String {
    match code {
        2148916233 => "此 Microsoft 账号尚未创建 Xbox 档案，请先登录 Xbox 完成设置".to_string(),
        2148916235 => "Xbox Live 在当前国家或地区不可用，无法继续登录".to_string(),
        2148916234 => "此 Microsoft 账号尚未接受 Xbox 服务条款，请先登录 Xbox 完成确认".to_string(),
        2148916236 => "此账号需要完成成年验证后才能使用 Xbox Live 与 Minecraft 服务".to_string(),
        2148916237 => "此账号已达到 Xbox 游玩时长限制或被阻止登录".to_string(),
        2148916238 => "这是儿童账号，需要由家庭组织者批准后才能继续登录".to_string(),
        2148916227 => "此 Microsoft 账号因违反 Xbox 社区准则而被封禁，无法继续登录".to_string(),
        2148916229 => {
            "此账号的 Xbox 权限受到家长限制，需要家庭组织者允许后才能继续登录".to_string()
        }
        _ => format!("Xbox XSTS 授权失败（XErr {code}）"),
    }
}

fn map_xbox_live_status(status: u16) -> String {
    match status {
        400 => "Xbox Live 拒绝了 Microsoft 身份令牌，请重新登录".to_string(),
        401 | 403 => "Xbox Live 认证失败，请确认账号可访问 Xbox 服务".to_string(),
        429 => "Xbox Live 请求过于频繁，请稍后重试".to_string(),
        _ => format!("Xbox Live 认证失败（HTTP {status}）"),
    }
}

fn choose_texture_url(textures: &[ProfileTexture]) -> Option<String> {
    textures
        .iter()
        .find(|texture| {
            texture
                .state
                .as_deref()
                .is_some_and(|state| state.eq_ignore_ascii_case("ACTIVE"))
        })
        .and_then(|texture| sanitize_texture_url(&texture.url))
}

fn sanitize_texture_url(raw: &str) -> Option<String> {
    let mut url = url::Url::parse(raw.trim()).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    if !(host == "textures.minecraft.net" || host.ends_with(".textures.minecraft.net")) {
        return None;
    }
    if url.scheme() == "http" {
        url.set_scheme("https").ok()?;
    } else if url.scheme() != "https" {
        return None;
    }
    Some(url.to_string())
}

fn sanitize_error_code(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
        .take(64)
        .collect()
}

fn extract_minecraft_error_code(value: &Value) -> Option<String> {
    let codes = ["errorCode", "error", "errorType"]
        .into_iter()
        .filter_map(|field| {
            value
                .get(field)
                .and_then(Value::as_str)
                .map(sanitize_error_code)
                .filter(|code| !code.is_empty())
        })
        .collect::<Vec<_>>();

    if let Some(code) = codes
        .iter()
        .find(|code| is_invalid_app_registration(code))
        .cloned()
    {
        return Some(code);
    }

    let message_reports_invalid_registration = ["errorMessage", "message"]
        .into_iter()
        .filter_map(|field| value.get(field).and_then(Value::as_str))
        .map(|message| {
            message
                .chars()
                .filter(|character| character.is_ascii_alphanumeric())
                .collect::<String>()
        })
        .any(|message| {
            message
                .to_ascii_lowercase()
                .contains("invalidappregistration")
        });
    if message_reports_invalid_registration {
        return Some("Invalid app registration".to_string());
    }

    codes.into_iter().next()
}

fn is_invalid_app_registration(code: &str) -> bool {
    code.chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .collect::<String>()
        .eq_ignore_ascii_case("invalidappregistration")
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_invalid_app_registration_from_message_only() {
        let value = serde_json::json!({
            "errorMessage": "Invalid app registration: client is not approved"
        });
        let code = extract_minecraft_error_code(&value).unwrap();
        assert!(is_invalid_app_registration(&code));
    }

    #[test]
    fn keeps_untrusted_minecraft_messages_out_of_error_codes() {
        let value = serde_json::json!({
            "errorMessage": "sensitive server text must not be displayed"
        });
        assert_eq!(extract_minecraft_error_code(&value), None);
    }

    #[test]
    fn maps_xsts_account_restrictions_without_conflating_age_and_playtime() {
        assert!(map_xsts_error(2148916236).contains("成年验证"));
        assert!(map_xsts_error(2148916237).contains("游玩时长"));
        assert!(map_xsts_error(2148916227).contains("封禁"));
        assert!(map_xsts_error(2148916229).contains("家长"));
        assert!(map_xsts_error(2148916234).contains("服务条款"));
    }

    #[test]
    fn only_active_official_textures_are_selected() {
        let inactive = ProfileTexture {
            state: Some("INACTIVE".to_string()),
            url: "https://textures.minecraft.net/texture/inactive".to_string(),
        };
        let active = ProfileTexture {
            state: Some("ACTIVE".to_string()),
            url: "http://textures.minecraft.net/texture/active".to_string(),
        };
        let untrusted = ProfileTexture {
            state: Some("ACTIVE".to_string()),
            url: "https://example.com/texture/active".to_string(),
        };
        assert_eq!(choose_texture_url(std::slice::from_ref(&inactive)), None);
        assert_eq!(
            choose_texture_url(&[inactive, active]).as_deref(),
            Some("https://textures.minecraft.net/texture/active")
        );
        assert_eq!(choose_texture_url(&[untrusted]), None);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct XboxLiveRequest<'a> {
    #[serde(rename = "Properties")]
    properties: XboxLiveProperties<'a>,
    #[serde(rename = "RelyingParty")]
    relying_party: &'a str,
    #[serde(rename = "TokenType")]
    token_type: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct XboxLiveProperties<'a> {
    #[serde(rename = "AuthMethod")]
    auth_method: &'a str,
    #[serde(rename = "SiteName")]
    site_name: &'a str,
    #[serde(rename = "RpsTicket")]
    rps_ticket: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct XstsRequest<'a> {
    #[serde(rename = "Properties")]
    properties: XstsProperties<'a>,
    #[serde(rename = "RelyingParty")]
    relying_party: &'a str,
    #[serde(rename = "TokenType")]
    token_type: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct XstsProperties<'a> {
    #[serde(rename = "SandboxId")]
    sandbox_id: &'a str,
    #[serde(rename = "UserTokens")]
    user_tokens: Vec<&'a str>,
}

#[derive(Deserialize)]
struct XboxTokenResponse {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: XboxDisplayClaims,
}

#[derive(Deserialize)]
struct XboxDisplayClaims {
    #[serde(default)]
    xui: Vec<XboxUserClaim>,
}

#[derive(Deserialize)]
struct XboxUserClaim {
    #[serde(default)]
    uhs: String,
    #[serde(default)]
    xid: String,
}

fn extract_xuid(claims: &[XboxUserClaim]) -> String {
    claims
        .iter()
        .find_map(|claim| (!claim.xid.trim().is_empty()).then(|| claim.xid.trim().to_string()))
        .unwrap_or_default()
}

#[derive(Deserialize)]
struct XstsErrorResponse {
    #[serde(rename = "XErr", default)]
    xerr: Option<u64>,
}

#[derive(Serialize)]
struct MinecraftLoginRequest {
    #[serde(rename = "identityToken")]
    identity_token: String,
}

#[derive(Deserialize)]
struct MinecraftLoginResponse {
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    expires_in: u64,
}

#[derive(Deserialize)]
struct EntitlementsResponse {
    #[serde(default)]
    items: Vec<EntitlementItem>,
}

#[derive(Deserialize)]
struct EntitlementItem {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize)]
struct ProfileResponse {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    skins: Vec<ProfileTexture>,
    #[serde(default)]
    capes: Vec<ProfileTexture>,
}

#[derive(Deserialize)]
struct ProfileTexture {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    url: String,
}

pub fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!(
            "LUMEN-Launcher/{}",
            option_env!("CARGO_PKG_VERSION").unwrap_or("0.6.0")
        ))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|_| "初始化 Microsoft 认证网络客户端失败".to_string())
}

fn map_transport_error(error: &reqwest::Error, service: &str) -> String {
    let reason = if error.is_timeout() {
        "请求超时"
    } else if error.is_connect() {
        "连接失败"
    } else if error.is_body() {
        "请求数据发送失败"
    } else if error.is_request() {
        "请求传输失败"
    } else {
        "网络错误"
    };
    format!("无法连接{service}，请检查网络后重试（{reason}）")
}

// Keep the URL crate available without adding a separate top-level dependency.
use oauth2::url;
