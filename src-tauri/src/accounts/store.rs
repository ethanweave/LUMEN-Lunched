use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(test)]
use std::sync::Mutex;

pub const KEYRING_SERVICE: &str = "com.lumen.launcher.microsoft";
const ACCOUNTS_DIR: &str = "accounts";
const ACCOUNTS_FILE: &str = "accounts.json";
const OAUTH_CONFIG_FILE: &str = "oauth-config.json";
const SCHEMA_VERSION: u32 = 1;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountMetadata {
    pub id: String,
    pub uuid: String,
    pub name: String,
    pub skin_url: Option<String>,
    pub cape_url: Option<String>,
    pub added_at: u64,
    pub last_authenticated_at: u64,
    pub last_profile_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PersistedAccounts {
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub active_account_id: Option<String>,
    #[serde(default)]
    pub accounts: Vec<AccountMetadata>,
}

impl Default for PersistedAccounts {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            active_account_id: None,
            accounts: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredOAuthConfig {
    client_id: String,
}

pub fn load_accounts(data_root: &Path) -> Result<PersistedAccounts, String> {
    let path = accounts_file(data_root);
    if !path.is_file() {
        return Ok(PersistedAccounts::default());
    }
    let content = fs::read_to_string(&path)
        .map_err(|error| format!("读取账号数据 {} 失败：{error}", path.display()))?;
    let mut store: PersistedAccounts = serde_json::from_str(&content)
        .map_err(|_| format!("账号数据文件损坏（{}），未读取任何凭据", path.display()))?;
    if store.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "账号数据版本不受支持：{}（{}）",
            store.schema_version,
            path.display()
        ));
    }
    for (index, account) in store.accounts.iter().enumerate() {
        if !is_valid_account_id(&account.id) || account.id != account.uuid {
            return Err(format!(
                "账号数据包含无效的 Minecraft UUID（第 {} 个账号）",
                index + 1
            ));
        }
    }
    if let Some(active) = store.active_account_id.as_deref() {
        if !store.accounts.iter().any(|account| account.id == active) {
            store.active_account_id = None;
        }
    }
    Ok(store)
}

pub fn save_accounts(data_root: &Path, store: &PersistedAccounts) -> Result<(), String> {
    let path = accounts_file(data_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("创建账号目录 {} 失败：{error}", parent.display()))?;
    }
    let mut value = store.clone();
    value.schema_version = SCHEMA_VERSION;
    write_json_atomic(&path, &value)
}

pub fn load_file_client_id(data_root: &Path) -> Result<Option<String>, String> {
    let path = oauth_config_file(data_root);
    if !path.is_file() {
        return Ok(None);
    }
    let content = fs::read_to_string(&path)
        .map_err(|error| format!("读取 OAuth 配置 {} 失败：{error}", path.display()))?;
    let config: StoredOAuthConfig = serde_json::from_str(&content)
        .map_err(|_| format!("OAuth 配置文件损坏：{}", path.display()))?;
    Ok(normalize_guid(&config.client_id))
}

pub fn save_file_client_id(data_root: &Path, client_id: &str) -> Result<String, String> {
    let normalized = normalize_guid(client_id).ok_or_else(|| {
        "Microsoft Client ID 必须是有效的 GUID（8-4-4-4-12 位十六进制）".to_string()
    })?;
    let path = oauth_config_file(data_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("创建账号目录 {} 失败：{error}", parent.display()))?;
    }
    write_json_atomic(
        &path,
        &StoredOAuthConfig {
            client_id: normalized.clone(),
        },
    )?;
    Ok(normalized)
}

pub fn normalize_guid(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.len() != 36 {
        return None;
    }
    let bytes = trimmed.as_bytes();
    for (index, byte) in bytes.iter().enumerate() {
        let is_hyphen_position = matches!(index, 8 | 13 | 18 | 23);
        if is_hyphen_position {
            if *byte != b'-' {
                return None;
            }
        } else if !byte.is_ascii_hexdigit() {
            return None;
        }
    }
    Some(trimmed.to_ascii_lowercase())
}

pub fn is_valid_account_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn normalize_account_id(raw: &str) -> Option<String> {
    let compact: String = raw
        .trim()
        .chars()
        .filter(|character| *character != '-')
        .collect::<String>()
        .to_ascii_lowercase();
    if is_valid_account_id(&compact) {
        Some(compact)
    } else {
        None
    }
}

pub fn accounts_file(data_root: &Path) -> PathBuf {
    data_root.join(ACCOUNTS_DIR).join(ACCOUNTS_FILE)
}

pub fn oauth_config_file(data_root: &Path) -> PathBuf {
    data_root.join(ACCOUNTS_DIR).join(OAUTH_CONFIG_FILE)
}

pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("无法写入无效路径 {}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("创建目录 {} 失败：{error}", parent.display()))?;
    let mut bytes =
        serde_json::to_vec_pretty(value).map_err(|error| format!("序列化数据失败：{error}"))?;
    bytes.push(b'\n');

    let temp_id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("data.json");
    let temp_path = parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        temp_id
    ));
    let mut file = match fs::File::create(&temp_path) {
        Ok(file) => file,
        Err(error) => {
            let _ = fs::remove_file(&temp_path);
            return Err(format!("写入 {} 失败：{error}", path.display()));
        }
    };
    if let Err(error) = file.write_all(&bytes) {
        drop(file);
        let _ = fs::remove_file(&temp_path);
        return Err(format!("写入 {} 失败：{error}", path.display()));
    }
    if let Err(error) = file.sync_all() {
        drop(file);
        let _ = fs::remove_file(&temp_path);
        return Err(format!("刷新 {} 写入失败：{error}", path.display()));
    }
    drop(file);
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("保存 {} 失败：{error}", path.display()));
    }
    Ok(())
}

pub trait SecretStore: Send + Sync {
    fn set(&self, account_id: &str, secret: &str) -> Result<(), String>;
    fn get(&self, account_id: &str) -> Result<Option<String>, String>;
    fn delete(&self, account_id: &str) -> Result<(), String>;
}

pub struct KeyringSecretStore {
    service: String,
}

impl KeyringSecretStore {
    pub fn new() -> Self {
        Self {
            service: KEYRING_SERVICE.to_string(),
        }
    }

    #[cfg(test)]
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, account_id: &str) -> Result<keyring::Entry, String> {
        if !is_valid_account_id(account_id) {
            return Err("Minecraft 账号标识无效，无法访问系统凭据库".to_string());
        }
        keyring::Entry::new(&self.service, account_id)
            .map_err(|_| "无法打开 Windows 凭据管理器".to_string())
    }
}

impl Default for KeyringSecretStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretStore for KeyringSecretStore {
    fn set(&self, account_id: &str, secret: &str) -> Result<(), String> {
        if secret.is_empty() {
            return Err("拒绝保存空的 Refresh Token".to_string());
        }
        self.entry(account_id)?
            .set_password(secret)
            .map_err(|_| "保存 Refresh Token 到 Windows 凭据管理器失败".to_string())
    }

    fn get(&self, account_id: &str) -> Result<Option<String>, String> {
        match self.entry(account_id)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("从 Windows 凭据管理器读取 Refresh Token 失败".to_string()),
        }
    }

    fn delete(&self, account_id: &str) -> Result<(), String> {
        match self.entry(account_id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("从 Windows 凭据管理器删除 Refresh Token 失败".to_string()),
        }
    }
}

#[cfg(test)]
pub struct MemorySecretStore {
    entries: Mutex<HashMap<String, String>>,
}

#[cfg(test)]
impl MemorySecretStore {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub fn contains(&self, account_id: &str) -> bool {
        self.entries
            .lock()
            .map(|entries| entries.contains_key(account_id))
            .unwrap_or(false)
    }
}

#[cfg(test)]
impl SecretStore for MemorySecretStore {
    fn set(&self, account_id: &str, secret: &str) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|_| "测试凭据库锁失败".to_string())?
            .insert(account_id.to_string(), secret.to_string());
        Ok(())
    }

    fn get(&self, account_id: &str) -> Result<Option<String>, String> {
        Ok(self
            .entries
            .lock()
            .map_err(|_| "测试凭据库锁失败".to_string())?
            .get(account_id)
            .cloned())
    }

    fn delete(&self, account_id: &str) -> Result<(), String> {
        self.entries
            .lock()
            .map_err(|_| "测试凭据库锁失败".to_string())?
            .remove(account_id);
        Ok(())
    }
}
