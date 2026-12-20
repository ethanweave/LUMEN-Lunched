use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA_VERSION: u32 = 1;
const INSTANCES_DIR: &str = "instances";
const STATE_FILE: &str = "launcher-state.json";
const CONFIG_FILE: &str = "instance.json";
const GAME_DIR_NAME: &str = "game";
const DEFAULT_MEMORY_MB: u32 = 4096;
const MIN_MEMORY_MB: u32 = 1024;
const MAX_MEMORY_MB: u32 = 32768;
const MAX_NAME_CHARS: usize = 48;
const MAX_VERSION_CHARS: usize = 64;
const MAX_JAVA_PATH_CHARS: usize = 1024;
const DEFAULT_MOD_LOADER: &str = "vanilla";

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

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

        let instances = self.load_instances()?;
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

        let has_entries = fs::read_dir(&instances_dir)
            .map_err(|error| format!("读取实例目录 {} 失败：{error}", instances_dir.display()))?
            .next()
            .is_some();

        if has_entries {
            return self.write_state_locked(None);
        }

        self.seed_default_instances()?;
        self.write_state_locked(Some("twilight-vale"))
    }

    fn seed_default_instances(&self) -> Result<(), String> {
        let now = now_millis()?;
        let seeds = [
            (
                "twilight-vale",
                "暮光山谷",
                "1.21.1",
                now.saturating_sub(4000),
                now,
            ),
            (
                "frostspine",
                "霜脊雪原",
                "1.21.4",
                now.saturating_sub(3000),
                now.saturating_sub(1000),
            ),
            (
                "emberlands",
                "赤岩原野",
                "1.20.6",
                now.saturating_sub(2000),
                now.saturating_sub(2000),
            ),
        ];

        let mut created_directories = Vec::new();
        for (id, name, version, created_at, updated_at) in seeds {
            let config = InstanceConfig {
                schema_version: SCHEMA_VERSION,
                id: id.to_string(),
                name: name.to_string(),
                minecraft_version: version.to_string(),
                memory_mb: DEFAULT_MEMORY_MB,
                java_path: String::new(),
                mod_loader: DEFAULT_MOD_LOADER.to_string(),
                mod_loader_version: String::new(),
                game_directory: GAME_DIR_NAME.to_string(),
                created_at,
                updated_at,
            };
            if let Err(error) = self.materialize_instance(&config) {
                for directory in created_directories {
                    let _ = fs::remove_dir_all(directory);
                }
                return Err(error);
            }
            created_directories.push(self.instance_directory(id));
        }
        Ok(())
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
        write_json_atomic(&instance_dir.join(CONFIG_FILE), config)
    }

    fn load_instances(&self) -> Result<Vec<ManagedInstance>, String> {
        let instances_dir = self.instances_root();
        let entries = fs::read_dir(&instances_dir)
            .map_err(|error| format!("读取实例目录 {} 失败：{error}", instances_dir.display()))?;
        let mut instances = Vec::new();
        let mut seen_names = HashSet::new();

        for entry in entries {
            let entry = entry.map_err(|error| {
                format!("遍历实例目录 {} 失败：{error}", instances_dir.display())
            })?;
            let file_type = entry
                .file_type()
                .map_err(|error| format!("读取目录项 {} 失败：{error}", entry.path().display()))?;
            if !file_type.is_dir() {
                continue;
            }

            let config_path = entry.path().join(CONFIG_FILE);
            if !config_path.is_file() {
                continue;
            }

            let dir_id = entry.file_name().to_string_lossy().to_string();
            let config = read_instance_config_at(&config_path)?;
            validate_loaded_config(&config, &dir_id)?;

            let normalized_name = config.name.to_lowercase();
            if !seen_names.insert(normalized_name) {
                return Err(format!(
                    "实例配置名称重复：{}（{}）",
                    config.name,
                    config_path.display()
                ));
            }

            let game_dir = entry.path().join(GAME_DIR_NAME);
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
        Ok(instances)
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
        write_json_atomic(&instance_dir.join(CONFIG_FILE), config)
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
        write_json_atomic(&self.state_path(), &state)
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
    if !(MIN_MEMORY_MB..=MAX_MEMORY_MB).contains(&memory_mb) {
        return Err(format!(
            "内存分配必须在 {MIN_MEMORY_MB} MB 到 {MAX_MEMORY_MB} MB 之间"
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

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("无法写入无效路径 {}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("创建目录 {} 失败：{error}", parent.display()))?;

    let mut bytes =
        serde_json::to_vec_pretty(value).map_err(|error| format!("序列化配置失败：{error}"))?;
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

    if let Err(error) = fs::write(&temp_path, bytes) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("写入 {} 失败：{error}", path.display()));
    }

    if path.exists() {
        if let Err(error) = fs::remove_file(path) {
            let _ = fs::remove_file(&temp_path);
            return Err(format!("更新 {} 失败：{error}", path.display()));
        }
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("保存 {} 失败：{error}", path.display()));
    }
    Ok(())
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
    fn initializes_seed_instances_with_independent_storage() {
        let root = TestRoot::new("seeds");
        let manager = root.manager();
        let state = manager.launcher_state().expect("state");

        assert_eq!(state.instances.len(), 3);
        let ids: Vec<&str> = state
            .instances
            .iter()
            .map(|instance| instance.id.as_str())
            .collect();
        assert_eq!(ids, vec!["twilight-vale", "frostspine", "emberlands"]);
        assert_eq!(state.selected_instance_id.as_deref(), Some("twilight-vale"));

        let versions = ["1.21.1", "1.21.4", "1.20.6"];
        for (instance, expected_version) in state.instances.iter().zip(versions) {
            assert_eq!(instance.minecraft_version, expected_version);
            assert_eq!(instance.memory_mb, DEFAULT_MEMORY_MB);
            assert!(instance.java_path.is_empty());
            assert!(Path::new(&instance.game_directory).is_dir());
            assert!(Path::new(&instance.game_directory).join("saves").is_dir());
            assert!(Path::new(&instance.instance_directory).is_dir());
            assert!(Path::new(&instance.config_path).is_file());
            assert_ne!(
                Path::new(&instance.game_directory),
                root.path.join("instances").join("game")
            );

            let raw: Value = serde_json::from_str(
                &fs::read_to_string(&instance.config_path).expect("read config"),
            )
            .expect("valid config json");
            assert_eq!(raw["schemaVersion"], 1);
            assert_eq!(raw["id"], instance.id);
            assert_eq!(raw["gameDirectory"], "game");
            assert_eq!(raw["memoryMb"], DEFAULT_MEMORY_MB);
        }

        let state_raw: Value = serde_json::from_str(
            &fs::read_to_string(root.path.join(STATE_FILE)).expect("read state"),
        )
        .expect("valid state json");
        assert_eq!(state_raw["selectedInstanceId"], "twilight-vale");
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

        assert_eq!(state.instances.len(), 4);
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
        assert_eq!(restored.instances.len(), 4);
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

        restarted
            .select_instance("frostspine".to_string())
            .expect("select frostspine");
        let switched = root.manager().launcher_state().expect("state after switch");
        assert_eq!(switched.selected_instance_id.as_deref(), Some("frostspine"));
    }

    #[test]
    fn updates_renames_and_rejects_invalid_inputs() {
        let root = TestRoot::new("update");
        let manager = root.manager();
        manager.launcher_state().expect("initial state");

        let updated = manager
            .update_instance(
                "frostspine".to_string(),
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
            .find(|instance| instance.id == "frostspine")
            .expect("updated instance");
        assert_eq!(frost.name, "极光远行");
        assert_eq!(frost.minecraft_version, "1.21.5");
        assert_eq!(frost.memory_mb, 8192);
        assert_eq!(frost.java_path, r"D:\Java\java.exe");

        let renamed = manager
            .rename_instance("frostspine".to_string(), "极光档案".to_string())
            .expect("rename instance");
        let frost = renamed
            .instances
            .iter()
            .find(|instance| instance.id == "frostspine")
            .expect("renamed instance");
        assert_eq!(frost.name, "极光档案");
        assert_eq!(frost.minecraft_version, "1.21.5");
        assert_eq!(frost.memory_mb, 8192);
        assert_eq!(frost.java_path, r"D:\Java\java.exe");

        let duplicate = manager
            .rename_instance("frostspine".to_string(), "暮光山谷".to_string())
            .expect_err("duplicate name rejected");
        assert!(duplicate.contains("已存在"));

        assert!(manager
            .select_instance("../escape".to_string())
            .expect_err("traversal id rejected")
            .contains("标识无效"));
        assert!(manager
            .update_instance(
                "frostspine".to_string(),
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
                "frostspine".to_string(),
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
            .rename_instance("frostspine".to_string(), "  ".to_string())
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
            .find(|instance| instance.id == "frostspine")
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
        let initial = manager.launcher_state().expect("initial state");
        let twilight_dir = initial
            .instances
            .iter()
            .find(|instance| instance.id == "twilight-vale")
            .expect("twilight")
            .instance_directory
            .clone();

        let state = manager
            .delete_instance("twilight-vale".to_string())
            .expect("delete selected");
        assert_eq!(state.instances.len(), 2);
        assert_eq!(state.selected_instance_id.as_deref(), Some("frostspine"));
        assert!(!Path::new(&twilight_dir).exists());

        let state = manager
            .delete_instance("frostspine".to_string())
            .expect("delete second");
        assert_eq!(state.selected_instance_id.as_deref(), Some("emberlands"));

        let state = manager
            .delete_instance("emberlands".to_string())
            .expect("delete last");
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
        fs::write(
            root.path.join(STATE_FILE),
            r#"{"schemaVersion":1,"selectedInstanceId":"ghost"}"#,
        )
        .expect("write invalid selection");

        let repaired = root.manager().launcher_state().expect("repair selection");
        assert_eq!(
            repaired.selected_instance_id.as_deref(),
            Some("twilight-vale")
        );

        let broken_dir = root.path.join(INSTANCES_DIR).join("broken");
        fs::create_dir_all(&broken_dir).expect("create broken dir");
        fs::write(broken_dir.join(CONFIG_FILE), "{ not valid json").expect("write corrupt");
        let error = root
            .manager()
            .launcher_state()
            .expect_err("corrupt config should fail");
        assert!(error.contains("实例配置损坏"));
    }
}
