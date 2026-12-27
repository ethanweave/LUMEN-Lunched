use crate::vanilla::download::{
    fetch_bytes_with_retry, file_matches, normalize_sha1, now_millis, safe_join,
    safe_relative_path, storage_segment, validate_version_id, write_atomic_bytes, FileKind,
    FileTask,
};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const DEFAULT_LIBRARY_BASE: &str = "https://libraries.minecraft.net/";
const ASSET_OBJECT_BASE: &str = "https://resources.download.minecraft.net";
const MANIFEST_TTL_MS: u64 = 6 * 60 * 60 * 1000;
const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VanillaVersionSummary {
    pub id: String,
    #[serde(rename = "type")]
    pub version_type: String,
    pub release_time: String,
    pub time: String,
    pub sha1: String,
    pub compliance_level: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VanillaManifest {
    pub latest_release: String,
    pub latest_snapshot: String,
    pub versions: Vec<VanillaVersionSummary>,
    pub fetched_at: u64,
    pub from_cache: bool,
}

#[derive(Debug, Clone)]
pub struct ManifestEntry {
    pub summary: VanillaVersionSummary,
    pub url: String,
}

#[derive(Debug, Clone)]
pub struct LoadedManifest {
    pub latest_release: String,
    pub latest_snapshot: String,
    pub entries: Vec<ManifestEntry>,
    pub fetched_at: u64,
    pub from_cache: bool,
}

impl LoadedManifest {
    pub fn public(&self) -> VanillaManifest {
        VanillaManifest {
            latest_release: self.latest_release.clone(),
            latest_snapshot: self.latest_snapshot.clone(),
            versions: self
                .entries
                .iter()
                .map(|entry| entry.summary.clone())
                .collect(),
            fetched_at: self.fetched_at,
            from_cache: self.from_cache,
        }
    }

    pub fn entry(&self, id: &str) -> Option<&ManifestEntry> {
        self.entries.iter().find(|entry| entry.summary.id == id)
    }
}

#[derive(Debug, Deserialize)]
struct RawManifest {
    latest: RawLatest,
    versions: Vec<RawManifestVersion>,
}

#[derive(Debug, Deserialize)]
struct RawLatest {
    release: String,
    snapshot: String,
}

#[derive(Debug, Deserialize)]
struct RawManifestVersion {
    id: String,
    #[serde(rename = "type")]
    version_type: String,
    url: String,
    #[serde(default)]
    time: String,
    #[serde(rename = "releaseTime", default)]
    release_time: String,
    #[serde(default)]
    sha1: String,
    #[serde(rename = "complianceLevel", default)]
    compliance_level: u32,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestMeta {
    schema_version: u32,
    fetched_at: u64,
}

fn parse_manifest_bytes(
    bytes: &[u8],
    fetched_at: u64,
    from_cache: bool,
) -> Result<LoadedManifest, String> {
    let raw: RawManifest = serde_json::from_slice(bytes)
        .map_err(|error| format!("Mojang 版本清单格式无效：{error}"))?;
    if raw.latest.release.trim().is_empty() || raw.latest.snapshot.trim().is_empty() {
        return Err("Mojang 版本清单缺少 latest 版本信息".to_string());
    }
    let mut entries = Vec::with_capacity(raw.versions.len());
    for version in raw.versions {
        validate_version_id(&version.id)?;
        let sha1 = normalize_sha1(&version.sha1)?;
        if version.url.trim().is_empty() {
            return Err(format!("版本 {} 缺少 JSON 下载地址", version.id));
        }
        entries.push(ManifestEntry {
            summary: VanillaVersionSummary {
                id: version.id,
                version_type: version.version_type,
                release_time: version.release_time,
                time: version.time,
                sha1,
                compliance_level: version.compliance_level,
            },
            url: version.url,
        });
    }
    if entries.is_empty() {
        return Err("Mojang 版本清单没有返回任何版本".to_string());
    }
    Ok(LoadedManifest {
        latest_release: raw.latest.release,
        latest_snapshot: raw.latest.snapshot,
        entries,
        fetched_at,
        from_cache,
    })
}

fn read_manifest_meta(path: &Path) -> Option<ManifestMeta> {
    let bytes = fs::read(path).ok()?;
    let meta: ManifestMeta = serde_json::from_slice(&bytes).ok()?;
    (meta.schema_version == SCHEMA_VERSION).then_some(meta)
}

pub async fn load_manifest(
    shared_root: &Path,
    client: &Client,
    refresh: bool,
    cancel: &AtomicBool,
) -> Result<LoadedManifest, String> {
    let manifest_dir = shared_root.join("manifest");
    let manifest_path = manifest_dir.join("version_manifest_v2.json");
    let meta_path = manifest_dir.join("manifest-meta.json");
    let now = now_millis();

    if !refresh {
        if let (Ok(bytes), Some(meta)) = (fs::read(&manifest_path), read_manifest_meta(&meta_path))
        {
            let is_fresh = now.saturating_sub(meta.fetched_at) < MANIFEST_TTL_MS;
            if let Ok(parsed) = parse_manifest_bytes(&bytes, meta.fetched_at, true) {
                if is_fresh {
                    return Ok(parsed);
                }
            }
        }
    }

    match fetch_bytes_with_retry(client, MANIFEST_URL, None, cancel).await {
        Ok(bytes) => {
            let parsed = parse_manifest_bytes(&bytes, now, false)?;
            write_atomic_bytes(&manifest_path, &bytes)?;
            let meta = ManifestMeta {
                schema_version: SCHEMA_VERSION,
                fetched_at: now,
            };
            let mut meta_bytes = serde_json::to_vec_pretty(&meta)
                .map_err(|error| format!("序列化清单元数据失败：{error}"))?;
            meta_bytes.push(b'\n');
            write_atomic_bytes(&meta_path, &meta_bytes)?;
            Ok(parsed)
        }
        Err(error) if !refresh => {
            if let (Ok(bytes), Some(meta)) =
                (fs::read(&manifest_path), read_manifest_meta(&meta_path))
            {
                if let Ok(parsed) = parse_manifest_bytes(&bytes, meta.fetched_at, true) {
                    return Ok(parsed);
                }
            }
            Err(format!("获取 Mojang 版本清单失败：{error:?}"))
        }
        Err(error) => Err(format!("刷新 Mojang 版本清单失败：{error:?}")),
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DownloadInfo {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndexRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    #[allow(dead_code)]
    pub total_size: u64,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct LibraryDownloads {
    #[serde(default)]
    pub artifact: Option<DownloadInfo>,
    #[serde(default)]
    pub classifiers: Option<HashMap<String, DownloadInfo>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ExtractRules {
    #[serde(default)]
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Library {
    pub name: String,
    #[serde(default)]
    pub downloads: Option<LibraryDownloads>,
    #[serde(default)]
    pub natives: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub rules: Option<Vec<Rule>>,
    #[serde(default)]
    pub extract: Option<ExtractRules>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub os: Option<OsRule>,
    #[serde(default)]
    pub features: Option<HashMap<String, bool>>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct OsRule {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub arch: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct VersionFields {
    #[serde(default)]
    id: String,
    #[serde(rename = "type", default)]
    version_type: String,
    #[serde(default)]
    main_class: Option<String>,
    #[serde(default)]
    assets: Option<String>,
    #[serde(default)]
    asset_index: Option<AssetIndexRef>,
    #[serde(default)]
    downloads: HashMap<String, DownloadInfo>,
    #[serde(default)]
    libraries: Vec<Library>,
}

#[derive(Debug, Clone)]
pub struct ResolvedVersion {
    pub id: String,
    pub version_type: String,
    #[allow(dead_code)]
    pub main_class: Option<String>,
    #[allow(dead_code)]
    pub assets: Option<String>,
    pub asset_index: Option<AssetIndexRef>,
    pub client: Option<DownloadInfo>,
    pub libraries: Vec<Library>,
    pub raw: Value,
}

pub(crate) fn merge_library_arrays(
    parent: &[Value],
    child: &[Value],
) -> Result<Vec<Value>, String> {
    let mut child_groups: Vec<(String, Vec<Value>)> = Vec::new();
    let mut child_positions: HashMap<String, usize> = HashMap::new();
    for value in child {
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "版本 JSON 的 libraries 项缺少 name".to_string())?;
        let key = library_merge_key(name);
        if let Some(index) = child_positions.get(&key).copied() {
            child_groups[index].1.push(value.clone());
        } else {
            child_positions.insert(key.clone(), child_groups.len());
            child_groups.push((key, vec![value.clone()]));
        }
    }

    let mut merged = Vec::with_capacity(parent.len() + child.len());
    let mut matched = HashSet::new();
    for value in parent {
        let name = value
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "版本 JSON 的 libraries 项缺少 name".to_string())?;
        let key = library_merge_key(name);
        if let Some(index) = child_positions.get(&key).copied() {
            if matched.insert(key) {
                merged.extend(child_groups[index].1.iter().cloned());
            }
        } else {
            merged.push(value.clone());
        }
    }
    for (key, group) in child_groups {
        if !matched.contains(&key) {
            merged.extend(group);
        }
    }
    Ok(merged)
}

pub(crate) fn library_merge_key(raw: &str) -> String {
    let trimmed = raw.trim();
    let (coordinate, extension) = trimmed
        .split_once('@')
        .map(|(coordinate, extension)| {
            let extension = extension.trim();
            (
                coordinate,
                if extension.is_empty() {
                    "jar"
                } else {
                    extension
                },
            )
        })
        .unwrap_or((trimmed, "jar"));
    let parts = coordinate.split(':').collect::<Vec<_>>();
    if parts.len() == 3 || parts.len() == 4 {
        return format!(
            "{}:{}:{}@{extension}",
            parts[0],
            parts[1],
            parts.get(3).copied().unwrap_or_default()
        );
    }
    trimmed.to_string()
}

fn merge_arguments(parent: &Value, child: &Value) -> Value {
    match (parent.as_object(), child.as_object()) {
        (Some(parent_object), Some(child_object)) => {
            let mut merged = parent_object.clone();
            for (key, child_value) in child_object {
                if let Some(parent_value) = merged.get(key) {
                    if let (Some(parent_array), Some(child_array)) =
                        (parent_value.as_array(), child_value.as_array())
                    {
                        let mut combined = parent_array.clone();
                        combined.extend(child_array.iter().cloned());
                        merged.insert(key.clone(), Value::Array(combined));
                        continue;
                    }
                }
                merged.insert(key.clone(), child_value.clone());
            }
            Value::Object(merged)
        }
        _ => child.clone(),
    }
}

fn merge_download_maps(parent: &Value, child: &Value) -> Value {
    match (parent.as_object(), child.as_object()) {
        (Some(parent_object), Some(child_object)) => {
            let mut merged = parent_object.clone();
            for (key, value) in child_object {
                merged.insert(key.clone(), value.clone());
            }
            Value::Object(merged)
        }
        _ => child.clone(),
    }
}

pub(crate) fn merge_version_values(parent: Value, child: Value) -> Result<Value, String> {
    let parent_object = parent
        .as_object()
        .ok_or_else(|| "父版本 JSON 顶层不是对象".to_string())?;
    let child_object = child
        .as_object()
        .ok_or_else(|| "子版本 JSON 顶层不是对象".to_string())?;
    let mut merged: Map<String, Value> = parent_object.clone();

    for (key, value) in child_object {
        match key.as_str() {
            "inheritsFrom" => {}
            "libraries" => {
                let parent_libraries = parent_object
                    .get("libraries")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let child_libraries = value
                    .as_array()
                    .ok_or_else(|| "版本 JSON 的 libraries 必须是数组".to_string())?;
                let libraries = merge_library_arrays(parent_libraries, child_libraries)?;
                merged.insert("libraries".to_string(), Value::Array(libraries));
            }
            "arguments" => {
                let arguments = match parent_object.get("arguments") {
                    Some(parent_arguments) => merge_arguments(parent_arguments, value),
                    None => value.clone(),
                };
                merged.insert("arguments".to_string(), arguments);
            }
            "downloads" => {
                let downloads = match parent_object.get("downloads") {
                    Some(parent_downloads) => merge_download_maps(parent_downloads, value),
                    None => value.clone(),
                };
                merged.insert("downloads".to_string(), downloads);
            }
            _ => {
                merged.insert(key.clone(), value.clone());
            }
        }
    }
    Ok(Value::Object(merged))
}

fn version_cache_path(shared_root: &Path, id: &str) -> Result<PathBuf, String> {
    let id = validate_version_id(id)?;
    let storage = storage_segment(&id);
    Ok(shared_root
        .join("versions")
        .join(&storage)
        .join(format!("{storage}.json")))
}

async fn load_version_value(
    client: &Client,
    shared_root: &Path,
    entry: &ManifestEntry,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let cache_path = version_cache_path(shared_root, &entry.summary.id)?;
    let expected = normalize_sha1(&entry.summary.sha1)?;
    let bytes = if cache_path.is_file() && file_matches(&cache_path, &expected) {
        fs::read(&cache_path)
            .map_err(|error| format!("读取版本缓存 {} 失败：{error}", cache_path.display()))?
    } else {
        let bytes = fetch_bytes_with_retry(client, &entry.url, Some(&expected), cancel)
            .await
            .map_err(|error| format!("获取版本 JSON {} 失败：{error:?}", entry.summary.id))?;
        write_atomic_bytes(&cache_path, &bytes)?;
        bytes
    };
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("解析版本 JSON {} 失败：{error}", entry.summary.id))?;
    if !value.is_object() {
        return Err(format!("版本 JSON {} 顶层不是对象", entry.summary.id));
    }
    Ok(value)
}

pub async fn fetch_resolved_version(
    client: &Client,
    shared_root: &Path,
    manifest: &LoadedManifest,
    version_id: &str,
    cancel: &AtomicBool,
) -> Result<ResolvedVersion, String> {
    let requested_id = validate_version_id(version_id)?;
    let mut chain: Vec<Value> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    let mut current_id = Some(requested_id.clone());

    while let Some(id) = current_id {
        if !visited.insert(id.clone()) {
            return Err(format!("版本继承关系出现循环：{id}"));
        }
        if chain.len() >= 16 {
            return Err("版本继承链超过 16 层，拒绝继续解析".to_string());
        }
        let entry = manifest
            .entry(&id)
            .ok_or_else(|| format!("版本清单中找不到「{id}」，无法解析继承关系"))?;
        let value = load_version_value(client, shared_root, entry, cancel).await?;
        let object = value
            .as_object()
            .ok_or_else(|| format!("版本 JSON {id} 顶层不是对象"))?;
        let json_id = object
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("版本 JSON {id} 缺少 id 字段"))?;
        if json_id != id {
            return Err(format!(
                "版本 JSON 的 id 与清单不一致：期望 {id}，实际 {json_id}"
            ));
        }
        let parent_id = object
            .get("inheritsFrom")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|parent| !parent.is_empty())
            .map(str::to_string);
        chain.push(value);
        current_id = parent_id;
    }

    let mut merged: Option<Value> = None;
    for value in chain.into_iter().rev() {
        merged = Some(match merged {
            Some(parent) => merge_version_values(parent, value)?,
            None => value,
        });
    }
    let mut resolved = merged.ok_or_else(|| "版本继承链为空".to_string())?;
    let resolved_object = resolved
        .as_object_mut()
        .ok_or_else(|| "合并后的版本 JSON 顶层不是对象".to_string())?;
    resolved_object.remove("inheritsFrom");
    resolved_object.insert("id".to_string(), Value::String(requested_id.clone()));

    let fields: VersionFields = serde_json::from_value(resolved.clone())
        .map_err(|error| format!("解析版本 JSON 字段失败：{error}"))?;
    if fields.id != requested_id {
        return Err(format!("合并后的版本 id 不正确：{}", fields.id));
    }
    let version_type = if fields.version_type.is_empty() {
        manifest
            .entry(&requested_id)
            .map(|entry| entry.summary.version_type.clone())
            .unwrap_or_default()
    } else {
        fields.version_type
    };

    Ok(ResolvedVersion {
        id: requested_id,
        version_type,
        main_class: fields.main_class,
        assets: fields.assets,
        asset_index: fields.asset_index,
        client: fields.downloads.get("client").cloned(),
        libraries: fields.libraries,
        raw: resolved,
    })
}

#[derive(Debug, Clone, Deserialize)]
pub struct AssetObject {
    #[serde(default)]
    pub hash: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Deserialize)]
struct RawAssetIndex {
    #[serde(default)]
    objects: BTreeMap<String, AssetObject>,
    #[serde(rename = "virtual", default)]
    virtual_assets: bool,
    #[serde(rename = "map_to_resources", default)]
    map_to_resources: bool,
}

#[derive(Debug, Clone)]
pub struct AssetIndexInfo {
    pub id: String,
    pub path: PathBuf,
    pub objects: BTreeMap<String, AssetObject>,
    pub virtual_assets: bool,
    pub map_to_resources: bool,
}

pub async fn fetch_asset_index(
    client: &Client,
    shared_root: &Path,
    asset_ref: &AssetIndexRef,
    cancel: &AtomicBool,
) -> Result<AssetIndexInfo, String> {
    let id = validate_version_id(&asset_ref.id)?;
    let expected = normalize_sha1(&asset_ref.sha1)?;
    if asset_ref.url.trim().is_empty() {
        return Err(format!("资源索引 {id} 缺少下载地址"));
    }
    let index_dir = shared_root.join("assets").join("indexes");
    let storage = storage_segment(&id);
    let index_path = index_dir.join(format!("{storage}.json"));
    let bytes = if index_path.is_file() && file_matches(&index_path, &expected) {
        fs::read(&index_path).map_err(|error| format!("读取资源索引缓存失败：{error}"))?
    } else {
        let bytes = fetch_bytes_with_retry(client, &asset_ref.url, Some(&expected), cancel)
            .await
            .map_err(|error| format!("下载资源索引 {id} 失败：{error:?}"))?;
        write_atomic_bytes(&index_path, &bytes)?;
        bytes
    };
    if asset_ref.size > 0 && bytes.len() as u64 != asset_ref.size {
        return Err(format!(
            "资源索引 {id} 大小不符：期望 {}，实际 {}",
            asset_ref.size,
            bytes.len()
        ));
    }
    let raw: RawAssetIndex = serde_json::from_slice(&bytes)
        .map_err(|error| format!("解析资源索引 {id} 失败：{error}"))?;
    for (logical_name, object) in &raw.objects {
        safe_relative_path(logical_name)?;
        normalize_sha1(&object.hash)?;
    }
    Ok(AssetIndexInfo {
        id,
        path: index_path,
        objects: raw.objects,
        virtual_assets: raw.virtual_assets,
        map_to_resources: raw.map_to_resources,
    })
}

#[derive(Debug, Clone)]
pub struct TargetPlatform {
    pub os_name: String,
    pub os_version: String,
    pub arch: String,
    pub arch_bits: String,
    pub is_arm64: bool,
}

impl TargetPlatform {
    pub fn current() -> Self {
        let os_name = match std::env::consts::OS {
            "windows" => "windows",
            "macos" => "osx",
            "linux" => "linux",
            other => other,
        }
        .to_string();
        let arch = std::env::consts::ARCH;
        let is_arm64 = matches!(arch, "aarch64" | "arm64");
        let arch_name = match arch {
            "x86_64" => "x86_64",
            "aarch64" | "arm64" => "arm64",
            "x86" | "i686" | "i586" => "x86",
            "arm" => "arm32",
            other => other,
        }
        .to_string();
        let arch_bits = if is_arm64 || arch == "x86_64" {
            "64"
        } else {
            "32"
        }
        .to_string();
        Self {
            os_name,
            os_version: if cfg!(target_os = "windows") {
                "10.0".to_string()
            } else {
                String::new()
            },
            arch: arch_name,
            arch_bits,
            is_arm64,
        }
    }
}

fn arch_matches(rule_arch: &str, target: &TargetPlatform) -> bool {
    let rule = rule_arch.to_ascii_lowercase();
    match target.arch.as_str() {
        "x86_64" => matches!(rule.as_str(), "x86_64" | "amd64" | "x64"),
        "arm64" => matches!(rule.as_str(), "arm64" | "aarch64"),
        "x86" => matches!(rule.as_str(), "x86" | "i386" | "i686" | "x86_32"),
        "arm32" => rule == "arm",
        other => rule == other,
    }
}

pub fn rules_allow(rules: Option<&[Rule]>, target: &TargetPlatform) -> Result<bool, String> {
    let Some(rules) = rules else {
        return Ok(true);
    };
    let mut allowed = false;
    for rule in rules {
        let mut matches = true;
        if let Some(os) = &rule.os {
            if let Some(name) = &os.name {
                if !name.eq_ignore_ascii_case(&target.os_name) {
                    matches = false;
                }
            }
            if matches {
                if let Some(version_pattern) = &os.version {
                    let regex = Regex::new(version_pattern).map_err(|error| {
                        format!("规则中的操作系统版本正则无效 {version_pattern}：{error}")
                    })?;
                    if !regex.is_match(&target.os_version) {
                        matches = false;
                    }
                }
            }
            if matches {
                if let Some(arch) = &os.arch {
                    if !arch_matches(arch, target) {
                        matches = false;
                    }
                }
            }
        }
        if matches {
            if let Some(features) = &rule.features {
                for (feature, expected) in features {
                    let active = false;
                    if active != *expected {
                        matches = false;
                        break;
                    }
                    let _ = feature;
                }
            }
        }
        if !matches {
            continue;
        }
        match rule.action.as_str() {
            "allow" => allowed = true,
            "disallow" => allowed = false,
            other => return Err(format!("版本规则包含未知 action：{other}")),
        }
    }
    Ok(allowed)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct MavenCoordinate {
    group: String,
    artifact: String,
    version: String,
    classifier: Option<String>,
    extension: String,
}

impl MavenCoordinate {
    fn parse(raw: &str) -> Result<Self, String> {
        let (coordinate, extension) = raw
            .split_once('@')
            .map(|(left, ext)| (left, ext.to_string()))
            .unwrap_or((raw, "jar".to_string()));
        let parts: Vec<&str> = coordinate.split(':').collect();
        if parts.len() < 3 || parts.len() > 4 || parts.iter().any(|part| part.trim().is_empty()) {
            return Err(format!("无效的 Maven 库坐标：{raw}"));
        }
        Ok(Self {
            group: parts[0].to_string(),
            artifact: parts[1].to_string(),
            version: parts[2].to_string(),
            classifier: parts.get(3).map(|value| value.to_string()),
            extension: if extension.trim().is_empty() {
                "jar".to_string()
            } else {
                extension
            },
        })
    }

    fn base_key(&self) -> String {
        format!("{}:{}:{}", self.group, self.artifact, self.version)
    }

    fn relative_path(&self, classifier: Option<&str>) -> String {
        let group_path = self.group.replace('.', "/");
        let suffix = classifier
            .map(|value| format!("-{value}"))
            .unwrap_or_default();
        format!(
            "{}/{}/{}/{}-{}{}.{}",
            group_path,
            self.artifact,
            self.version,
            self.artifact,
            self.version,
            suffix,
            self.extension
        )
    }
}

#[derive(Debug, Clone)]
pub struct NativeArchive {
    pub archive_path: PathBuf,
    pub excludes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ResourceCopy {
    pub logical_name: String,
    pub source_path: PathBuf,
    pub destination_root: PathBuf,
    pub replace_root: bool,
}

#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub version_id: String,
    pub version_type: String,
    pub tasks: Vec<FileTask>,
    pub native_archives: Vec<NativeArchive>,
    pub resource_copies: Vec<ResourceCopy>,
    pub client_shared_path: PathBuf,
    pub client_instance_path: PathBuf,
    pub version_json_instance_path: PathBuf,
    pub natives_directory: PathBuf,
    pub asset_index_id: String,
    pub asset_index_path: PathBuf,
    pub resolved_json: Value,
}

impl InstallPlan {
    pub fn libraries_total(&self) -> u64 {
        self.tasks
            .iter()
            .filter(|task| task.kind == FileKind::Library)
            .count() as u64
    }

    pub fn assets_total(&self) -> u64 {
        self.tasks
            .iter()
            .filter(|task| task.kind == FileKind::Asset)
            .count() as u64
    }

    pub fn client_total(&self) -> u64 {
        self.tasks
            .iter()
            .filter(|task| task.kind == FileKind::Client)
            .count() as u64
    }

    pub fn total_bytes(&self) -> u64 {
        self.tasks.iter().map(|task| task.size).sum()
    }
}

struct TaskAccumulator {
    tasks: Vec<FileTask>,
    by_destination: HashMap<PathBuf, usize>,
}

impl TaskAccumulator {
    fn new() -> Self {
        Self {
            tasks: Vec::new(),
            by_destination: HashMap::new(),
        }
    }

    fn add(&mut self, task: FileTask) -> Result<usize, String> {
        if let Some(index) = self.by_destination.get(&task.destination).copied() {
            let existing = &mut self.tasks[index];
            if !existing.sha1.is_empty()
                && !task.sha1.is_empty()
                && !existing.sha1.eq_ignore_ascii_case(&task.sha1)
            {
                return Err(format!(
                    "同一缓存文件出现冲突的 SHA-1：{}",
                    task.destination.display()
                ));
            }
            if existing.sha1.is_empty() {
                existing.sha1 = task.sha1;
            }
            if existing.size == 0 {
                existing.size = task.size;
            }
            if existing.url.is_empty() {
                existing.url = task.url;
            }
            return Ok(index);
        }
        let index = self.tasks.len();
        self.by_destination.insert(task.destination.clone(), index);
        self.tasks.push(task);
        Ok(index)
    }
}

fn library_base_url(library: &Library) -> String {
    library
        .url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_LIBRARY_BASE)
        .to_string()
}

fn maven_fallback_download(
    coordinate: &MavenCoordinate,
    classifier: Option<&str>,
    base_url: &str,
) -> DownloadInfo {
    let path = coordinate.relative_path(classifier);
    let base = if base_url.ends_with('/') {
        base_url.to_string()
    } else {
        format!("{base_url}/")
    };
    DownloadInfo {
        path: Some(path.clone()),
        sha1: String::new(),
        size: 0,
        url: format!("{base}{path}"),
    }
}

fn resolve_download_info(
    info: Option<&DownloadInfo>,
    coordinate: &MavenCoordinate,
    classifier: Option<&str>,
    base_url: &str,
) -> DownloadInfo {
    match info {
        Some(info) => {
            let path = info
                .path
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| coordinate.relative_path(classifier));
            DownloadInfo {
                path: Some(path),
                sha1: info.sha1.clone(),
                size: info.size,
                url: info.url.clone(),
            }
        }
        None => maven_fallback_download(coordinate, classifier, base_url),
    }
}

fn native_excludes(library: &Library) -> Vec<String> {
    match &library.extract {
        Some(extract) => extract.exclude.clone(),
        None => vec!["META-INF/".to_string()],
    }
}

fn classifier_os_matches(classifier: &str, target: &TargetPlatform) -> bool {
    let lower = classifier.to_ascii_lowercase();
    let os_tokens: [(&str, &[&str]); 3] = [
        ("windows", &["windows"]),
        ("linux", &["linux"]),
        ("osx", &["osx", "macos"]),
    ];
    let explicitly_os = os_tokens
        .iter()
        .any(|(_, tokens)| tokens.iter().any(|token| lower.contains(token)));
    if !explicitly_os {
        return true;
    }
    match target.os_name.as_str() {
        "windows" => lower.contains("windows"),
        "linux" => lower.contains("linux"),
        "osx" => lower.contains("osx") || lower.contains("macos"),
        _ => false,
    }
}

fn classifier_arch_matches(
    classifier: &str,
    coordinate: &MavenCoordinate,
    arm64_bases: &HashSet<String>,
    target: &TargetPlatform,
) -> bool {
    let lower = classifier.to_ascii_lowercase();
    if lower.contains("arm64") && !target.is_arm64 {
        return false;
    }
    if target.is_arm64
        && !lower.contains("arm64")
        && arm64_bases.contains(&coordinate.base_key())
        && lower.starts_with("natives-")
    {
        return false;
    }
    let is_x86 = lower.ends_with("-x86")
        || lower.contains("-x86-")
        || lower.ends_with("-32")
        || lower.contains("-32-");
    let is_x64 = lower.ends_with("-x64")
        || lower.contains("-x64-")
        || lower.ends_with("-x86_64")
        || lower.contains("-x86_64-")
        || lower.ends_with("-amd64")
        || lower.contains("-amd64-");
    if is_x86 && target.arch != "x86" {
        return false;
    }
    if is_x64 && target.arch != "x86_64" {
        return false;
    }
    true
}

pub fn build_install_plan(
    resolved: &ResolvedVersion,
    asset_index: &AssetIndexInfo,
    shared_root: &Path,
    instance_directory: &Path,
    target: &TargetPlatform,
) -> Result<InstallPlan, String> {
    let version_id = validate_version_id(&resolved.id)?;
    let version_storage = storage_segment(&version_id);
    let asset_index_id = validate_version_id(&asset_index.id)?;
    let libraries_root = shared_root.join("libraries");
    let objects_root = shared_root.join("assets").join("objects");
    let client_shared_path = shared_root
        .join("clients")
        .join(&version_storage)
        .join(format!("{version_storage}.jar"));
    let version_directory = instance_directory
        .join("game")
        .join("versions")
        .join(&version_storage);
    let client_instance_path = version_directory.join(format!("{version_storage}.jar"));
    let version_json_instance_path = version_directory.join(format!("{version_storage}.json"));
    let natives_directory = version_directory.join("natives");

    let client_info = resolved
        .client
        .as_ref()
        .ok_or_else(|| format!("版本 {version_id} 缺少客户端 JAR 下载信息"))?;
    if client_info.url.trim().is_empty() {
        return Err(format!("版本 {version_id} 的客户端 JAR 缺少下载地址"));
    }
    let client_sha1 = normalize_sha1(&client_info.sha1)?;
    if client_info.size == 0 {
        return Err(format!("版本 {version_id} 的客户端 JAR 缺少大小信息"));
    }

    let mut task_acc = TaskAccumulator::new();
    task_acc.add(FileTask {
        kind: FileKind::Client,
        label: format!("Minecraft {version_id} 客户端 JAR"),
        url: client_info.url.clone(),
        sha1: client_sha1,
        size: client_info.size,
        destination: client_shared_path.clone(),
    })?;

    let mut native_archives: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    let coordinates: Vec<Option<MavenCoordinate>> = resolved
        .libraries
        .iter()
        .map(|library| MavenCoordinate::parse(&library.name).ok())
        .collect();
    let mut arm64_bases = HashSet::new();
    for (library, coordinate) in resolved.libraries.iter().zip(coordinates.iter()) {
        let Some(coordinate) = coordinate else {
            continue;
        };
        let Some(classifier) = coordinate.classifier.as_deref() else {
            continue;
        };
        if classifier.starts_with("natives-")
            && classifier.contains("arm64")
            && classifier_os_matches(classifier, target)
        {
            let _ = library;
            arm64_bases.insert(coordinate.base_key());
        }
    }

    for (library, coordinate_result) in resolved.libraries.iter().zip(coordinates) {
        if !rules_allow(library.rules.as_deref(), target)? {
            continue;
        }
        let coordinate =
            coordinate_result.ok_or_else(|| format!("无效的库坐标：{}", library.name))?;
        let base_url = library_base_url(library);
        let downloads = library.downloads.as_ref();
        let mut handled_native = false;

        if let Some(classifier) = coordinate.classifier.as_deref() {
            if classifier.starts_with("natives-")
                && classifier_os_matches(classifier, target)
                && classifier_arch_matches(classifier, &coordinate, &arm64_bases, target)
            {
                let info = resolve_download_info(
                    downloads.and_then(|downloads| downloads.artifact.as_ref()),
                    &coordinate,
                    Some(classifier),
                    &base_url,
                );
                let path = safe_relative_path(
                    info.path
                        .as_deref()
                        .ok_or_else(|| format!("库 {} 缺少 path", library.name))?,
                )?;
                let destination = libraries_root.join(path);
                add_library_task(
                    &mut task_acc,
                    &destination,
                    &info,
                    library,
                    &coordinate,
                    Some(classifier),
                )?;
                let excludes = native_excludes(library);
                native_archives
                    .entry(destination)
                    .and_modify(|current| {
                        for exclude in &excludes {
                            if !current.contains(exclude) {
                                current.push(exclude.clone());
                            }
                        }
                    })
                    .or_insert(excludes);
                handled_native = true;
            } else if classifier.starts_with("natives-") {
                continue;
            }
        }

        if !handled_native {
            if let Some(template) = library
                .natives
                .as_ref()
                .and_then(|natives| natives.get(&target.os_name))
            {
                let classifier = template.replace("${arch}", &target.arch_bits);
                let native_info = downloads
                    .and_then(|downloads| downloads.classifiers.as_ref())
                    .and_then(|classifiers| classifiers.get(&classifier))
                    .cloned();
                let info = resolve_download_info(
                    native_info.as_ref(),
                    &coordinate,
                    Some(&classifier),
                    &base_url,
                );
                let path = safe_relative_path(
                    info.path
                        .as_deref()
                        .ok_or_else(|| format!("原生库 {} 缺少 path", library.name))?,
                )?;
                let destination = libraries_root.join(path);
                add_library_task(
                    &mut task_acc,
                    &destination,
                    &info,
                    library,
                    &coordinate,
                    Some(&classifier),
                )?;
                let excludes = native_excludes(library);
                native_archives
                    .entry(destination)
                    .and_modify(|current| {
                        for exclude in &excludes {
                            if !current.contains(exclude) {
                                current.push(exclude.clone());
                            }
                        }
                    })
                    .or_insert(excludes);
                handled_native = true;
            }
        }

        let artifact = downloads.and_then(|downloads| downloads.artifact.as_ref());
        if let Some(artifact) = artifact {
            let classifier = coordinate.classifier.as_deref();
            let info = resolve_download_info(Some(artifact), &coordinate, classifier, &base_url);
            let path = safe_relative_path(
                info.path
                    .as_deref()
                    .ok_or_else(|| format!("库 {} 缺少 path", library.name))?,
            )?;
            let destination = libraries_root.join(path);
            add_library_task(
                &mut task_acc,
                &destination,
                &info,
                library,
                &coordinate,
                classifier,
            )?;
        } else if !handled_native && downloads.is_none() {
            let info = resolve_download_info(
                None,
                &coordinate,
                coordinate.classifier.as_deref(),
                &base_url,
            );
            let path = safe_relative_path(
                info.path
                    .as_deref()
                    .ok_or_else(|| format!("库 {} 缺少 path", library.name))?,
            )?;
            let destination = libraries_root.join(path);
            add_library_task(
                &mut task_acc,
                &destination,
                &info,
                library,
                &coordinate,
                coordinate.classifier.as_deref(),
            )?;
        } else if !handled_native && downloads.is_some() && library.natives.is_none() {
            return Err(format!(
                "不支持的 Library 下载声明：{}；该条目缺少 artifact 或适用的原生库分类器",
                library.name
            ));
        }
    }

    let asset_ref = resolved
        .asset_index
        .as_ref()
        .ok_or_else(|| format!("版本 {version_id} 缺少 assetIndex 配置"))?;
    if asset_ref.id != asset_index.id {
        return Err(format!(
            "资源索引 ID 不一致：版本要求 {}，实际 {}",
            asset_ref.id, asset_index.id
        ));
    }
    let mut unique_asset_hashes: BTreeMap<String, u64> = BTreeMap::new();
    for (logical_name, object) in &asset_index.objects {
        let hash = normalize_sha1(&object.hash)?;
        unique_asset_hashes
            .entry(hash)
            .and_modify(|size| *size = (*size).max(object.size))
            .or_insert(object.size);
        let safe_name = safe_relative_path(logical_name)?;
        let _ = safe_name;
    }
    for (hash, size) in &unique_asset_hashes {
        let destination = objects_root.join(&hash[..2]).join(hash);
        let url = format!("{ASSET_OBJECT_BASE}/{}/{hash}", &hash[..2]);
        task_acc.add(FileTask {
            kind: FileKind::Asset,
            label: format!("资源对象 {}", &hash[..12]),
            url,
            sha1: hash.clone(),
            size: *size,
            destination,
        })?;
    }

    let mut resource_copies = Vec::new();
    let resource_destination = if asset_index.virtual_assets {
        Some((
            shared_root
                .join("assets")
                .join("virtual")
                .join(storage_segment(&asset_index_id)),
            true,
        ))
    } else if asset_index.map_to_resources {
        Some((instance_directory.join("game").join("resources"), false))
    } else {
        None
    };
    if let Some((destination_root, replace_root)) = resource_destination {
        for (logical_name, object) in &asset_index.objects {
            let hash = normalize_sha1(&object.hash)?;
            resource_copies.push(ResourceCopy {
                logical_name: safe_relative_path(logical_name)?
                    .to_string_lossy()
                    .replace('\\', "/"),
                source_path: objects_root.join(&hash[..2]).join(hash),
                destination_root: destination_root.clone(),
                replace_root,
            });
        }
    }

    Ok(InstallPlan {
        version_id,
        version_type: resolved.version_type.clone(),
        tasks: task_acc.tasks,
        native_archives: native_archives
            .into_iter()
            .map(|(archive_path, excludes)| NativeArchive {
                archive_path,
                excludes,
            })
            .collect(),
        resource_copies,
        client_shared_path,
        client_instance_path,
        version_json_instance_path,
        natives_directory,
        asset_index_id,
        asset_index_path: asset_index.path.clone(),
        resolved_json: resolved.raw.clone(),
    })
}

fn add_library_task(
    accumulator: &mut TaskAccumulator,
    destination: &Path,
    info: &DownloadInfo,
    library: &Library,
    coordinate: &MavenCoordinate,
    classifier: Option<&str>,
) -> Result<(), String> {
    if info.url.trim().is_empty() && info.sha1.trim().is_empty() {
        return Err(format!(
            "库 {} 既缺少下载地址也缺少 SHA-1，无法安全安装",
            safe_join(Path::new(""), coordinate.relative_path(classifier).as_str())
                .map(|path| path.display().to_string())
                .unwrap_or_else(|_| library.name.clone())
        ));
    }
    let sha1 = if info.sha1.trim().is_empty() {
        String::new()
    } else {
        normalize_sha1(&info.sha1)?
    };
    let label = destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&library.name)
        .to_string();
    accumulator.add(FileTask {
        kind: FileKind::Library,
        label,
        url: info.url.clone(),
        sha1,
        size: info.size,
        destination: destination.to_path_buf(),
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vanilla::download::make_client;

    fn windows_x64() -> TargetPlatform {
        TargetPlatform {
            os_name: "windows".to_string(),
            os_version: "10.0".to_string(),
            arch: "x86_64".to_string(),
            arch_bits: "64".to_string(),
            is_arm64: false,
        }
    }

    #[test]
    fn rules_follow_minecraft_allow_disallow_semantics() {
        let target = windows_x64();
        assert!(rules_allow(None, &target).unwrap());
        let rules: Vec<Rule> = serde_json::from_value(serde_json::json!([
            {"action": "allow", "os": {"name": "windows"}},
            {"action": "disallow", "os": {"name": "windows", "version": "^10\\."}}
        ]))
        .unwrap();
        assert!(!rules_allow(Some(&rules), &target).unwrap());
        let allowed: Vec<Rule> = serde_json::from_value(serde_json::json!([
            {"action": "allow", "os": {"name": "windows", "version": "^10\\."}},
            {"action": "disallow", "os": {"name": "osx"}}
        ]))
        .unwrap();
        assert!(rules_allow(Some(&allowed), &target).unwrap());
        let feature: Vec<Rule> = serde_json::from_value(serde_json::json!([
            {"action": "allow", "features": {"is_demo_user": true}}
        ]))
        .unwrap();
        assert!(!rules_allow(Some(&feature), &target).unwrap());
        let arch: Vec<Rule> = serde_json::from_value(serde_json::json!([
            {"action": "allow", "os": {"name": "windows", "arch": "arm64"}}
        ]))
        .unwrap();
        assert!(!rules_allow(Some(&arch), &target).unwrap());
    }

    #[test]
    fn inheritance_merges_libraries_arguments_and_downloads() {
        let parent = serde_json::json!({
            "id": "parent",
            "type": "release",
            "mainClass": "old.Main",
            "assets": "legacy",
            "arguments": {"game": ["--parent"], "jvm": ["-Xms1G"]},
            "downloads": {"client": {"sha1": "a".repeat(40), "size": 10, "url": "https://example/client.jar"}},
            "libraries": [
                {"name": "g:a:1"}, {"name": "g:shared:1"}
            ]
        });
        let child = serde_json::json!({
            "id": "child",
            "inheritsFrom": "parent",
            "type": "snapshot",
            "mainClass": "new.Main",
            "arguments": {"game": ["--child"], "jvm": ["-Xmx2G"]},
            "downloads": {"server": {"sha1": "b".repeat(40), "size": 20, "url": "https://example/server.jar"}},
            "libraries": [
                {"name": "g:shared:1", "rules": [{"action": "allow"}]},
                {"name": "g:b:2"}
            ]
        });
        let merged = merge_version_values(parent, child).unwrap();
        assert_eq!(merged["id"], "child");
        assert_eq!(merged["mainClass"], "new.Main");
        assert_eq!(merged["assets"], "legacy");
        assert_eq!(merged["libraries"].as_array().unwrap().len(), 3);
        assert_eq!(
            merged["arguments"]["game"],
            serde_json::json!(["--parent", "--child"])
        );
        assert_eq!(
            merged["arguments"]["jvm"],
            serde_json::json!(["-Xms1G", "-Xmx2G"])
        );
        assert!(merged["downloads"].get("client").is_some());
        assert!(merged["downloads"].get("server").is_some());
        assert!(merged.get("inheritsFrom").is_none());
    }

    #[test]
    fn inheritance_replaces_same_library_coordinate_ignoring_version() {
        let parent = vec![
            serde_json::json!({"name": "g:a:1"}),
            serde_json::json!({"name": "g:a:1:natives-windows"}),
            serde_json::json!({"name": "g:a:1@zip"}),
            serde_json::json!({"name": "g:keep:1"}),
        ];
        let child = vec![
            serde_json::json!({"name": "g:a:2"}),
            serde_json::json!({"name": "g:a:2:natives-windows"}),
            serde_json::json!({"name": "g:a:2@zip"}),
        ];
        let merged = merge_library_arrays(&parent, &child).unwrap();
        let names = merged
            .iter()
            .map(|value| value["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec!["g:a:2", "g:a:2:natives-windows", "g:a:2@zip", "g:keep:1"]
        );
    }

    #[test]
    fn inheritance_preserves_parent_libraries_with_complementary_os_rules() {
        let parent = vec![
            serde_json::json!({
                "name": "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209",
                "rules": [{"action": "allow"}, {"action": "disallow", "os": {"name": "osx"}}]
            }),
            serde_json::json!({
                "name": "org.lwjgl.lwjgl:lwjgl:2.9.2-nightly-20140822",
                "rules": [{"action": "allow", "os": {"name": "osx"}}]
            }),
        ];
        let child = vec![serde_json::json!({"name": "net.fabricmc:fabric-loader:0.16.7"})];

        let merged = merge_library_arrays(&parent, &child).unwrap();
        let names = merged
            .iter()
            .map(|value| value["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                "org.lwjgl.lwjgl:lwjgl:2.9.4-nightly-20150209",
                "org.lwjgl.lwjgl:lwjgl:2.9.2-nightly-20140822",
                "net.fabricmc:fabric-loader:0.16.7",
            ]
        );
    }

    #[test]
    fn child_library_group_replaces_all_parent_variants_for_the_same_coordinate() {
        let parent = vec![
            serde_json::json!({
                "name": "g:a:1",
                "rules": [{"action": "allow", "os": {"name": "windows"}}]
            }),
            serde_json::json!({
                "name": "g:a:1",
                "rules": [{"action": "allow", "os": {"name": "osx"}}]
            }),
        ];
        let child = vec![
            serde_json::json!({
                "name": "g:a:2",
                "rules": [{"action": "allow", "os": {"name": "windows"}}]
            }),
            serde_json::json!({
                "name": "g:a:2",
                "rules": [{"action": "allow", "os": {"name": "osx"}}]
            }),
        ];

        let merged = merge_library_arrays(&parent, &child).unwrap();
        let names = merged
            .iter()
            .map(|value| value["name"].as_str().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["g:a:2", "g:a:2"]);
    }

    #[test]
    fn modern_native_libraries_filter_arm64_on_windows_x64() {
        let libraries: Vec<Library> = serde_json::from_value(serde_json::json!([
            {
                "name": "org.lwjgl:lwjgl:3.3.3",
                "downloads": {"artifact": {"path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar", "sha1": "1".repeat(40), "size": 10, "url": "https://example/a.jar"}}
            },
            {
                "name": "org.lwjgl:lwjgl:3.3.3:natives-windows",
                "rules": [{"action": "allow", "os": {"name": "windows"}}],
                "downloads": {"artifact": {"path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar", "sha1": "2".repeat(40), "size": 20, "url": "https://example/native.jar"}}
            },
            {
                "name": "org.lwjgl:lwjgl:3.3.3:natives-windows-arm64",
                "rules": [{"action": "allow", "os": {"name": "windows"}}],
                "downloads": {"artifact": {"path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-arm64.jar", "sha1": "3".repeat(40), "size": 30, "url": "https://example/arm.jar"}}
            },
            {
                "name": "org.lwjgl:lwjgl:3.3.3:natives-windows-32",
                "rules": [{"action": "allow", "os": {"name": "windows"}}],
                "downloads": {"artifact": {"path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-32.jar", "sha1": "5".repeat(40), "size": 32, "url": "https://example/win32.jar"}}
            },
            {
                "name": "org.lwjgl:lwjgl:3.3.3:natives-windows-x86_64",
                "rules": [{"action": "allow", "os": {"name": "windows"}}],
                "downloads": {"artifact": {"path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-x86_64.jar", "sha1": "6".repeat(40), "size": 64, "url": "https://example/win64.jar"}}
            }
        ]))
        .unwrap();
        let resolved = ResolvedVersion {
            id: "26.4.1".to_string(),
            version_type: "release".to_string(),
            main_class: None,
            assets: Some("36".to_string()),
            asset_index: Some(AssetIndexRef {
                id: "36".to_string(),
                sha1: "0".repeat(40),
                size: 1,
                total_size: 1,
                url: "https://example/assets.json".to_string(),
            }),
            client: Some(DownloadInfo {
                path: None,
                sha1: "4".repeat(40),
                size: 40,
                url: "https://example/client.jar".to_string(),
            }),
            libraries,
            raw: Value::Object(Map::new()),
        };
        let assets = AssetIndexInfo {
            id: "36".to_string(),
            path: PathBuf::from("indexes/36.json"),
            objects: BTreeMap::new(),
            virtual_assets: false,
            map_to_resources: false,
        };
        let plan = build_install_plan(
            &resolved,
            &assets,
            Path::new("shared"),
            Path::new("instance"),
            &windows_x64(),
        )
        .unwrap();
        assert_eq!(plan.native_archives.len(), 2);
        assert!(plan.native_archives.iter().any(|archive| archive
            .archive_path
            .ends_with("lwjgl-3.3.3-natives-windows.jar")));
        assert!(plan.native_archives.iter().any(|archive| archive
            .archive_path
            .ends_with("lwjgl-3.3.3-natives-windows-x86_64.jar")));
        assert!(plan
            .native_archives
            .iter()
            .all(|archive| !archive.archive_path.to_string_lossy().contains("arm64")));
        assert!(plan.native_archives.iter().all(|archive| !archive
            .archive_path
            .to_string_lossy()
            .contains("windows-32")));
        assert_eq!(plan.libraries_total(), 3);
        assert_eq!(plan.client_total(), 1);
        assert_eq!(plan.assets_total(), 0);
    }

    #[test]
    fn unsupported_library_download_declaration_is_rejected() {
        let libraries: Vec<Library> = serde_json::from_value(serde_json::json!([
            {
                "name": "example:unsupported:1",
                "downloads": {
                    "classifiers": {
                        "special": {
                            "path": "example/unsupported/1/unsupported-1-special.jar",
                            "sha1": "5".repeat(40),
                            "size": 50,
                            "url": "https://example/unsupported.jar"
                        }
                    }
                }
            }
        ]))
        .unwrap();
        let resolved = ResolvedVersion {
            id: "1.21.1".to_string(),
            version_type: "release".to_string(),
            main_class: Some("example.Main".to_string()),
            assets: Some("17".to_string()),
            asset_index: Some(AssetIndexRef {
                id: "17".to_string(),
                sha1: "0".repeat(40),
                size: 1,
                total_size: 1,
                url: "https://example/assets.json".to_string(),
            }),
            client: Some(DownloadInfo {
                path: None,
                sha1: "4".repeat(40),
                size: 40,
                url: "https://example/client.jar".to_string(),
            }),
            libraries,
            raw: Value::Object(Map::new()),
        };
        let assets = AssetIndexInfo {
            id: "17".to_string(),
            path: PathBuf::from("indexes/17.json"),
            objects: BTreeMap::new(),
            virtual_assets: false,
            map_to_resources: false,
        };
        let error = build_install_plan(
            &resolved,
            &assets,
            Path::new("shared"),
            Path::new("instance"),
            &windows_x64(),
        )
        .err()
        .expect("unsupported library must not be silently ignored");
        assert!(error.contains("example:unsupported:1"), "{error}");
        assert!(error.contains("不支持的 Library"), "{error}");
    }

    #[test]
    fn legacy_natives_classifier_and_asset_mapping_are_planned() {
        let libraries: Vec<Library> = serde_json::from_value(serde_json::json!([
            {
                "name": "org.lwjgl.lwjgl:lwjgl-platform:2.9.0",
                "downloads": {
                    "classifiers": {
                        "natives-windows": {"path": "org/lwjgl/lwjgl/lwjgl-platform/2.9.0/lwjgl-platform-2.9.0-natives-windows.jar", "sha1": "5".repeat(40), "size": 50, "url": "https://example/lwjgl-native.jar"},
                        "natives-linux": {"path": "org/lwjgl/lwjgl/lwjgl-platform/2.9.0/lwjgl-platform-2.9.0-natives-linux.jar", "sha1": "6".repeat(40), "size": 60, "url": "https://example/linux.jar"}
                    }
                },
                "extract": {"exclude": ["META-INF/"]},
                "natives": {"windows": "natives-windows", "linux": "natives-linux"}
            }
        ]))
        .unwrap();
        let resolved = ResolvedVersion {
            id: "1.5.2".to_string(),
            version_type: "release".to_string(),
            main_class: None,
            assets: Some("pre-1.6".to_string()),
            asset_index: Some(AssetIndexRef {
                id: "pre-1.6".to_string(),
                sha1: "0".repeat(40),
                size: 1,
                total_size: 1,
                url: "https://example/index.json".to_string(),
            }),
            client: Some(DownloadInfo {
                path: None,
                sha1: "4".repeat(40),
                size: 40,
                url: "https://example/client.jar".to_string(),
            }),
            libraries,
            raw: Value::Object(Map::new()),
        };
        let assets = AssetIndexInfo {
            id: "pre-1.6".to_string(),
            path: PathBuf::from("indexes/pre-1.6.json"),
            objects: BTreeMap::from([(
                "sound/test.ogg".to_string(),
                AssetObject {
                    hash: "7".repeat(40),
                    size: 70,
                },
            )]),
            virtual_assets: false,
            map_to_resources: true,
        };
        let plan = build_install_plan(
            &resolved,
            &assets,
            Path::new("shared"),
            Path::new("instance"),
            &windows_x64(),
        )
        .unwrap();
        assert_eq!(plan.native_archives.len(), 1);
        assert!(plan.native_archives[0]
            .archive_path
            .ends_with("lwjgl-platform-2.9.0-natives-windows.jar"));
        assert_eq!(plan.resource_copies.len(), 1);
        assert_eq!(plan.resource_copies[0].logical_name, "sound/test.ogg");
        assert_eq!(plan.assets_total(), 1);
    }

    #[test]
    fn virtual_assets_are_planned_in_the_shared_index_directory() {
        let resolved = ResolvedVersion {
            id: "1.6.4".to_string(),
            version_type: "release".to_string(),
            main_class: Some("net.minecraft.client.main.Main".to_string()),
            assets: Some("legacy".to_string()),
            asset_index: Some(AssetIndexRef {
                id: "legacy".to_string(),
                sha1: "0".repeat(40),
                size: 1,
                total_size: 1,
                url: "https://example/index.json".to_string(),
            }),
            client: Some(DownloadInfo {
                path: None,
                sha1: "4".repeat(40),
                size: 40,
                url: "https://example/client.jar".to_string(),
            }),
            libraries: Vec::new(),
            raw: Value::Object(Map::new()),
        };
        let assets = AssetIndexInfo {
            id: "legacy".to_string(),
            path: PathBuf::from("indexes/legacy.json"),
            objects: BTreeMap::from([(
                "sound/test.ogg".to_string(),
                AssetObject {
                    hash: "7".repeat(40),
                    size: 70,
                },
            )]),
            virtual_assets: true,
            map_to_resources: false,
        };
        let shared = Path::new("shared");
        let plan = build_install_plan(
            &resolved,
            &assets,
            shared,
            Path::new("instance"),
            &windows_x64(),
        )
        .unwrap();
        assert_eq!(plan.resource_copies.len(), 1);
        assert_eq!(
            plan.resource_copies[0].destination_root,
            shared.join("assets").join("virtual").join("legacy")
        );
        assert!(plan.resource_copies[0].replace_root);
        assert_eq!(plan.resource_copies[0].logical_name, "sound/test.ogg");
    }

    #[test]
    #[ignore = "requires network access to Mojang official metadata"]
    fn real_official_manifest_plans_legacy_and_modern_versions() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let root = std::env::temp_dir().join(format!(
                "lumen-real-metadata-{}-{}",
                std::process::id(),
                now_millis()
            ));
            fs::create_dir_all(&root).unwrap();
            let client = make_client().unwrap();
            let cancel = AtomicBool::new(false);
            let manifest = load_manifest(&root, &client, false, &cancel).await.unwrap();
            assert_eq!(manifest.latest_release, "26.4.1");
            assert!(manifest.entries.len() > 900);
            let target = TargetPlatform::current();

            let legacy = fetch_resolved_version(&client, &root, &manifest, "1.5.2", &cancel)
                .await
                .unwrap();
            let legacy_index = fetch_asset_index(
                &client,
                &root,
                legacy.asset_index.as_ref().unwrap(),
                &cancel,
            )
            .await
            .unwrap();
            assert!(legacy_index.map_to_resources);
            let legacy_plan = build_install_plan(
                &legacy,
                &legacy_index,
                &root,
                &root.join("legacy-instance"),
                &target,
            )
            .unwrap();
            assert!(legacy_plan.libraries_total() > 0);
            assert!(legacy_plan.assets_total() > 400);
            assert!(!legacy_plan.native_archives.is_empty());
            println!(
                "1.5.2 plan: libs={} assets={} bytes={} natives={} resources={}",
                legacy_plan.libraries_total(),
                legacy_plan.assets_total(),
                legacy_plan.total_bytes(),
                legacy_plan.native_archives.len(),
                legacy_plan.resource_copies.len()
            );

            let modern = fetch_resolved_version(&client, &root, &manifest, "26.4.1", &cancel)
                .await
                .unwrap();
            let modern_index = fetch_asset_index(
                &client,
                &root,
                modern.asset_index.as_ref().unwrap(),
                &cancel,
            )
            .await
            .unwrap();
            let modern_plan = build_install_plan(
                &modern,
                &modern_index,
                &root,
                &root.join("modern-instance"),
                &target,
            )
            .unwrap();
            assert!(modern_plan.libraries_total() > 0);
            assert!(modern_plan.assets_total() > 5000);
            assert!(!modern_plan.native_archives.is_empty());
            assert!(modern_plan
                .native_archives
                .iter()
                .all(|archive| !archive.archive_path.to_string_lossy().contains("arm64")));
            println!(
                "26.4.1 plan: libs={} assets={} bytes={} natives={} resources={}",
                modern_plan.libraries_total(),
                modern_plan.assets_total(),
                modern_plan.total_bytes(),
                modern_plan.native_archives.len(),
                modern_plan.resource_copies.len()
            );
            let _ = fs::remove_dir_all(root);
        });
    }
}
