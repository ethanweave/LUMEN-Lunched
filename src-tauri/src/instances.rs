use crate::memory::{AUTOMATIC_MEMORY_MB, MANUAL_MEMORY_MAX_MB, MANUAL_MEMORY_MIN_MB};
use crate::vanilla::download::write_atomic_json;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA_VERSION: u32 = 1;
const INSTANCES_DIR: &str = "instances";
const STATE_FILE: &str = "launcher-state.json";
const CONFIG_FILE: &str = "instance.json";
const GAME_DIR_NAME: &str = "game";
const MAX_NAME_CHARS: usize = 48;
const MAX_VERSION_CHARS: usize = 64;
const MAX_JAVA_PATH_CHARS: usize = 1024;
const DEFAULT_MOD_LOADER: &str = "vanilla";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstanceInput {
    pub name: String,
    pub minecraft_version: String,
    pub memory_mb: u32,
    pub java_path: String,
    #[serde(default = "default_mod_loader")]
    pub mod_loader: String,
    #[serde(default)]
    pub mod_loader_version: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManagedInstance {
    pub id: String,
    pub name: String,
    pub minecraft_version: String,
    pub memory_mb: u32,
    pub java_path: String,
    pub mod_loader: String,
    pub mod_loader_version: String,
    pub game_directory: String,
    pub instance_directory: String,
    pub config_path: String,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LauncherState {
    pub instances: Vec<ManagedInstance>,
    pub selected_instance_id: Option<String>,
    pub load_issues: Vec<InstanceLoadIssue>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstanceLoadIssue {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstanceConfig {
    schema_version: u32,
    id: String,
    name: String,
    minecraft_version: String,
    memory_mb: u32,
    java_path: String,
    #[serde(default = "default_mod_loader")]
    mod_loader: String,
    #[serde(default)]
    mod_loader_version: String,
    game_directory: String,
    created_at: u64,
    updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedState {
    schema_version: u32,
    selected_instance_id: Option<String>,
}

pub struct InstanceManager {
    root: PathBuf,
    operation_lock: Mutex<()>,
}

impl InstanceManager {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            operation_lock: Mutex::new(()),
        }
    }

    pub fn launcher_state(&self) -> Result<LauncherState, String> {
        let _guard = self.acquire_lock()?;
        self.load_state_locked()
    }

    pub fn resolve_instance(&self, id: &str) -> Result<ManagedInstance, String> {
        let _guard = self.acquire_lock()?;
        validate_id(id)?;
        let current = self.load_state_locked()?;
        current
            .instances
            .into_iter()
            .find(|instance| instance.id == id)
            .ok_or_else(|| instance_not_found(id))
    }

    pub fn create_instance(&self, input: InstanceInput) -> Result<LauncherState, String> {
        let _guard = self.acquire_lock()?;
        let current = self.load_state_locked()?;
        let input = normalize_input(input)?;
        ensure_unique_name(&current.instances, &input.name, None)?;

        let updated_at = next_updated_at(&current)?;
        let id = self.generate_instance_id(updated_at)?;
        let config = InstanceConfig {
            schema_version: SCHEMA_VERSION,
            id: id.clone(),
            name: input.name,
            minecraft_version: input.minecraft_version,
            memory_mb: input.memory_mb,
            java_path: input.java_path,
            mod_loader: input.mod_loader,
            mod_loader_version: input.mod_loader_version,
            game_directory: GAME_DIR_NAME.to_string(),
            created_at: updated_at,
            updated_at,
        };
        let instance_dir = self.instance_directory(&id);

        if let Err(error) = self.materialize_instance(&config) {
            let _ = fs::remove_dir_all(&instance_dir);
            return Err(error);
        }

        if let Err(error) = self.write_state_locked(Some(&id)) {
            let _ = fs::remove_dir_all(&instance_dir);
            return Err(error);
        }

        self.load_state_locked()
    }

    pub fn update_instance(
        &self,
        id: String,
        input: InstanceInput,
    ) -> Result<LauncherState, String> {
        let _guard = self.acquire_lock()?;
        validate_id(&id)?;
        let current = self.load_state_locked()?;
        if !current.instances.iter().any(|instance| instance.id == id) {
            return Err(instance_not_found(&id));
        }

        let input = normalize_input(input)?;
        ensure_unique_name(&current.instances, &input.name, Some(&id))?;
        let mut config = self.read_instance_config(&id)?;
        config.name = input.name;
        config.minecraft_version = input.minecraft_version;
        config.memory_mb = input.memory_mb;
        config.java_path = input.java_path;
        config.mod_loader = input.mod_loader;
        config.mod_loader_version = input.mod_loader_version;
        config.updated_at = next_updated_at(&current)?;

        self.write_config_locked(&config)?;
        self.load_state_locked()
    }

    pub fn rename_instance(&self, id: String, name: String) -> Result<LauncherState, String> {
        let _guard = self.acquire_lock()?;
        validate_id(&id)?;
        let current = self.load_state_locked()?;
        if !current.instances.iter().any(|instance| instance.id == id) {
            return Err(instance_not_found(&id));
        }

        let name = normalize_name(&name)?;
        ensure_unique_name(&current.instances, &name, Some(&id))?;
        let mut config = self.read_instance_config(&id)?;
        config.name = name;
        config.updated_at = next_updated_at(&current)?;

        self.write_config_locked(&config)?;
        self.load_state_locked()
    }

    pub fn delete_instance(&self, id: String) -> Result<LauncherState, String> {
        let _guard = self.acquire_lock()?;
        validate_id(&id)?;
        let current = self.load_state_locked()?;
        if !current.instances.iter().any(|instance| instance.id == id) {
            return Err(instance_not_found(&id));
        }

        let instance_dir = self.instance_directory(&id);
        fs::remove_dir_all(&instance_dir)
            .map_err(|error| format!("删除实例目录 {} 失败：{error}", instance_dir.display()))?;

        let next_selection = if current.selected_instance_id.as_deref() == Some(id.as_str()) {
            current
                .instances
                .iter()
                .find(|instance| instance.id != id)
                .map(|instance| instance.id.clone())
        } else {
            current.selected_instance_id.clone()
        };
        self.write_state_locked(next_selection.as_deref())?;
        self.load_state_locked()
    }

    pub fn select_instance(&self, id: String) -> Result<LauncherState, String> {
        let _guard = self.acquire_lock()?;
        validate_id(&id)?;
        let current = self.load_state_locked()?;
        if !current.instances.iter().any(|instance| instance.id == id) {
            return Err(instance_not_found(&id));
        }

        self.write_state_locked(Some(&id))?;
        self.load_state_locked()
    }

    pub fn set_mod_loader_version(
        &self,
        id: &str,
        loader: &str,
        loader_version: &str,
    ) -> Result<LauncherState, String> {
        let _guard = self.acquire_lock()?;
        validate_id(id)?;
        let current = self.load_state_locked()?;
        if !current.instances.iter().any(|instance| instance.id == id) {
            return Err(instance_not_found(id));
        }
        let loader = normalize_mod_loader(loader)?;
        let loader_version = normalize_mod_loader_version(&loader, loader_version)?;
        let mut config = self.read_instance_config(id)?;
        if config.mod_loader != loader {
            return Err("安装的加载器类型与实例配置不一致".to_string());
        }
        config.mod_loader_version = loader_version;
        config.updated_at = next_updated_at(&current)?;
        self.write_config_locked(&config)?;
        self.load_state_locked()
    }

    fn acquire_lock(&self) -> Result<MutexGuard<'_, ()>, String> {
        self.operation_lock
            .lock()
            .map_err(|_| "实例存储锁暂时不可用，请重启启动器".to_string())
    }

    fn load_state_locked(&self) -> Result<LauncherState, String> {
        self.ensure_initialized()?;

        let (instances, load_issues) = self.load_instances()?;
        let persisted = self.read_state()?;
        let selected_is_valid = persisted
            .selected_instance_id
            .as_deref()
            .is_some_and(|selected| instances.iter().any(|instance| instance.id == selected));
        let selected_instance_id = if instances.is_empty() {
            None
        } else if selected_is_valid {
            persisted.selected_instance_id.clone()
        } else {
            instances.first().map(|instance| instance.id.clone())
        };

        if persisted.schema_version != SCHEMA_VERSION
            || persisted.selected_instance_id != selected_instance_id
        {
            self.write_state_locked(selected_instance_id.as_deref())?;
        }

        Ok(LauncherState {
            instances,
            selected_instance_id,
            load_issues,
        })
    }

    fn ensure_initialized(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|error| format!("创建启动器数据目录 {} 失败：{error}", self.root.display()))?;

        let instances_dir = self.instances_root();
        fs::create_dir_all(&instances_dir)
            .map_err(|error| format!("创建实例目录 {} 失败：{error}", instances_dir.display()))?;

        let state_path = self.state_path();
        if state_path.exists() {
            return Ok(());
        }

        // Existing instance directories are discovered by load_instances.
        // A fresh library starts empty instead of synthesizing demo instances.
        self.write_state_locked(None)
    }

    fn materialize_instance(&self, config: &InstanceConfig) -> Result<(), String> {
        let instance_dir = self.instance_directory(&config.id);
        let game_dir = instance_dir.join(GAME_DIR_NAME);
        for directory in [
            game_dir.clone(),
            game_dir.join("saves"),
            game_dir.join("mods"),
            game_dir.join("config"),
        ] {
            fs::create_dir_all(&directory)
                .map_err(|error| format!("创建实例目录 {} 失败：{error}", directory.display()))?;
        }
        write_atomic_json(&instance_dir.join(CONFIG_FILE), config)
    }

    fn load_instances(&self) -> Result<(Vec<ManagedInstance>, Vec<InstanceLoadIssue>), String> {
        let instances_dir = self.instances_root();
        let entries = fs::read_dir(&instances_dir)
            .map_err(|error| format!("读取实例目录 {} 失败：{error}", instances_dir.display()))?;
        let mut instances = Vec::new();
        let mut load_issues = Vec::new();
        let mut seen_names = HashSet::new();

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    load_issues.push(InstanceLoadIssue {
                        path: instances_dir.display().to_string(),
                        error: format!("读取实例目录项失败：{error}"),
                    });
                    continue;
                }
            };
            let file_type = entry
                .file_type()
                .map_err(|error| format!("读取目录项 {} 失败：{error}", entry.path().display()));
            let file_type = match file_type {
                Ok(file_type) => file_type,
                Err(error) => {
                    load_issues.push(InstanceLoadIssue {
                        path: entry.path().display().to_string(),
                        error,
                    });
                    continue;
                }
            };
            if !file_type.is_dir() {
                continue;
            }

            let config_path = entry.path().join(CONFIG_FILE);
            if !config_path.is_file() {
                continue;
            }

            let dir_id = entry.file_name().to_string_lossy().to_string();
            let config = match read_instance_config_at(&config_path) {
                Ok(config) => config,
                Err(error) => {
                    load_issues.push(InstanceLoadIssue {
                        path: config_path.display().to_string(),
                        error,
                    });
                    continue;
                }
            };
            if let Err(error) = validate_loaded_config(&config, &dir_id) {
                load_issues.push(InstanceLoadIssue {
                    path: config_path.display().to_string(),
                    error,
                });
                continue;
            }

            let game_dir = entry.path().join(GAME_DIR_NAME);
            let repair_result = (|| -> Result<(), String> {
                for directory in [
                    game_dir.clone(),
                    game_dir.join("saves"),
                    game_dir.join("mods"),
                    game_dir.join("config"),
                ] {
                    fs::create_dir_all(&directory).map_err(|error| {
                        format!("修复实例目录 {} 失败：{error}", directory.display())
                    })?;
                }
                Ok(())
            })();
            if let Err(error) = repair_result {
                load_issues.push(InstanceLoadIssue {
                    path: entry.path().display().to_string(),
                    error,
                });
                continue;
            }

            let normalized_name = config.name.to_lowercase();
            if !seen_names.insert(normalized_name) {
                load_issues.push(InstanceLoadIssue {
                    path: config_path.display().to_string(),
                    error: format!("实例配置名称重复：{}", config.name),
                });
                continue;
            }

            instances.push(ManagedInstance {
                id: config.id,
                name: config.name,
                minecraft_version: config.minecraft_version,
                memory_mb: config.memory_mb,
                java_path: config.java_path,
                mod_loader: config.mod_loader,
                mod_loader_version: config.mod_loader_version,
                game_directory: game_dir.display().to_string(),
                instance_directory: entry.path().display().to_string(),
                config_path: config_path.display().to_string(),
                created_at: config.created_at,
                updated_at: config.updated_at,
            });
        }

        instances.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| right.created_at.cmp(&left.created_at))
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok((instances, load_issues))
    }

    fn read_instance_config(&self, id: &str) -> Result<InstanceConfig, String> {
        let config_path = self.instance_directory(id).join(CONFIG_FILE);
        if !config_path.is_file() {
            return Err(instance_not_found(id));
        }
        let config = read_instance_config_at(&config_path)?;
        validate_loaded_config(&config, id)?;
        Ok(config)
    }

    fn write_config_locked(&self, config: &InstanceConfig) -> Result<(), String> {
        let instance_dir = self.instance_directory(&config.id);
        let game_dir = instance_dir.join(GAME_DIR_NAME);
        for directory in [
            game_dir.clone(),
            game_dir.join("saves"),
            game_dir.join("mods"),
            game_dir.join("config"),
        ] {
            fs::create_dir_all(&directory)
                .map_err(|error| format!("写入实例目录 {} 失败：{error}", directory.display()))?;
        }
        write_atomic_json(&instance_dir.join(CONFIG_FILE), config)
    }

    fn read_state(&self) -> Result<PersistedState, String> {
        let state_path = self.state_path();
        let content = fs::read_to_string(&state_path)
            .map_err(|error| format!("读取启动器状态 {} 失败：{error}", state_path.display()))?;
        let state: PersistedState = serde_json::from_str(&content)
            .map_err(|error| format!("启动器状态文件损坏（{}）：{error}", state_path.display()))?;
        if state.schema_version != SCHEMA_VERSION {
            return Err(format!("启动器状态版本不受支持：{}", state.schema_version));
        }
        if let Some(selected) = state.selected_instance_id.as_deref() {
            validate_id(selected)?;
        }
        Ok(state)
    }

    fn write_state_locked(&self, selected_instance_id: Option<&str>) -> Result<(), String> {
        if let Some(selected) = selected_instance_id {
            validate_id(selected)?;
        }
        let state = PersistedState {
            schema_version: SCHEMA_VERSION,
            selected_instance_id: selected_instance_id.map(str::to_string),
        };
        write_atomic_json(&self.state_path(), &state)
    }

    fn generate_instance_id(&self, timestamp: u64) -> Result<String, String> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("系统时间异常，无法创建实例：{error}"))?
            .as_nanos();
        let suffix = (nanos & 0xffff_ffff) as u32;
        for attempt in 0..256_u32 {
            let id = format!("instance-{timestamp:x}-{:x}", suffix.wrapping_add(attempt));
            if !self.instance_directory(&id).exists() {
                return Ok(id);
            }
        }
        Err("无法生成唯一实例标识，请稍后重试".to_string())
    }

    fn root(&self) -> &Path {
        &self.root
    }

    fn instances_root(&self) -> PathBuf {
        self.root().join(INSTANCES_DIR)
    }

    fn state_path(&self) -> PathBuf {
        self.root().join(STATE_FILE)
    }

    fn instance_directory(&self, id: &str) -> PathBuf {
        self.instances_root().join(id)
    }
}

fn normalize_input(input: InstanceInput) -> Result<InstanceInput, String> {
    let mod_loader = normalize_mod_loader(&input.mod_loader)?;
    Ok(InstanceInput {
        name: normalize_name(&input.name)?,
        minecraft_version: normalize_version(&input.minecraft_version)?,
        memory_mb: validate_memory(input.memory_mb)?,
        java_path: normalize_java_path(&input.java_path)?,
        mod_loader_version: normalize_mod_loader_version(&mod_loader, &input.mod_loader_version)?,
        mod_loader,
    })
}

fn default_mod_loader() -> String {
    DEFAULT_MOD_LOADER.to_string()
}

fn normalize_mod_loader(loader: &str) -> Result<String, String> {
    let normalized = loader.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "vanilla" | "fabric" | "quilt" | "forge" => Ok(normalized),
        _ => Err("模组加载器必须是 vanilla、fabric、quilt 或 forge".to_string()),
    }
}

fn normalize_mod_loader_version(loader: &str, version: &str) -> Result<String, String> {
    let normalized = version.trim();
    if loader == DEFAULT_MOD_LOADER {
        return Ok(String::new());
    }
    if normalized.chars().count() > MAX_VERSION_CHARS {
        return Err(format!("加载器版本不能超过 {MAX_VERSION_CHARS} 个字符"));
    }
    if normalized.chars().any(|character| {
        character.is_control()
            || !(character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_' | '+'))
    }) {
        return Err("加载器版本包含不支持的字符".to_string());
    }
    Ok(normalized.to_string())
}

fn normalize_name(name: &str) -> Result<String, String> {
    let normalized = name.trim();
    let char_count = normalized.chars().count();
    if char_count == 0 {
        return Err("实例名称不能为空".to_string());
    }
    if char_count > MAX_NAME_CHARS {
        return Err(format!("实例名称不能超过 {MAX_NAME_CHARS} 个字符"));
    }
    if normalized.chars().any(char::is_control) {
        return Err("实例名称不能包含控制字符".to_string());
    }
    Ok(normalized.to_string())
}

fn normalize_version(version: &str) -> Result<String, String> {
    let normalized = version.trim();
    let char_count = normalized.chars().count();
    if char_count == 0 {
        return Err("Minecraft 版本不能为空".to_string());
    }
    if char_count > MAX_VERSION_CHARS {
        return Err(format!("Minecraft 版本不能超过 {MAX_VERSION_CHARS} 个字符"));
    }
    if normalized
        .chars()
        .any(|character| character.is_control() || matches!(character, '/' | '\\'))
    {
        return Err("Minecraft 版本不能包含路径分隔符或控制字符".to_string());
    }
    Ok(normalized.to_string())
}

fn normalize_java_path(java_path: &str) -> Result<String, String> {
    let normalized = java_path.trim();
    if normalized.chars().count() > MAX_JAVA_PATH_CHARS {
        return Err(format!("Java 路径不能超过 {MAX_JAVA_PATH_CHARS} 个字符"));
    }
    if normalized.chars().any(char::is_control) {
        return Err("Java 路径不能包含控制字符".to_string());
    }
    Ok(normalized.to_string())
}

fn validate_memory(memory_mb: u32) -> Result<u32, String> {
    if memory_mb != AUTOMATIC_MEMORY_MB
        && !(MANUAL_MEMORY_MIN_MB..=MANUAL_MEMORY_MAX_MB).contains(&memory_mb)
    {
        return Err(format!(
            "内存分配必须为自动，或在 {MANUAL_MEMORY_MIN_MB} MB 到 {MANUAL_MEMORY_MAX_MB} MB 之间"
        ));
    }
    Ok(memory_mb)
}

fn validate_id(id: &str) -> Result<(), String> {
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !valid {
        return Err("实例标识无效".to_string());
    }
    Ok(())
}

fn validate_loaded_config(config: &InstanceConfig, directory_id: &str) -> Result<(), String> {
    if config.schema_version != SCHEMA_VERSION {
        return Err(format!(
            "实例配置版本不受支持：{}（{}）",
            config.schema_version, config.id
        ));
    }
    validate_id(&config.id)?;
    if config.id != directory_id {
        return Err(format!(
            "实例标识与目录名不一致：{} / {}",
            config.id, directory_id
        ));
    }
    normalize_name(&config.name)?;
    normalize_version(&config.minecraft_version)?;
    validate_memory(config.memory_mb)?;
    normalize_java_path(&config.java_path)?;
    let mod_loader = normalize_mod_loader(&config.mod_loader)?;
    normalize_mod_loader_version(&mod_loader, &config.mod_loader_version)?;
    if config.game_directory != GAME_DIR_NAME {
        return Err(format!(
            "实例 {} 的 gameDirectory 配置无效：{}",
            config.id, config.game_directory
        ));
    }
    Ok(())
}

fn ensure_unique_name(
    instances: &[ManagedInstance],
    name: &str,
    excluded_id: Option<&str>,
) -> Result<(), String> {
    let normalized = name.to_lowercase();
    let duplicate = instances.iter().any(|instance| {
        excluded_id != Some(instance.id.as_str()) && instance.name.to_lowercase() == normalized
    });
    if duplicate {
        return Err(format!("已存在名为「{name}」的实例，请换一个名称"));
    }
    Ok(())
}

fn read_instance_config_at(config_path: &Path) -> Result<InstanceConfig, String> {
    let content = fs::read_to_string(config_path)
        .map_err(|error| format!("读取实例配置 {} 失败：{error}", config_path.display()))?;
    serde_json::from_str(&content)
        .map_err(|error| format!("实例配置损坏（{}）：{error}", config_path.display()))
}

fn instance_not_found(id: &str) -> String {
    format!("实例「{id}」不存在或已被删除")
}

fn now_millis() -> Result<u64, String> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("系统时间异常，无法保存实例：{error}"))?
        .as_millis();
    u64::try_from(millis).map_err(|_| "系统时间超出可支持范围".to_string())
}

fn next_updated_at(current: &LauncherState) -> Result<u64, String> {
    let now = now_millis()?;
    let latest = current
        .instances
        .iter()
        .map(|instance| instance.updated_at)
        .max()
        .unwrap_or(0);
    Ok(now.max(latest.saturating_add(1)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    struct TestRoot {
        path: PathBuf,
    }

    impl TestRoot {
        fn new(label: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("clock")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "lumen-instance-tests-{label}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create test root");
            Self { path }
        }

        fn manager(&self) -> InstanceManager {
            InstanceManager::new(self.path.clone())
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn create_input(name: &str) -> InstanceInput {
        InstanceInput {
            name: name.to_string(),
            minecraft_version: "1.21.4".to_string(),
            memory_mb: 6144,
            java_path: r"C:\Program Files\Java\jdk-21\bin\java.exe".to_string(),
            mod_loader: "vanilla".to_string(),
            mod_loader_version: String::new(),
        }
    }

    #[test]
    fn initializes_with_an_empty_instance_library() {
        let root = TestRoot::new("empty");
        let manager = root.manager();
        let state = manager.launcher_state().expect("state");

        assert!(state.instances.is_empty());
        assert_eq!(state.selected_instance_id, None);
        assert!(root.path.join(INSTANCES_DIR).is_dir());

        let state_raw: Value = serde_json::from_str(
            &fs::read_to_string(root.path.join(STATE_FILE)).expect("read state"),
        )
        .expect("valid state json");
        assert!(state_raw["selectedInstanceId"].is_null());
        assert_eq!(state_raw["schemaVersion"], 1);
    }

    #[test]
    fn creates_persists_and_restores_instances_and_selection() {
        let root = TestRoot::new("create-persist");
        let (state, created_id) = {
            let manager = root.manager();
            manager.launcher_state().expect("initial state");
            let state = manager
                .create_instance(create_input("正式生存"))
                .expect("create instance");
            let created_id = state.instances[0].id.clone();
            (state, created_id)
        };

        assert_eq!(state.instances.len(), 1);
        let created = &state.instances[0];
        assert_eq!(created.name, "正式生存");
        assert_eq!(created.minecraft_version, "1.21.4");
        assert_eq!(created.memory_mb, 6144);
        assert_eq!(
            created.java_path,
            r"C:\Program Files\Java\jdk-21\bin\java.exe"
        );
        assert_eq!(
            state.selected_instance_id.as_deref(),
            Some(created.id.as_str())
        );
        assert!(validate_id(&created.id).is_ok());
        assert!(Path::new(&created.instance_directory).is_dir());
        assert!(Path::new(&created.game_directory).is_dir());
        assert!(Path::new(&created.config_path).is_file());
        assert!(Path::new(&created.instance_directory).ends_with(&created.id));
        assert!(state
            .instances
            .iter()
            .filter(|instance| instance.id != created.id)
            .all(|instance| instance.instance_directory != created.instance_directory));

        let restarted = root.manager();
        let restored = restarted.launcher_state().expect("restored state");
        assert_eq!(restored.instances.len(), 1);
        assert_eq!(
            restored.selected_instance_id.as_deref(),
            Some(created_id.as_str())
        );
        let restored_created = restored
            .instances
            .iter()
            .find(|instance| instance.id == created_id)
            .expect("created instance restored");
        assert_eq!(restored_created.name, "正式生存");
        assert_eq!(restored_created.memory_mb, 6144);
        assert_eq!(restored_created.minecraft_version, "1.21.4");

        let second = restarted
            .create_instance(create_input("对照实例"))
            .expect("create second instance");
        let second_id = second.instances[0].id.clone();
        assert_ne!(second_id, created_id);
        restarted
            .select_instance(created_id.clone())
            .expect("select first instance");
        let switched = root.manager().launcher_state().expect("state after switch");
        assert_eq!(
            switched.selected_instance_id.as_deref(),
            Some(created_id.as_str())
        );
    }

    #[test]
    fn accepts_automatic_memory_as_the_default_instance_setting() {
        let root = TestRoot::new("automatic-memory");
        let manager = root.manager();
        let mut input = create_input("自动内存");
        input.memory_mb = AUTOMATIC_MEMORY_MB;

        let state = manager
            .create_instance(input)
            .expect("automatic memory should be accepted");
        assert_eq!(state.instances[0].memory_mb, AUTOMATIC_MEMORY_MB);
    }

    #[test]
    fn updates_renames_and_rejects_invalid_inputs() {
        let root = TestRoot::new("update");
        let manager = root.manager();
        manager.launcher_state().expect("initial state");
        manager
            .create_instance(create_input("基础实例"))
            .expect("create existing instance");
        let target_id = manager
            .create_instance(InstanceInput {
                name: "待更新实例".to_string(),
                minecraft_version: "1.20.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "vanilla".to_string(),
                mod_loader_version: String::new(),
            })
            .expect("create target instance")
            .instances[0]
            .id
            .clone();

        let updated = manager
            .update_instance(
                target_id.clone(),
                InstanceInput {
                    name: "极光远行".to_string(),
                    minecraft_version: "1.21.5".to_string(),
                    memory_mb: 8192,
                    java_path: r"D:\Java\java.exe".to_string(),
                    mod_loader: "vanilla".to_string(),
                    mod_loader_version: String::new(),
                },
            )
            .expect("update instance");
        let frost = updated
            .instances
            .iter()
            .find(|instance| instance.id == target_id)
            .expect("updated instance");
        assert_eq!(frost.name, "极光远行");
        assert_eq!(frost.minecraft_version, "1.21.5");
        assert_eq!(frost.memory_mb, 8192);
        assert_eq!(frost.java_path, r"D:\Java\java.exe");

        let renamed = manager
            .rename_instance(target_id.clone(), "极光档案".to_string())
            .expect("rename instance");
        let frost = renamed
            .instances
            .iter()
            .find(|instance| instance.id == target_id)
            .expect("renamed instance");
        assert_eq!(frost.name, "极光档案");
        assert_eq!(frost.minecraft_version, "1.21.5");
        assert_eq!(frost.memory_mb, 8192);
        assert_eq!(frost.java_path, r"D:\Java\java.exe");

        let duplicate = manager
            .rename_instance(target_id.clone(), "基础实例".to_string())
            .expect_err("duplicate name rejected");
        assert!(duplicate.contains("已存在"));

        assert!(manager
            .select_instance("../escape".to_string())
            .expect_err("traversal id rejected")
            .contains("标识无效"));
        assert!(manager
            .update_instance(
                target_id.clone(),
                InstanceInput {
                    name: "有效名称".to_string(),
                    minecraft_version: "1.21/../x".to_string(),
                    memory_mb: 4096,
                    java_path: String::new(),
                    mod_loader: "vanilla".to_string(),
                    mod_loader_version: String::new(),
                },
            )
            .expect_err("invalid version rejected")
            .contains("路径分隔符"));
        assert!(manager
            .update_instance(
                target_id.clone(),
                InstanceInput {
                    name: "有效名称".to_string(),
                    minecraft_version: "1.21.4".to_string(),
                    memory_mb: 512,
                    java_path: String::new(),
                    mod_loader: "vanilla".to_string(),
                    mod_loader_version: String::new(),
                },
            )
            .expect_err("low memory rejected")
            .contains("内存分配"));
        assert!(manager
            .rename_instance(target_id.clone(), "  ".to_string())
            .expect_err("empty name rejected")
            .contains("不能为空"));
        assert!(manager
            .update_instance("missing".to_string(), create_input("不存在"))
            .expect_err("missing instance rejected")
            .contains("不存在"));

        let reloaded = root.manager().launcher_state().expect("reloaded state");
        let frost = reloaded
            .instances
            .iter()
            .find(|instance| instance.id == target_id)
            .expect("persisted update");
        assert_eq!(frost.name, "极光档案");
        assert_eq!(frost.minecraft_version, "1.21.5");
        assert_eq!(frost.memory_mb, 8192);
        assert_eq!(frost.java_path, r"D:\Java\java.exe");
    }

    #[test]
    fn deletes_current_instance_and_does_not_reseed_empty_storage() {
        let root = TestRoot::new("delete");
        let manager = root.manager();
        manager.launcher_state().expect("initial state");
        let first_id = manager
            .create_instance(create_input("第一实例"))
            .expect("create first")
            .instances[0]
            .id
            .clone();
        let second_id = manager
            .create_instance(create_input("第二实例"))
            .expect("create second")
            .instances[0]
            .id
            .clone();
        let state = manager
            .create_instance(create_input("第三实例"))
            .expect("create third");
        let third_id = state.instances[0].id.clone();
        let removed_dir = state.instances[0].instance_directory.clone();
        assert_eq!(
            state.selected_instance_id.as_deref(),
            Some(third_id.as_str())
        );

        let state = manager.delete_instance(third_id).expect("delete selected");
        assert_eq!(state.instances.len(), 2);
        assert_eq!(
            state.selected_instance_id.as_deref(),
            Some(second_id.as_str())
        );
        assert!(!Path::new(&removed_dir).exists());

        let state = manager.delete_instance(second_id).expect("delete second");
        assert_eq!(
            state.selected_instance_id.as_deref(),
            Some(first_id.as_str())
        );

        let state = manager.delete_instance(first_id).expect("delete last");
        assert!(state.instances.is_empty());
        assert_eq!(state.selected_instance_id, None);
        assert!(root.path.join(STATE_FILE).is_file());

        let restarted = root.manager().launcher_state().expect("restart empty");
        assert!(restarted.instances.is_empty());
        assert_eq!(restarted.selected_instance_id, None);

        let missing = manager
            .delete_instance("missing".to_string())
            .expect_err("missing delete rejected");
        assert!(missing.contains("不存在"));
    }

    #[test]
    fn persists_mod_loader_configuration_and_validates_values() {
        let root = TestRoot::new("mod-loader");
        let manager = root.manager();
        manager.launcher_state().expect("initial state");

        let state = manager
            .create_instance(InstanceInput {
                name: "Fabric 生存".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "fabric".to_string(),
                mod_loader_version: String::new(),
            })
            .expect("create fabric instance");
        let created = state.instances.first().expect("created");
        assert_eq!(created.mod_loader, "fabric");
        assert!(created.mod_loader_version.is_empty());

        let updated = manager
            .set_mod_loader_version(&created.id, "fabric", "0.16.14")
            .expect("set loader version");
        let updated = updated
            .instances
            .iter()
            .find(|instance| instance.id == created.id)
            .expect("updated instance");
        assert_eq!(updated.mod_loader_version, "0.16.14");

        let forge = manager
            .create_instance(InstanceInput {
                name: "Forge 冒险".to_string(),
                minecraft_version: "1.20.1".to_string(),
                memory_mb: 6144,
                java_path: String::new(),
                mod_loader: "forge".to_string(),
                mod_loader_version: "47.3.0".to_string(),
            })
            .expect("create forge instance");
        let forge = forge
            .instances
            .iter()
            .find(|instance| instance.name == "Forge 冒险")
            .expect("created forge instance");
        assert_eq!(forge.mod_loader, "forge");
        assert_eq!(forge.mod_loader_version, "47.3.0");

        let invalid = manager
            .create_instance(InstanceInput {
                name: "Bad Loader".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "neoforge".to_string(),
                mod_loader_version: String::new(),
            })
            .expect_err("unsupported loader rejected");
        assert!(invalid.contains("模组加载器"));

        let restarted = root.manager().launcher_state().expect("restart");
        let restored = restarted
            .instances
            .iter()
            .find(|instance| instance.id == created.id)
            .expect("restored fabric instance");
        assert_eq!(restored.mod_loader, "fabric");
        assert_eq!(restored.mod_loader_version, "0.16.14");
        let restored_forge = restarted
            .instances
            .iter()
            .find(|instance| instance.id == forge.id)
            .expect("restored forge instance");
        assert_eq!(restored_forge.mod_loader, "forge");
        assert_eq!(restored_forge.mod_loader_version, "47.3.0");
    }

    #[test]
    fn repairs_selection_and_reports_corrupt_instance_config() {
        let root = TestRoot::new("corrupt");
        let manager = root.manager();
        manager.launcher_state().expect("initial state");
        let existing_id = manager
            .create_instance(create_input("现有实例"))
            .expect("create existing instance")
            .instances[0]
            .id
            .clone();
        let healthy_id = manager
            .create_instance(create_input("第二健康实例"))
            .expect("create second healthy instance")
            .instances[0]
            .id
            .clone();
        fs::write(
            root.path.join(STATE_FILE),
            r#"{"schemaVersion":1,"selectedInstanceId":"ghost"}"#,
        )
        .expect("write invalid selection");

        let repaired = root.manager().launcher_state().expect("repair selection");
        assert_eq!(
            repaired.selected_instance_id.as_deref(),
            Some(healthy_id.as_str())
        );

        let broken_dir = root.path.join(INSTANCES_DIR).join("broken");
        fs::create_dir_all(&broken_dir).expect("create broken dir");
        let broken_path = broken_dir.join(CONFIG_FILE);
        let corrupt_bytes = b"{ not valid json";
        fs::write(&broken_path, corrupt_bytes).expect("write corrupt");

        let state = root
            .manager()
            .launcher_state()
            .expect("corrupt instance must not block healthy instances");
        assert_eq!(state.instances.len(), 2);
        assert!(state.instances.iter().any(|item| item.id == existing_id));
        assert!(state.instances.iter().any(|item| item.id == healthy_id));
        assert_eq!(
            state.selected_instance_id.as_deref(),
            Some(healthy_id.as_str())
        );
        assert_eq!(state.load_issues.len(), 1);
        assert_eq!(state.load_issues[0].path, broken_path.display().to_string());
        assert!(state.load_issues[0].error.contains("实例配置损坏"));
        assert_eq!(fs::read(&broken_path).unwrap(), corrupt_bytes);
        assert!(!broken_dir.join(GAME_DIR_NAME).exists());

        let updated = root
            .manager()
            .rename_instance(healthy_id.clone(), "仍可修改".to_string())
            .expect("healthy instance remains usable");
        assert!(updated
            .instances
            .iter()
            .any(|item| item.id == healthy_id && item.name == "仍可修改"));
        assert_eq!(fs::read(&broken_path).unwrap(), corrupt_bytes);
    }

    #[test]
    fn directory_repair_failure_is_isolated_without_modifying_broken_path() {
        let root = TestRoot::new("repair-failure");
        let manager = root.manager();
        manager.launcher_state().expect("initial state");
        let healthy = manager
            .create_instance(create_input("健康实例"))
            .expect("create healthy instance");
        let healthy_id = healthy.instances[0].id.clone();
        let broken = manager
            .create_instance(create_input("目录损坏实例"))
            .expect("create broken instance");
        let broken_id = broken.instances[0].id.clone();
        let broken_dir = PathBuf::from(&broken.instances[0].instance_directory);
        let broken_game_path = broken_dir.join(GAME_DIR_NAME);
        fs::remove_dir_all(&broken_game_path).expect("remove original game dir");
        let sentinel = b"not a directory";
        fs::write(&broken_game_path, sentinel).expect("replace game dir with file");

        let state = root
            .manager()
            .launcher_state()
            .expect("directory repair failure must not block healthy instances");

        assert_eq!(state.instances.len(), 1);
        assert_eq!(state.instances[0].id, healthy_id);
        assert_eq!(
            state.selected_instance_id.as_deref(),
            Some(healthy_id.as_str())
        );
        assert_eq!(state.load_issues.len(), 1);
        assert_eq!(state.load_issues[0].path, broken_dir.display().to_string());
        assert!(state.load_issues[0].error.contains("修复实例目录"));
        assert!(!state.instances.iter().any(|item| item.id == broken_id));
        assert_eq!(fs::read(&broken_game_path).unwrap(), sentinel);
    }

    #[cfg(windows)]
    #[test]
    fn failed_atomic_config_update_preserves_existing_instance_bytes() {
        use std::os::windows::fs::OpenOptionsExt;

        let root = TestRoot::new("atomic-config");
        let manager = root.manager();
        manager.launcher_state().expect("initial state");
        let created = manager
            .create_instance(create_input("原子写入"))
            .expect("create instance");
        let target = created.instances[0].clone();
        let original = fs::read(&target.config_path).expect("original config");
        let mut config = manager
            .read_instance_config(&target.id)
            .expect("read config before locking");
        config.name = "无法替换".to_string();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&target.config_path)
            .expect("lock config");

        let error = manager
            .write_config_locked(&config)
            .expect_err("locked destination must reject replacement");
        assert!(error.contains("保存"));
        drop(locked);

        assert_eq!(fs::read(&target.config_path).unwrap(), original);
        assert_eq!(root.manager().launcher_state().unwrap().instances.len(), 1);
        let leftover_temps = fs::read_dir(&target.instance_directory)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftover_temps, 0);
    }
}
