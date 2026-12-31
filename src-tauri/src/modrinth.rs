use crate::instances::{InstanceManager, ManagedInstance};
use crate::vanilla::download::{
    download_task, normalize_sha1, now_millis, storage_segment, write_atomic_json, DownloadControl,
    DownloadError, FileKind, FileTask,
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha512};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use zip::ZipArchive;

pub const MOD_PROGRESS_EVENT: &str = "mod-install-progress";
const API_BASE: &str = "https://api.modrinth.com/v2";
const USER_AGENT: &str = concat!("LUMEN-Launcher/", env!("CARGO_PKG_VERSION"));
const STATE_SCHEMA_VERSION: u32 = 1;
const MOD_STATE_FILE: &str = ".lumen-mod-state.json";
const MODS_DIRECTORY: &str = "mods";
const MAX_LIMIT: u32 = 20;
const MAX_MOD_FILE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_MOD_METADATA_BYTES: u64 = 1024 * 1024;
const MAX_NESTED_JAR_BYTES: u64 = 64 * 1024 * 1024;
const MAX_EMBEDDED_MODS: usize = 64;
const MAX_NESTED_DEPTH: usize = 2;
const MAX_PLAN_MODS: usize = 64;

static NEXT_OPERATION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModInstallSnapshot {
    pub job_id: String,
    pub instance_id: String,
    pub stage: String,
    pub message: String,
    pub current: u64,
    pub total: u64,
    pub percent: f64,
    pub mod_title: Option<String>,
    pub error: Option<String>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModSearchResult {
    pub hits: Vec<ModSearchHit>,
    pub offset: u32,
    pub limit: u32,
    pub total_hits: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModSearchHit {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub follows: u64,
    pub categories: Vec<String>,
    pub display_categories: Vec<String>,
    pub versions: Vec<String>,
    pub client_side: String,
    pub server_side: String,
    pub date_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModProject {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub body: String,
    pub project_type: String,
    pub author: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub follows: u64,
    pub categories: Vec<String>,
    pub display_categories: Vec<String>,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub versions: Vec<String>,
    pub client_side: String,
    pub server_side: String,
    pub source_url: Option<String>,
    pub issues_url: Option<String>,
    pub wiki_url: Option<String>,
    pub date_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModVersion {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub version_type: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub dependencies: Vec<ModDependency>,
    pub files: Vec<ModFile>,
    pub date_published: String,
    pub downloads: u64,
    pub environment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModDependency {
    pub version_id: Option<String>,
    pub project_id: Option<String>,
    pub dependency_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModFile {
    pub url: String,
    pub filename: String,
    pub primary: bool,
    pub size: u64,
    pub sha1: String,
    pub sha512: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMod {
    pub project_id: String,
    pub version_id: String,
    pub slug: String,
    pub title: String,
    pub version_number: String,
    pub filename: String,
    pub enabled: bool,
    pub sha1: String,
    pub sha512: String,
    pub size: u64,
    pub icon_url: Option<String>,
    pub installed_at: u64,
    pub dependencies: Vec<InstalledModDependency>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModDependency {
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub dependency_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModPlanItem {
    pub project_id: String,
    pub version_id: String,
    pub title: String,
    pub version_number: String,
    pub filename: String,
    pub icon_url: Option<String>,
    pub already_installed: bool,
    pub is_dependency: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModInstallPlan {
    pub instance_id: String,
    pub minecraft_version: String,
    pub loader: String,
    pub loader_version: String,
    pub target_project_id: String,
    pub target_version_id: String,
    pub items: Vec<ModPlanItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModInstallResult {
    pub installed: Vec<InstalledMod>,
    pub target_project_id: String,
}

pub struct ModrinthManager {
    client: Client,
    state_lock: Mutex<()>,
}

impl ModrinthManager {
    pub fn new() -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::limited(8))
            .user_agent(USER_AGENT)
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            client,
            state_lock: Mutex::new(()),
        }
    }

    pub async fn search(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        query: &str,
        offset: u32,
        limit: u32,
    ) -> Result<ModSearchResult, String> {
        let instance = resolve_mod_instance(instances, instance_id)?;
        let loader = mod_loader_for_instance(&instance)?;
        let query = query.trim();
        let offset = offset.min(10_000);
        let limit = limit.clamp(1, MAX_LIMIT);
        let loader_facets = loader_candidates(loader)
            .into_iter()
            .map(|candidate| format!("categories:{candidate}"))
            .collect::<Vec<_>>();
        let facets = json!([
            ["project_type:mod"],
            [format!("versions:{}", instance.minecraft_version)],
            loader_facets
        ])
        .to_string();
        let request = self.client.get(format!("{API_BASE}/search")).query(&[
            ("query", query.to_string()),
            ("facets", facets),
            ("offset", offset.to_string()),
            ("limit", limit.to_string()),
            (
                "index",
                if query.is_empty() {
                    "downloads".to_string()
                } else {
                    "relevance".to_string()
                },
            ),
        ]);
        let raw: RawSearchResponse = fetch_json(request, "搜索 Modrinth 模组失败").await?;
        Ok(ModSearchResult {
            offset: raw.offset,
            limit: raw.limit,
            total_hits: raw.total_hits,
            hits: raw.hits.into_iter().map(map_search_hit).collect(),
        })
    }

    pub async fn project(&self, project_id: &str) -> Result<ModProject, String> {
        let project_id = validate_api_id(project_id, "Modrinth 项目 ID")?;
        let request = self.client.get(format!("{API_BASE}/project/{project_id}"));
        let raw: RawProject = fetch_json(request, "读取 Modrinth 项目详情失败").await?;
        map_project(raw)
    }

    pub async fn versions(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        project_id: &str,
    ) -> Result<Vec<ModVersion>, String> {
        let instance = resolve_mod_instance(instances, instance_id)?;
        let loader = mod_loader_for_instance(&instance)?;
        let project_id = validate_api_id(project_id, "Modrinth 项目 ID")?;
        let loaders = json!(loader_candidates(loader)).to_string();
        let game_versions = json!([instance.minecraft_version]).to_string();
        let request = self
            .client
            .get(format!("{API_BASE}/project/{project_id}/version"))
            .query(&[("loaders", loaders), ("game_versions", game_versions)]);
        let raw: Vec<RawVersion> = fetch_json(request, "读取 Modrinth 版本列表失败").await?;
        let mut versions = raw
            .into_iter()
            .filter(|version| {
                version
                    .status
                    .as_deref()
                    .is_none_or(|status| status == "listed")
            })
            .map(map_version)
            .collect::<Result<Vec<_>, _>>()?;
        versions.retain(version_environment_is_client);
        Ok(versions)
    }

    pub fn installed(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
    ) -> Result<Vec<InstalledMod>, String> {
        let instance = instances.resolve_instance(instance_id)?;
        let _guard = self
            .state_lock
            .lock()
            .map_err(|_| "Mod 状态锁暂时不可用".to_string())?;
        let state = load_mod_state(&mods_directory(&instance))?;
        Ok(sorted_mods(&state))
    }
}

impl Default for ModrinthManager {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Deserialize)]
struct RawSearchResponse {
    #[serde(default)]
    hits: Vec<RawSearchHit>,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    limit: u32,
    #[serde(default)]
    total_hits: u32,
}

#[derive(Debug, Deserialize)]
struct RawSearchHit {
    project_id: String,
    slug: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default, alias = "followers")]
    follows: u64,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    display_categories: Vec<String>,
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    client_side: String,
    #[serde(default)]
    server_side: String,
    #[serde(default, alias = "updated")]
    date_modified: String,
}

fn map_search_hit(raw: RawSearchHit) -> ModSearchHit {
    ModSearchHit {
        project_id: raw.project_id,
        slug: raw.slug,
        title: raw.title,
        description: raw.description,
        author: raw.author,
        icon_url: safe_optional_modrinth_url(raw.icon_url),
        downloads: raw.downloads,
        follows: raw.follows,
        display_categories: if raw.display_categories.is_empty() {
            raw.categories.clone()
        } else {
            raw.display_categories
        },
        categories: raw.categories,
        versions: raw.versions,
        client_side: raw.client_side,
        server_side: raw.server_side,
        date_modified: raw.date_modified,
    }
}

#[derive(Debug, Deserialize)]
struct RawProject {
    id: String,
    slug: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    project_type: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    downloads: u64,
    #[serde(default, alias = "followers")]
    follows: u64,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    display_categories: Vec<String>,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    client_side: String,
    #[serde(default)]
    server_side: String,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    issues_url: Option<String>,
    #[serde(default)]
    wiki_url: Option<String>,
    #[serde(default, alias = "updated")]
    date_modified: String,
}

fn map_project(raw: RawProject) -> Result<ModProject, String> {
    validate_api_id(&raw.id, "Modrinth 项目 ID")?;
    if raw.project_type != "mod" {
        return Err("该项目不是 Modrinth 模组项目".to_string());
    }
    Ok(ModProject {
        id: raw.id,
        slug: raw.slug,
        title: raw.title,
        description: raw.description,
        body: raw.body,
        project_type: raw.project_type,
        author: raw.author.unwrap_or_default(),
        icon_url: safe_optional_modrinth_url(raw.icon_url),
        downloads: raw.downloads,
        follows: raw.follows,
        display_categories: if raw.display_categories.is_empty() {
            raw.categories.clone()
        } else {
            raw.display_categories
        },
        categories: raw.categories,
        game_versions: raw.game_versions,
        loaders: raw.loaders,
        versions: raw.versions,
        client_side: raw.client_side,
        server_side: raw.server_side,
        source_url: safe_optional_https_url(raw.source_url),
        issues_url: safe_optional_https_url(raw.issues_url),
        wiki_url: safe_optional_https_url(raw.wiki_url),
        date_modified: raw.date_modified,
    })
}

#[derive(Debug, Deserialize)]
struct RawVersion {
    id: String,
    project_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version_number: String,
    #[serde(default)]
    version_type: String,
    #[serde(default)]
    game_versions: Vec<String>,
    #[serde(default)]
    loaders: Vec<String>,
    #[serde(default)]
    dependencies: Vec<RawDependency>,
    #[serde(default)]
    files: Vec<RawFile>,
    #[serde(default)]
    date_published: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    environment: Option<String>,
    #[serde(default)]
    status: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawDependency {
    #[serde(default)]
    version_id: Option<String>,
    #[serde(default)]
    project_id: Option<String>,
    #[serde(default)]
    dependency_type: String,
}

#[derive(Debug, Deserialize)]
struct RawFile {
    url: String,
    filename: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    hashes: HashMap<String, String>,
}

fn map_version(raw: RawVersion) -> Result<ModVersion, String> {
    validate_api_id(&raw.id, "Modrinth 版本 ID")?;
    validate_api_id(&raw.project_id, "Modrinth 项目 ID")?;
    if raw
        .status
        .as_deref()
        .is_some_and(|status| status != "listed")
    {
        return Err("该 Modrinth 版本当前未公开发布".to_string());
    }
    let dependencies = raw
        .dependencies
        .into_iter()
        .map(|dependency| ModDependency {
            version_id: dependency.version_id,
            project_id: dependency.project_id,
            dependency_type: dependency.dependency_type.to_ascii_lowercase(),
        })
        .collect();
    let files = raw
        .files
        .into_iter()
        .map(|file| ModFile {
            url: file.url,
            filename: file.filename,
            primary: file.primary,
            size: file.size,
            sha1: file.hashes.get("sha1").cloned().unwrap_or_default(),
            sha512: file.hashes.get("sha512").cloned().unwrap_or_default(),
        })
        .collect();
    Ok(ModVersion {
        id: raw.id,
        project_id: raw.project_id,
        name: raw.name,
        version_number: raw.version_number,
        version_type: raw.version_type,
        game_versions: raw.game_versions,
        loaders: raw.loaders,
        dependencies,
        files,
        date_published: raw.date_published,
        downloads: raw.downloads,
        environment: raw.environment,
    })
}

async fn fetch_json<T: for<'de> Deserialize<'de>>(
    request: reqwest::RequestBuilder,
    context: &str,
) -> Result<T, String> {
    let response = request
        .send()
        .await
        .map_err(|_| format!("{context}：无法连接 Modrinth 服务"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            404 => format!("{context}：请求的项目或版本不存在"),
            429 => format!("{context}：Modrinth 请求过于频繁，请稍后重试"),
            400 => format!("{context}：请求参数无效"),
            500..=599 => format!("{context}：Modrinth 服务暂时不可用"),
            code => format!("{context}：HTTP {code}"),
        });
    }
    response
        .json::<T>()
        .await
        .map_err(|_| format!("{context}：Modrinth 响应格式异常"))
}

fn validate_api_id(raw: &str, label: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(format!("{label}格式无效"));
    }
    Ok(trimmed.to_string())
}

fn safe_optional_modrinth_url(raw: Option<String>) -> Option<String> {
    let raw = raw?.trim().to_string();
    let parsed = reqwest::Url::parse(&raw).ok()?;
    if parsed.scheme() != "https" || parsed.username() != "" || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host == "modrinth.com" || host.ends_with(".modrinth.com") {
        Some(parsed.to_string())
    } else {
        None
    }
}

fn safe_optional_https_url(raw: Option<String>) -> Option<String> {
    let raw = raw?.trim().to_string();
    let parsed = reqwest::Url::parse(&raw).ok()?;
    (parsed.scheme() == "https" && parsed.host_str().is_some()).then(|| parsed.to_string())
}

fn resolve_mod_instance(
    instances: &InstanceManager,
    instance_id: &str,
) -> Result<ManagedInstance, String> {
    instances.resolve_instance(instance_id)
}

fn mod_loader_for_instance(instance: &ManagedInstance) -> Result<&str, String> {
    match instance.mod_loader.as_str() {
        "fabric" | "quilt" | "forge" => Ok(instance.mod_loader.as_str()),
        _ => Err(
            "当前实例是 Vanilla；请先创建或选择 Fabric、Quilt 或 Forge 实例，再安装 Minecraft 模组"
                .to_string(),
        ),
    }
}

fn loader_candidates(loader: &str) -> Vec<&str> {
    match loader {
        "quilt" => vec!["quilt", "fabric"],
        "forge" => vec!["forge"],
        _ => vec!["fabric"],
    }
}

fn version_supports_loader(version: &ModVersion, loader: &str) -> bool {
    loader_candidates(loader).into_iter().any(|candidate| {
        version
            .loaders
            .iter()
            .any(|supported| supported.eq_ignore_ascii_case(candidate))
    })
}

fn require_loaded_mod_loader(instance: &ManagedInstance) -> Result<(&str, &str), String> {
    let loader = mod_loader_for_instance(instance)?;
    let loader_version = instance.mod_loader_version.trim();
    if loader_version.is_empty() {
        return Err(format!(
            "当前实例尚未安装 {loader} Loader，请先完成加载器安装再管理 Mod"
        ));
    }
    let loader_dir = PathBuf::from(&instance.instance_directory)
        .join(&instance.game_directory)
        .join("modloaders")
        .join(loader)
        .join(storage_segment(loader_version));
    for filename in ["launch.json", "profile.json"] {
        let path = loader_dir.join(filename);
        let bytes = fs::read(&path).map_err(|_| {
            format!(
                "当前实例配置了 {loader} Loader {loader_version}，但缺少已安装的 {filename}；请重新安装加载器"
            )
        })?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|_| format!("{loader} Loader 文件 {filename} 已损坏，请重新安装加载器"))?;
        if !value.is_object()
            || value
                .get("mainClass")
                .and_then(Value::as_str)
                .is_none_or(|value| value.trim().is_empty())
        {
            return Err(format!(
                "{loader} Loader 文件 {filename} 缺少有效 mainClass，请重新安装加载器"
            ));
        }
    }
    Ok((loader, loader_version))
}

fn version_environment_is_client(version: &ModVersion) -> bool {
    !version
        .environment
        .as_deref()
        .is_some_and(|environment| environment.eq_ignore_ascii_case("server_only"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedMods {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    mods: BTreeMap<String, InstalledMod>,
}

impl Default for PersistedMods {
    fn default() -> Self {
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            mods: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct PlannedEntry {
    project: ModProject,
    version: ModVersion,
    file: ModFile,
    dependencies: Vec<InstalledModDependency>,
    existing: Option<InstalledMod>,
    is_dependency: bool,
    needs_enable: bool,
    should_download: bool,
}

#[derive(Debug)]
struct ResolvedPlan {
    public: ModInstallPlan,
    entries: Vec<PlannedEntry>,
}

#[derive(Debug)]
struct ModJarMetadata {
    format: ModMetadataFormat,
    id: String,
    version: String,
    name: String,
    environment: Option<String>,
    loader_constraints: Vec<String>,
    minecraft_constraints: Vec<String>,
    loader_breaks: Vec<String>,
    minecraft_breaks: Vec<String>,
    mod_dependencies: Vec<JarModRequirement>,
    mod_breaks: Vec<JarModRequirement>,
    provides: Vec<String>,
    embedded: Vec<JarModIdentity>,
    contains_quilt_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JarModRequirement {
    id: String,
    constraint: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JarModIdentity {
    id: String,
    version: String,
    provides: Vec<String>,
}

#[derive(Debug)]
struct ActiveJarRecord {
    title: String,
    metadata: ModJarMetadata,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModMetadataFormat {
    Fabric,
    Quilt,
    Forge,
}

impl ModrinthManager {
    async fn get_version(&self, version_id: &str) -> Result<ModVersion, String> {
        let version_id = validate_api_id(version_id, "Modrinth 版本 ID")?;
        let request = self.client.get(format!("{API_BASE}/version/{version_id}"));
        let raw: RawVersion = fetch_json(request, "读取 Modrinth 版本信息失败").await?;
        map_version(raw)
    }

    async fn compatible_versions(
        &self,
        instance: &ManagedInstance,
        loader: &str,
        project_id: &str,
    ) -> Result<Vec<ModVersion>, String> {
        let project_id = validate_api_id(project_id, "Modrinth 项目 ID")?;
        let loaders = json!(loader_candidates(loader)).to_string();
        let game_versions = json!([instance.minecraft_version]).to_string();
        let request = self
            .client
            .get(format!("{API_BASE}/project/{project_id}/version"))
            .query(&[("loaders", loaders), ("game_versions", game_versions)]);
        let raw: Vec<RawVersion> = fetch_json(request, "读取 Modrinth 兼容版本失败").await?;
        raw.into_iter()
            .map(map_version)
            .filter(|version| match version {
                Ok(version) => version_environment_is_client(version),
                Err(_) => true,
            })
            .collect()
    }

    pub async fn plan_install(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
    ) -> Result<ModInstallPlan, String> {
        let resolved = self
            .resolve_install_plan(instances, instance_id, version_id)
            .await?;
        Ok(resolved.public)
    }

    async fn resolve_install_plan(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
    ) -> Result<ResolvedPlan, String> {
        let instance = resolve_mod_instance(instances, instance_id)?;
        let (loader, loader_version) = require_loaded_mod_loader(&instance)?;
        let (installed_state, pack_filenames) = {
            let _guard = self
                .state_lock
                .lock()
                .map_err(|_| "Mod 状态锁暂时不可用".to_string())?;
            let installed_state = load_mod_state(&mods_directory(&instance))?;
            let pack_filenames = crate::modpacks::pack_owned_mod_files(&instance)?
                .into_iter()
                .map(|pack_mod| pack_mod.filename.to_ascii_lowercase())
                .collect::<HashSet<_>>();
            (installed_state, pack_filenames)
        };
        let target = self.get_version(version_id).await?;
        ensure_version_compatible(&instance, &target)?;
        let target_project = self.project(&target.project_id).await?;

        let mut planned: Vec<PlannedEntry> = Vec::new();
        let mut by_project: HashMap<String, usize> = HashMap::new();
        let mut queue: VecDeque<QueuedVersion> = VecDeque::new();
        let mut dependency_projects: HashMap<String, String> = HashMap::new();
        dependency_projects.insert(target.id.clone(), target.project_id.clone());
        queue.push_back(QueuedVersion {
            version: target.clone(),
            is_dependency: false,
            exact_version: true,
        });

        while let Some(queued) = queue.pop_front() {
            let QueuedVersion {
                mut version,
                is_dependency,
                exact_version,
            } = queued;
            ensure_version_compatible(&instance, &version)?;
            if planned.len() >= MAX_PLAN_MODS {
                return Err("Mod 依赖链过长，已停止解析以避免无限递归".to_string());
            }
            let project_id = version.project_id.clone();
            let existing = installed_state.mods.get(&project_id).cloned();

            if let Some(index) = by_project.get(&project_id).copied() {
                let current = &planned[index];
                if current.version.id != version.id && exact_version {
                    return Err(format!(
                        "Mod 依赖版本冲突：{} 同时要求 {} 与 {}",
                        current.project.title, current.version.id, version.id
                    ));
                }
                continue;
            }

            if is_dependency {
                if let Some(existing_mod) = existing.as_ref() {
                    let installed_valid = installed_mod_file_is_valid(&instance, existing_mod);
                    if !exact_version && installed_valid {
                        if existing_mod.enabled {
                            continue;
                        }
                        if let Ok(installed_version) =
                            self.get_version(&existing_mod.version_id).await
                        {
                            ensure_version_compatible(&instance, &installed_version)?;
                            version = installed_version;
                        }
                    } else if exact_version
                        && existing_mod.version_id == version.id
                        && installed_valid
                        && existing_mod.enabled
                    {
                        continue;
                    }
                }
            }

            let file = select_mod_file(&version)?;
            let existing_for_reuse = existing.as_ref().filter(|existing_mod| {
                existing_mod.version_id == version.id
                    && installed_mod_file_is_valid(&instance, existing_mod)
            });
            let should_download = existing_for_reuse.is_none();
            let needs_enable = existing_for_reuse.is_some_and(|existing_mod| !existing_mod.enabled);
            let project = if project_id == target.project_id && !is_dependency {
                target_project.clone()
            } else {
                self.project(&project_id).await?
            };
            let index = planned.len();
            by_project.insert(project_id.clone(), index);
            planned.push(build_planned_entry(
                project,
                version.clone(),
                file,
                existing_for_reuse.cloned(),
                is_dependency,
                needs_enable,
                should_download,
                &installed_state.mods,
            ));
            let destination_filename = planned[index]
                .existing
                .as_ref()
                .map_or(&planned[index].file.filename, |existing| &existing.filename);
            ensure_mod_destination_available(
                &mods_directory(&instance),
                destination_filename,
                &project_id,
                &installed_state.mods,
                &planned[..index],
                &pack_filenames,
            )?;

            for dependency in &version.dependencies {
                match dependency.dependency_type.as_str() {
                    "required" => {
                        let (resolved, exact_version) = self
                            .resolve_required_dependency(&instance, dependency)
                            .await?;
                        dependency_projects
                            .insert(resolved.id.clone(), resolved.project_id.clone());
                        queue.push_back(QueuedVersion {
                            version: resolved,
                            is_dependency: true,
                            exact_version,
                        });
                    }
                    "incompatible" => {
                        if let Some(conflict) = self
                            .resolve_incompatible_dependency(&instance, dependency)
                            .await?
                        {
                            check_incompatible_conflict(
                                &version,
                                &project_id,
                                &conflict,
                                &installed_state.mods,
                                &planned,
                            )?;
                        }
                    }
                    _ => {}
                }
            }
        }

        for entry in &mut planned {
            for dependency in &mut entry.dependencies {
                if dependency.project_id.is_none() {
                    if let Some(version_id) = dependency.version_id.as_deref() {
                        dependency.project_id = dependency_projects.get(version_id).cloned();
                    }
                }
            }
        }
        check_installed_incompatibilities(&installed_state.mods, &planned)?;
        check_planned_incompatibilities(&planned, &installed_state.mods)?;
        validate_plan_cycle_and_dependencies(&planned, &installed_state.mods)?;

        let target_project_id = target.project_id.clone();
        let public = ModInstallPlan {
            instance_id: instance.id.clone(),
            minecraft_version: instance.minecraft_version.clone(),
            loader: loader.to_string(),
            loader_version: loader_version.to_string(),
            target_project_id,
            target_version_id: target.id.clone(),
            items: planned
                .iter()
                .map(|entry| ModPlanItem {
                    project_id: entry.project.id.clone(),
                    version_id: entry.version.id.clone(),
                    title: entry.project.title.clone(),
                    version_number: entry.version.version_number.clone(),
                    filename: entry.existing.as_ref().map_or_else(
                        || entry.file.filename.clone(),
                        |existing| existing.filename.clone(),
                    ),
                    icon_url: entry.project.icon_url.clone(),
                    already_installed: entry.existing.is_some(),
                    is_dependency: entry.is_dependency,
                })
                .collect(),
        };
        Ok(ResolvedPlan {
            public,
            entries: planned,
        })
    }

    async fn resolve_required_dependency(
        &self,
        instance: &ManagedInstance,
        dependency: &ModDependency,
    ) -> Result<(ModVersion, bool), String> {
        if let Some(version_id) = dependency.version_id.as_deref() {
            let version = self.get_version(version_id).await?;
            if let Some(expected_project) = dependency.project_id.as_deref() {
                if expected_project != version.project_id {
                    return Err("Mod 依赖元数据不一致：版本与项目 ID 不匹配".to_string());
                }
            }
            ensure_version_compatible(instance, &version)?;
            return Ok((version, true));
        }
        let project_id = dependency
            .project_id
            .as_deref()
            .ok_or_else(|| "Mod 的必需依赖缺少项目 ID".to_string())?;
        let versions = self
            .compatible_versions(instance, &instance.mod_loader, project_id)
            .await?;
        let release = versions
            .iter()
            .position(|version| version.version_type.eq_ignore_ascii_case("release"));
        versions
            .into_iter()
            .nth(release.unwrap_or(0))
            .map(|version| (version, false))
            .ok_or_else(|| {
                format!(
                    "必需依赖 {project_id} 没有适用于 Minecraft {} / {} 的可用版本",
                    instance.minecraft_version, instance.mod_loader
                )
            })
    }

    async fn resolve_incompatible_dependency(
        &self,
        _instance: &ManagedInstance,
        dependency: &ModDependency,
    ) -> Result<Option<String>, String> {
        if let Some(project_id) = dependency.project_id.as_deref() {
            return Ok(Some(validate_api_id(project_id, "Modrinth 项目 ID")?));
        }
        if let Some(version_id) = dependency.version_id.as_deref() {
            let version = self.get_version(version_id).await?;
            return Ok(Some(version.project_id));
        }
        Ok(None)
    }

    pub async fn install_version(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
    ) -> Result<ModInstallResult, String> {
        self.install_version_inner(Some(app), instances, instance_id, version_id)
            .await
    }

    #[allow(dead_code)]
    pub(crate) async fn install_version_without_events(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
    ) -> Result<ModInstallResult, String> {
        self.install_version_inner(None, instances, instance_id, version_id)
            .await
    }

    async fn install_version_inner(
        &self,
        app: Option<&AppHandle>,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
    ) -> Result<ModInstallResult, String> {
        let instance = resolve_mod_instance(instances, instance_id)?;
        let (loader, loader_version) = require_loaded_mod_loader(&instance)?;
        let resolved = self
            .resolve_install_plan(instances, instance_id, version_id)
            .await?;
        let mods_dir = mods_directory(&instance);
        fs::create_dir_all(&mods_dir).map_err(|error| format!("创建模组目录失败：{error}"))?;
        let job_id = format!(
            "mod-{}-{}",
            now_millis(),
            NEXT_OPERATION_ID.fetch_add(1, Ordering::Relaxed)
        );
        let total = resolved.entries.len().max(1) as u64;
        let mut reporter = ProgressReporter::new(
            app,
            ModInstallSnapshot {
                job_id: job_id.clone(),
                instance_id: instance.id.clone(),
                stage: "planning".to_string(),
                message: format!(
                    "已解析 {} 个 Mod（含依赖），正在准备下载…",
                    resolved.entries.len()
                ),
                current: 0,
                total,
                percent: 0.0,
                mod_title: Some(
                    resolved
                        .entries
                        .first()
                        .map(|entry| entry.project.title.clone())
                        .unwrap_or_default(),
                ),
                error: None,
                updated_at: now_millis(),
            },
        );
        reporter.emit();

        let staging = mods_dir.join(format!(".lumen-staging-{job_id}"));
        fs::create_dir_all(&staging).map_err(|error| format!("创建 Mod 暂存目录失败：{error}"))?;
        let result = self
            .install_resolved(
                &instance,
                loader,
                loader_version,
                resolved,
                &mods_dir,
                &staging,
                &mut reporter,
                job_id,
            )
            .await;
        let _ = fs::remove_dir_all(&staging);
        match result {
            Ok(target_project_id) => {
                reporter.complete();
                let installed = self.installed(instances, &instance.id)?;
                Ok(ModInstallResult {
                    installed,
                    target_project_id,
                })
            }
            Err(error) => {
                reporter.fail(&error);
                Err(error)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn install_resolved(
        &self,
        instance: &ManagedInstance,
        loader: &str,
        loader_version: &str,
        resolved: ResolvedPlan,
        mods_dir: &Path,
        staging: &Path,
        reporter: &mut ProgressReporter<'_>,
        _job_id: String,
    ) -> Result<String, String> {
        let control = DownloadControl::new(Arc::new(AtomicBool::new(false)));
        let mut downloaded_files: HashMap<String, PathBuf> = HashMap::new();
        let mut entry_metadata: HashMap<String, ModJarMetadata> = HashMap::new();
        let total = resolved.entries.len().max(1) as u64;

        for (index, entry) in resolved.entries.iter().enumerate() {
            let current = index as u64;
            reporter.update(
                "verifying",
                format!("正在处理「{}」…", entry.project.title),
                current,
                total,
                (current as f64 / total as f64) * 90.0,
                Some(entry.project.title.clone()),
            );
            if entry.should_download {
                validate_mod_file(&entry.file)?;
                ensure_filename_available(
                    &entry.file.filename,
                    &entry.project.id,
                    &BTreeMap::new(),
                    &[],
                )?;
                let destination = staging.join(&entry.file.filename);
                let task = FileTask {
                    kind: FileKind::Library,
                    label: format!(
                        "Mod {} {}",
                        entry.project.title, entry.version.version_number
                    ),
                    url: entry.file.url.clone(),
                    sha1: normalize_sha1(&entry.file.sha1)?,
                    size: entry.file.size,
                    destination: destination.clone(),
                };
                match download_task(&self.client, &task, &control).await {
                    Ok(_) => {}
                    Err(DownloadError::Failed(message)) => {
                        return Err(format!(
                            "下载 Mod「{}」失败：{message}",
                            entry.project.title
                        ));
                    }
                    Err(DownloadError::TimedOut(message)) => {
                        return Err(format!(
                            "下载 Mod「{}」超时：{message}",
                            entry.project.title
                        ));
                    }
                    Err(DownloadError::Cancelled | DownloadError::Stopped) => {
                        return Err(format!("下载 Mod「{}」已中止", entry.project.title));
                    }
                }
                verify_mod_file(
                    &destination,
                    &entry.file.sha1,
                    &entry.file.sha512,
                    entry.file.size,
                )?;
                let metadata = inspect_mod_jar_for_loader(&destination, loader)?;
                validate_jar_constraints(
                    &metadata,
                    &entry.project.title,
                    &instance.minecraft_version,
                    loader,
                    loader_version,
                )?;
                entry_metadata.insert(entry.project.id.clone(), metadata);
                downloaded_files.insert(entry.project.id.clone(), destination);
            } else if let Some(existing) = entry.existing.as_ref() {
                let path = if existing.enabled {
                    mods_dir.join(&existing.filename)
                } else {
                    disabled_path(mods_dir, &existing.filename)
                };
                verify_mod_file(&path, &existing.sha1, &existing.sha512, existing.size).map_err(
                    |error| {
                        format!(
                            "已安装 Mod「{}」文件校验失败，请重新安装：{error}",
                            existing.title
                        )
                    },
                )?;
                let metadata = inspect_mod_jar_for_loader(&path, loader)?;
                validate_jar_constraints(
                    &metadata,
                    &existing.title,
                    &instance.minecraft_version,
                    loader,
                    loader_version,
                )?;
                entry_metadata.insert(entry.project.id.clone(), metadata);
            } else {
                return Err(format!(
                    "内部错误：缺少「{}」的安装来源",
                    entry.project.title
                ));
            }
        }

        let _guard = self
            .state_lock
            .lock()
            .map_err(|_| "Mod 状态锁暂时不可用".to_string())?;
        let mut persisted = load_mod_state(mods_dir)?;
        let pack_filenames = crate::modpacks::pack_owned_mod_files(instance)?
            .into_iter()
            .map(|pack_mod| pack_mod.filename.to_ascii_lowercase())
            .collect::<HashSet<_>>();
        let planned_project_ids = resolved
            .entries
            .iter()
            .map(|entry| entry.project.id.clone())
            .collect::<HashSet<_>>();
        let mut compatibility_records =
            load_enabled_jar_records(instance, &persisted, &planned_project_ids, false)?;
        for entry in &resolved.entries {
            let metadata = entry_metadata.remove(&entry.project.id).ok_or_else(|| {
                format!(
                    "内部错误：缺少「{}」的 JAR 兼容性元数据",
                    entry.project.title
                )
            })?;
            compatibility_records.push(ActiveJarRecord {
                title: entry.project.title.clone(),
                metadata,
            });
        }
        validate_jar_mod_compatibility(&compatibility_records)?;

        reporter.update(
            "committing",
            "所有 Mod 已通过完整性校验，正在写入实例…".to_string(),
            0,
            total,
            94.0,
            None,
        );
        for entry in &resolved.entries {
            let filename = if entry.should_download {
                entry.file.filename.clone()
            } else {
                entry
                    .existing
                    .as_ref()
                    .map(|existing| existing.filename.clone())
                    .unwrap_or_else(|| entry.file.filename.clone())
            };
            ensure_mod_destination_available(
                mods_dir,
                &filename,
                &entry.project.id,
                &persisted.mods,
                &[],
                &pack_filenames,
            )?;
        }

        let mut changed_files: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut state_changes: BTreeMap<String, InstalledMod> = BTreeMap::new();
        let mut old_files_to_remove: Vec<PathBuf> = Vec::new();
        let mut moved_out: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut applied_moves: Vec<(PathBuf, PathBuf, bool)> = Vec::new();

        for entry in &resolved.entries {
            let existing = persisted.mods.get(&entry.project.id).cloned();
            if entry.should_download {
                if let Some(existing) = existing.as_ref() {
                    let old_active = mods_dir.join(&existing.filename);
                    let old_disabled = disabled_path(mods_dir, &existing.filename);
                    old_files_to_remove.extend([old_active, old_disabled]);
                }
                let source = downloaded_files
                    .get(&entry.project.id)
                    .ok_or_else(|| "内部错误：暂存 Mod 文件不存在".to_string())?
                    .clone();
                let destination = mods_dir.join(&entry.file.filename);
                let destination_disabled = disabled_path(mods_dir, &entry.file.filename);
                old_files_to_remove.extend([destination.clone(), destination_disabled]);
                changed_files.push((source, destination));
            } else if let Some(existing) = existing.as_ref() {
                if entry.needs_enable && !existing.enabled {
                    let source = disabled_path(mods_dir, &existing.filename);
                    let destination = mods_dir.join(&existing.filename);
                    if !source.is_file() {
                        return Err(format!("禁用状态文件缺失：{}", source.display()));
                    }
                    if destination.exists() {
                        return Err(format!("无法启用「{}」：目标文件已存在", existing.title));
                    }
                    changed_files.push((source, destination));
                }
            }
        }

        let commit_result = (|| -> Result<(), String> {
            for path in old_files_to_remove {
                if path.exists() && !changed_files.iter().any(|(source, _)| source == &path) {
                    if let Some(backup) = backup_mod_file(&path, staging)? {
                        moved_out.push((path.clone(), backup));
                    }
                }
            }
            for (source, destination) in &changed_files {
                if destination.exists() {
                    if let Some(backup) = backup_mod_file(destination, staging)? {
                        moved_out.push((destination.clone(), backup));
                    }
                }
                fs::rename(source, destination).map_err(|error| {
                    format!("写入 Mod 文件 {} 失败：{error}", destination.display())
                })?;
                applied_moves.push((
                    source.clone(),
                    destination.clone(),
                    !source.starts_with(staging),
                ));
            }
            for entry in &resolved.entries {
                let existing = persisted.mods.get(&entry.project.id).cloned();
                let installed = if entry.should_download {
                    InstalledMod {
                        project_id: entry.project.id.clone(),
                        version_id: entry.version.id.clone(),
                        slug: entry.project.slug.clone(),
                        title: entry.project.title.clone(),
                        version_number: entry.version.version_number.clone(),
                        filename: entry.file.filename.clone(),
                        enabled: true,
                        sha1: normalize_sha1(&entry.file.sha1)?,
                        sha512: normalize_sha512(&entry.file.sha512)?,
                        size: entry.file.size,
                        icon_url: entry.project.icon_url.clone(),
                        installed_at: existing
                            .as_ref()
                            .map(|existing| existing.installed_at)
                            .unwrap_or_else(now_millis),
                        dependencies: entry.dependencies.clone(),
                    }
                } else {
                    let existing = existing.ok_or_else(|| {
                        format!("内部错误：已安装 Mod「{}」状态缺失", entry.project.title)
                    })?;
                    InstalledMod {
                        project_id: entry.project.id.clone(),
                        version_id: entry.version.id.clone(),
                        slug: entry.project.slug.clone(),
                        title: entry.project.title.clone(),
                        version_number: entry.version.version_number.clone(),
                        filename: existing.filename.clone(),
                        enabled: true,
                        sha1: existing.sha1.clone(),
                        sha512: existing.sha512.clone(),
                        size: existing.size,
                        icon_url: entry.project.icon_url.clone(),
                        installed_at: existing.installed_at,
                        dependencies: entry.dependencies.clone(),
                    }
                };
                state_changes.insert(entry.project.id.clone(), installed);
            }
            for (project_id, installed) in &state_changes {
                persisted.mods.insert(project_id.clone(), installed.clone());
            }
            persisted.schema_version = STATE_SCHEMA_VERSION;
            write_mod_state(mods_dir, &persisted)
        })();

        if let Err(error) = commit_result {
            for (source, destination, reversible) in applied_moves.into_iter().rev() {
                if destination.exists() {
                    if reversible {
                        let _ = fs::rename(&destination, &source);
                    } else {
                        let _ = fs::remove_file(&destination);
                    }
                }
            }
            for (destination, backup) in moved_out.into_iter().rev() {
                let _ = fs::remove_file(&destination);
                let _ = fs::rename(backup, destination);
            }
            return Err(error);
        }

        Ok(resolved.public.target_project_id.clone())
    }
}

struct ProgressReporter<'a> {
    app: Option<&'a AppHandle>,
    snapshot: ModInstallSnapshot,
}

impl<'a> ProgressReporter<'a> {
    fn new(app: Option<&'a AppHandle>, snapshot: ModInstallSnapshot) -> Self {
        Self { app, snapshot }
    }

    fn emit(&self) {
        if let Some(app) = self.app {
            let _ = app.emit(MOD_PROGRESS_EVENT, self.snapshot.clone());
        }
    }

    fn update(
        &mut self,
        stage: &str,
        message: String,
        current: u64,
        total: u64,
        percent: f64,
        mod_title: Option<String>,
    ) {
        self.snapshot.stage = stage.to_string();
        self.snapshot.message = message;
        self.snapshot.current = current;
        self.snapshot.total = total;
        self.snapshot.percent = percent.clamp(0.0, 100.0);
        self.snapshot.mod_title = mod_title;
        self.snapshot.error = None;
        self.snapshot.updated_at = now_millis();
        self.emit();
    }

    fn complete(&mut self) {
        self.snapshot.stage = "completed".to_string();
        self.snapshot.message = "Mod 安装完成并通过完整性校验".to_string();
        self.snapshot.current = self.snapshot.total;
        self.snapshot.percent = 100.0;
        self.snapshot.error = None;
        self.snapshot.updated_at = now_millis();
        self.emit();
    }

    fn fail(&mut self, error: &str) {
        self.snapshot.stage = "failed".to_string();
        self.snapshot.message = "Mod 安装失败".to_string();
        self.snapshot.error = Some(error.to_string());
        self.snapshot.updated_at = now_millis();
        self.emit();
    }
}

#[derive(Debug)]
struct QueuedVersion {
    version: ModVersion,
    is_dependency: bool,
    exact_version: bool,
}

fn mods_directory(instance: &ManagedInstance) -> PathBuf {
    PathBuf::from(&instance.instance_directory)
        .join("game")
        .join(MODS_DIRECTORY)
}

fn mod_state_path(mods_dir: &Path) -> PathBuf {
    mods_dir.join(MOD_STATE_FILE)
}

fn disabled_path(mods_dir: &Path, filename: &str) -> PathBuf {
    mods_dir.join(format!("{filename}.disabled"))
}

fn backup_mod_file(path: &Path, staging: &Path) -> Result<Option<PathBuf>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    let backup_dir = staging.join("backups");
    fs::create_dir_all(&backup_dir).map_err(|error| format!("创建 Mod 回滚目录失败：{error}"))?;
    let backup = backup_dir.join(format!(
        "{}-{}",
        NEXT_OPERATION_ID.fetch_add(1, Ordering::Relaxed),
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("mod-backup")
    ));
    fs::rename(path, &backup)
        .map_err(|error| format!("暂存旧 Mod 文件 {} 失败：{error}", path.display()))?;
    Ok(Some(backup))
}

fn load_mod_state(mods_dir: &Path) -> Result<PersistedMods, String> {
    let path = mod_state_path(mods_dir);
    if !path.is_file() {
        return Ok(PersistedMods::default());
    }
    let bytes = fs::read(&path)
        .map_err(|error| format!("读取 Mod 状态 {} 失败：{error}", path.display()))?;
    let mut state: PersistedMods = serde_json::from_slice(&bytes)
        .map_err(|_| format!("Mod 状态文件损坏：{}", path.display()))?;
    if state.schema_version == 0 {
        state.schema_version = STATE_SCHEMA_VERSION;
    }
    if state.schema_version != STATE_SCHEMA_VERSION {
        return Err(format!("Mod 状态版本不受支持：{}", state.schema_version));
    }
    let mut filenames = HashSet::new();
    for (project_id, installed) in &state.mods {
        validate_api_id(&installed.project_id, "已安装 Mod 项目 ID")?;
        validate_api_id(&installed.version_id, "已安装 Mod 版本 ID")?;
        if project_id != &installed.project_id {
            return Err("Mod 状态索引与项目 ID 不一致".to_string());
        }
        validate_mod_filename(&installed.filename)?;
        normalize_sha1(&installed.sha1)?;
        normalize_sha512(&installed.sha512)?;
        if !filenames.insert(installed.filename.to_ascii_lowercase()) {
            return Err(format!("Mod 状态中存在重复文件名：{}", installed.filename));
        }
    }
    Ok(state)
}

fn write_mod_state(mods_dir: &Path, state: &PersistedMods) -> Result<(), String> {
    write_atomic_json(&mod_state_path(mods_dir), state)
}

fn sorted_mods(state: &PersistedMods) -> Vec<InstalledMod> {
    let mut mods = state.mods.values().cloned().collect::<Vec<_>>();
    mods.sort_by(|left, right| {
        left.title
            .to_lowercase()
            .cmp(&right.title.to_lowercase())
            .then_with(|| left.project_id.cmp(&right.project_id))
    });
    mods
}

fn ensure_version_compatible(
    instance: &ManagedInstance,
    version: &ModVersion,
) -> Result<(), String> {
    let loader = mod_loader_for_instance(instance)?;
    if version.game_versions.is_empty()
        || !version
            .game_versions
            .iter()
            .any(|supported| supported == &instance.minecraft_version)
    {
        return Err(format!(
            "不兼容：该 Mod 版本不支持 Minecraft {}（支持：{}）",
            instance.minecraft_version,
            supported_list(&version.game_versions)
        ));
    }
    if !version_supports_loader(version, loader) {
        return Err(format!(
            "不兼容：该 Mod 版本不支持 {} Loader（支持：{}）",
            loader,
            supported_list(&version.loaders)
        ));
    }
    if !version_environment_is_client(version) {
        return Err("不兼容：该 Mod 版本仅支持服务端，不能安装到客户端实例".to_string());
    }
    if version.files.is_empty() {
        return Err("该 Mod 版本没有可下载文件".to_string());
    }
    Ok(())
}

fn supported_list(values: &[String]) -> String {
    if values.is_empty() {
        "未知".to_string()
    } else {
        values
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("、")
    }
}

fn select_mod_file(version: &ModVersion) -> Result<ModFile, String> {
    let primary = version
        .files
        .iter()
        .find(|file| file.primary)
        .or_else(|| version.files.first())
        .ok_or_else(|| "该 Mod 版本没有可下载文件".to_string())?;
    validate_mod_file(primary)?;
    Ok(primary.clone())
}

fn validate_mod_file(file: &ModFile) -> Result<(), String> {
    validate_mod_filename(&file.filename)?;
    let parsed =
        reqwest::Url::parse(file.url.trim()).map_err(|_| "Mod 下载地址格式无效".to_string())?;
    if parsed.scheme() != "https"
        || parsed.username() != ""
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return Err("Mod 下载地址必须是无内嵌凭据的 HTTPS URL".to_string());
    }
    let host = parsed
        .host_str()
        .map(|host| host.to_ascii_lowercase())
        .unwrap_or_default();
    if !(host == "modrinth.com" || host.ends_with(".modrinth.com")) {
        return Err("Mod 下载地址不属于 Modrinth 官方 CDN".to_string());
    }
    if file.size == 0 || file.size > MAX_MOD_FILE_BYTES {
        return Err(format!("Mod 文件大小异常：{} 字节", file.size));
    }
    normalize_sha1(&file.sha1)?;
    normalize_sha512(&file.sha512)?;
    Ok(())
}

fn validate_mod_filename(filename: &str) -> Result<(), String> {
    let trimmed = filename.trim();
    if trimmed.is_empty()
        || trimmed != filename
        || trimmed.chars().count() > 180
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.ends_with(' ')
        || trimmed.contains("..")
        || trimmed.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*'
                )
        })
        || !trimmed.to_ascii_lowercase().ends_with(".jar")
    {
        return Err(format!("不安全的 Mod 文件名：{filename}"));
    }
    let stem = trimmed[..trimmed.len() - 4].to_ascii_uppercase();
    let reserved = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    if reserved.contains(&stem.as_str()) {
        return Err(format!("Mod 文件名使用 Windows 保留名称：{filename}"));
    }
    Ok(())
}

fn normalize_sha512(raw: &str) -> Result<String, String> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.len() != 128 || !normalized.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("无效的 SHA-512 校验值".to_string());
    }
    Ok(normalized)
}

fn sha512_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("读取文件 {} 失败：{error}", path.display()))?;
    let mut hasher = Sha512::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("读取文件 {} 失败：{error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn verify_mod_file(
    path: &Path,
    sha1: &str,
    sha512: &str,
    expected_size: u64,
) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("Mod 文件不存在：{}", path.display()));
    }
    let metadata = fs::metadata(path).map_err(|error| format!("读取 Mod 文件信息失败：{error}"))?;
    if metadata.len() != expected_size {
        return Err(format!(
            "Mod 文件大小不符：期望 {expected_size}，实际 {}",
            metadata.len()
        ));
    }
    let actual_sha1 = crate::vanilla::download::sha1_file(path)?;
    if !actual_sha1.eq_ignore_ascii_case(sha1) {
        return Err("Mod 文件 SHA-1 校验失败".to_string());
    }
    let actual_sha512 = sha512_file(path)?;
    if !actual_sha512.eq_ignore_ascii_case(sha512) {
        return Err("Mod 文件 SHA-512 校验失败".to_string());
    }
    Ok(())
}

fn installed_mod_file_is_valid(instance: &ManagedInstance, installed: &InstalledMod) -> bool {
    let mods_dir = mods_directory(instance);
    let path = if installed.enabled {
        mods_dir.join(&installed.filename)
    } else {
        disabled_path(&mods_dir, &installed.filename)
    };
    verify_mod_file(&path, &installed.sha1, &installed.sha512, installed.size).is_ok()
}

fn ensure_filename_available(
    filename: &str,
    project_id: &str,
    installed: &BTreeMap<String, InstalledMod>,
    planned: &[PlannedEntry],
) -> Result<(), String> {
    validate_mod_filename(filename)?;
    for (other_id, existing) in installed {
        if other_id != project_id && existing.filename.eq_ignore_ascii_case(filename) {
            return Err(format!(
                "Mod 文件名冲突：{} 已被「{}」使用",
                filename, existing.title
            ));
        }
    }
    for other in planned {
        if other.project.id == project_id {
            continue;
        }
        let other_filename = other
            .existing
            .as_ref()
            .map_or(&other.file.filename, |existing| &existing.filename);
        if other_filename.eq_ignore_ascii_case(filename) {
            return Err(format!(
                "Mod 文件名冲突：{} 同时被「{}」使用",
                filename, other.project.title
            ));
        }
    }
    Ok(())
}

fn ensure_mod_destination_available(
    mods_dir: &Path,
    filename: &str,
    project_id: &str,
    installed: &BTreeMap<String, InstalledMod>,
    planned: &[PlannedEntry],
    pack_filenames: &HashSet<String>,
) -> Result<(), String> {
    ensure_filename_available(filename, project_id, installed, planned)?;
    if pack_filenames.contains(&filename.to_ascii_lowercase()) {
        return Err(format!(
            "Mod 文件名冲突：{filename} 由整合包管理，不能安装同名 Modrinth 模组"
        ));
    }
    let owns_existing_filename = installed
        .get(project_id)
        .is_some_and(|existing| existing.filename.eq_ignore_ascii_case(filename));
    if !owns_existing_filename {
        for path in [mods_dir.join(filename), disabled_path(mods_dir, filename)] {
            if fs::symlink_metadata(&path).is_ok() {
                return Err(format!(
                    "目标文件已存在且未由 LUMEN 跟踪：{}；为避免覆盖用户文件，已取消安装",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_planned_entry(
    project: ModProject,
    version: ModVersion,
    file: ModFile,
    existing: Option<InstalledMod>,
    is_dependency: bool,
    needs_enable: bool,
    should_download: bool,
    _installed: &BTreeMap<String, InstalledMod>,
) -> PlannedEntry {
    let dependencies = version
        .dependencies
        .iter()
        .map(|dependency| InstalledModDependency {
            project_id: dependency.project_id.clone(),
            version_id: dependency.version_id.clone(),
            dependency_type: dependency.dependency_type.clone(),
        })
        .collect();
    PlannedEntry {
        project,
        version,
        file,
        dependencies,
        existing,
        is_dependency,
        needs_enable,
        should_download,
    }
}

fn check_incompatible_conflict(
    version: &ModVersion,
    current_project_id: &str,
    conflict_project_id: &str,
    installed: &BTreeMap<String, InstalledMod>,
    planned: &[PlannedEntry],
) -> Result<(), String> {
    if conflict_project_id == current_project_id {
        return Ok(());
    }
    if let Some(existing) = installed.get(conflict_project_id) {
        if existing.enabled {
            return Err(format!(
                "不兼容：{} {} 与已安装的「{}」冲突，未安装任何文件",
                planned
                    .iter()
                    .find(|entry| entry.version.id == version.id)
                    .map(|entry| entry.project.title.as_str())
                    .unwrap_or("该 Mod"),
                version.version_number,
                existing.title
            ));
        }
    }
    if let Some(other) = planned
        .iter()
        .find(|entry| entry.project.id == conflict_project_id)
    {
        return Err(format!(
            "不兼容：{} 与 {} 不能同时安装，未写入任何文件",
            planned
                .iter()
                .find(|entry| entry.version.id == version.id)
                .map(|entry| entry.project.title.as_str())
                .unwrap_or("该 Mod"),
            other.project.title
        ));
    }
    Ok(())
}

fn check_installed_incompatibilities(
    installed: &BTreeMap<String, InstalledMod>,
    planned: &[PlannedEntry],
) -> Result<(), String> {
    let planned_ids = planned
        .iter()
        .map(|entry| entry.project.id.as_str())
        .collect::<HashSet<_>>();
    let planned_version_ids = planned
        .iter()
        .map(|entry| entry.version.id.as_str())
        .collect::<HashSet<_>>();
    for existing in installed.values().filter(|existing| existing.enabled) {
        for dependency in &existing.dependencies {
            if dependency.dependency_type != "incompatible" {
                continue;
            }
            let conflicts = dependency
                .project_id
                .as_deref()
                .is_some_and(|project_id| planned_ids.contains(project_id))
                || dependency
                    .version_id
                    .as_deref()
                    .is_some_and(|version_id| planned_version_ids.contains(version_id));
            if conflicts {
                return Err(format!(
                    "不兼容：已安装的「{}」将此 Mod 标记为不兼容，未写入任何文件",
                    existing.title
                ));
            }
        }
    }
    Ok(())
}

fn check_planned_incompatibilities(
    planned: &[PlannedEntry],
    installed: &BTreeMap<String, InstalledMod>,
) -> Result<(), String> {
    let planned_ids = planned
        .iter()
        .map(|entry| entry.project.id.as_str())
        .collect::<HashSet<_>>();
    let planned_version_ids = planned
        .iter()
        .map(|entry| entry.version.id.as_str())
        .collect::<HashSet<_>>();
    for entry in planned {
        for dependency in &entry.version.dependencies {
            if dependency.dependency_type != "incompatible" {
                continue;
            }
            let planned_conflict =
                dependency.project_id.as_deref().is_some_and(|project_id| {
                    project_id != entry.project.id && planned_ids.contains(project_id)
                }) || dependency.version_id.as_deref().is_some_and(|version_id| {
                    version_id != entry.version.id && planned_version_ids.contains(version_id)
                });
            if planned_conflict {
                return Err(format!(
                    "不兼容：{} 与依赖计划中的其他 Mod 冲突，未写入任何文件",
                    entry.project.title
                ));
            }
            if let Some(project_id) = dependency.project_id.as_deref() {
                if let Some(existing) = installed.get(project_id) {
                    if existing.enabled && project_id != entry.project.id {
                        return Err(format!(
                            "不兼容：{} 与已安装的「{}」冲突，未写入任何文件",
                            entry.project.title, existing.title
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn validate_plan_cycle_and_dependencies(
    planned: &[PlannedEntry],
    installed: &BTreeMap<String, InstalledMod>,
) -> Result<(), String> {
    let mut projects = HashSet::new();
    for entry in planned {
        if !projects.insert(entry.project.id.clone()) {
            return Err(format!("Mod 依赖循环或重复：{}", entry.project.title));
        }
    }
    let planned_projects = planned
        .iter()
        .map(|entry| entry.project.id.clone())
        .collect::<HashSet<_>>();
    for entry in planned {
        for dependency in entry
            .version
            .dependencies
            .iter()
            .filter(|dependency| dependency.dependency_type == "required")
        {
            let satisfied = dependency.project_id.as_deref().is_some_and(|project_id| {
                planned_projects.contains(project_id)
                    || installed
                        .get(project_id)
                        .is_some_and(|existing| existing.enabled)
            });
            if !satisfied {
                return Err(format!(
                    "Mod「{}」存在无法满足的必需依赖：{}",
                    entry.project.title,
                    dependency
                        .project_id
                        .as_deref()
                        .or(dependency.version_id.as_deref())
                        .unwrap_or("未知")
                ));
            }
        }
    }
    Ok(())
}

impl ModrinthManager {
    pub fn set_enabled(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        project_id: &str,
        enabled: bool,
    ) -> Result<Vec<InstalledMod>, String> {
        let instance = resolve_mod_instance(instances, instance_id)?;
        let project_id = validate_api_id(project_id, "Modrinth 项目 ID")?;
        let (loader, loader_version) = require_loaded_mod_loader(&instance)?;
        let mods_dir = mods_directory(&instance);
        let _guard = self
            .state_lock
            .lock()
            .map_err(|_| "Mod 状态锁暂时不可用".to_string())?;
        let mut state = load_mod_state(&mods_dir)?;
        let existing = state
            .mods
            .get(&project_id)
            .cloned()
            .ok_or_else(|| "要管理的 Mod 尚未安装到此实例".to_string())?;
        if existing.enabled == enabled {
            return Ok(sorted_mods(&state));
        }
        let active = mods_dir.join(&existing.filename);
        let disabled = disabled_path(&mods_dir, &existing.filename);
        if enabled {
            if !disabled.is_file() {
                return Err(format!("禁用状态的 Mod 文件缺失：{}", disabled.display()));
            }
            if active.exists() {
                return Err(format!("无法启用「{}」：目标文件已存在", existing.title));
            }
            verify_mod_file(&disabled, &existing.sha1, &existing.sha512, existing.size)?;
            check_enabled_mod_dependencies(&state, &existing)?;
            check_other_mods_incompatible_with(&state, &existing)?;
            let metadata = inspect_mod_jar_for_loader(&disabled, loader)?;
            validate_jar_constraints(
                &metadata,
                &existing.title,
                &instance.minecraft_version,
                loader,
                loader_version,
            )?;
            let mut records = load_enabled_jar_records(
                &instance,
                &state,
                &HashSet::from([existing.project_id.clone()]),
                false,
            )?;
            records.push(ActiveJarRecord {
                title: existing.title.clone(),
                metadata,
            });
            validate_jar_mod_compatibility(&records)?;
            fs::rename(&disabled, &active).map_err(|error| {
                format!("启用 Mod「{}」时移动文件失败：{error}", existing.title)
            })?;
        } else {
            let dependents = enabled_dependents(&state, &existing);
            if !dependents.is_empty() {
                return Err(format!(
                    "无法禁用「{}」：已启用的 {} 依赖它，请先禁用依赖方",
                    existing.title,
                    dependents.join("、")
                ));
            }
            if !active.is_file() {
                return Err(format!("启用状态的 Mod 文件缺失：{}", active.display()));
            }
            if disabled.exists() {
                return Err(format!("无法禁用「{}」：目标文件已存在", existing.title));
            }
            verify_mod_file(&active, &existing.sha1, &existing.sha512, existing.size)?;
            fs::rename(&active, &disabled).map_err(|error| {
                format!("禁用 Mod「{}」时移动文件失败：{error}", existing.title)
            })?;
        }
        let updated = state
            .mods
            .get_mut(&project_id)
            .ok_or_else(|| "Mod 状态在操作期间发生变化".to_string())?;
        updated.enabled = enabled;
        if let Err(error) = write_mod_state(&mods_dir, &state) {
            let source = if enabled { &active } else { &disabled };
            let destination = if enabled { &disabled } else { &active };
            let _ = fs::rename(source, destination);
            return Err(error);
        }
        Ok(sorted_mods(&state))
    }

    pub fn delete(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        project_id: &str,
    ) -> Result<Vec<InstalledMod>, String> {
        let instance = resolve_mod_instance(instances, instance_id)?;
        let project_id = validate_api_id(project_id, "Modrinth 项目 ID")?;
        let mods_dir = mods_directory(&instance);
        let _guard = self
            .state_lock
            .lock()
            .map_err(|_| "Mod 状态锁暂时不可用".to_string())?;
        let mut state = load_mod_state(&mods_dir)?;
        let target = state
            .mods
            .get(&project_id)
            .cloned()
            .ok_or_else(|| "要删除的 Mod 尚未安装到此实例".to_string())?;
        let dependents = enabled_dependents(&state, &target);
        if !dependents.is_empty() {
            return Err(format!(
                "无法删除「{}」：已启用的 {} 依赖它，请先禁用或删除依赖方",
                target.title,
                dependents.join("、")
            ));
        }
        let active = mods_dir.join(&target.filename);
        let disabled = disabled_path(&mods_dir, &target.filename);
        let backup_dir = mods_dir.join(format!(
            ".lumen-staging-delete-{}-{}",
            now_millis(),
            NEXT_OPERATION_ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&backup_dir)
            .map_err(|error| format!("创建 Mod 删除备份目录失败：{error}"))?;
        let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (index, path) in [active, disabled].into_iter().enumerate() {
            if !path.exists() {
                continue;
            }
            let backup = backup_dir.join(format!("file-{index}"));
            if let Err(error) = fs::rename(&path, &backup) {
                for (original, moved_backup) in backups.iter().rev() {
                    let _ = fs::rename(moved_backup, original);
                }
                let _ = fs::remove_dir_all(&backup_dir);
                return Err(format!("删除 Mod 文件 {} 失败：{error}", path.display()));
            }
            backups.push((path, backup));
        }
        state.mods.remove(&project_id);
        state.schema_version = STATE_SCHEMA_VERSION;
        if let Err(error) = write_mod_state(&mods_dir, &state) {
            for (original, backup) in backups.iter().rev() {
                let _ = fs::rename(backup, original);
            }
            let _ = fs::remove_dir_all(&backup_dir);
            return Err(error);
        }
        let _ = fs::remove_dir_all(&backup_dir);
        Ok(sorted_mods(&state))
    }

    pub fn prepare_launch(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
    ) -> Result<(), String> {
        let instance = resolve_mod_instance(instances, instance_id)?;
        if instance.mod_loader == "vanilla" {
            return Ok(());
        }
        require_loaded_mod_loader(&instance)?;
        let mods_dir = mods_directory(&instance);
        let _guard = self
            .state_lock
            .lock()
            .map_err(|_| "Mod 状态锁暂时不可用".to_string())?;
        let state = load_mod_state(&mods_dir)?;
        let pack_mods = crate::modpacks::pack_owned_mod_files(&instance)?;
        let mut pack_mods_by_name = HashMap::new();
        for pack_mod in pack_mods {
            let key = pack_mod.filename.to_ascii_lowercase();
            if pack_mods_by_name.insert(key, pack_mod).is_some() {
                return Err("整合包状态包含重复的 Mod 文件名，拒绝启动".to_string());
            }
        }
        for installed in state.mods.values() {
            if pack_mods_by_name.contains_key(&installed.filename.to_ascii_lowercase()) {
                return Err(format!(
                    "Mod 文件名冲突：{} 同时由 Modrinth 模组管理与整合包管理，请移除其中一个后再启动",
                    installed.filename
                ));
            }
        }
        let pack_filenames = pack_mods_by_name.keys().cloned().collect::<HashSet<_>>();
        let allow_external_mods = crate::prism_import::allows_external_mods(&instance);
        validate_mods_directory_layout(&mods_dir, &state, &pack_filenames, allow_external_mods)?;
        let mut records =
            load_enabled_jar_records(&instance, &state, &HashSet::new(), allow_external_mods)?;
        let (loader, loader_version) = require_loaded_mod_loader(&instance)?;
        for pack_mod in pack_mods_by_name.values() {
            if pack_mod.path.parent() != Some(mods_dir.as_path()) {
                return Err(format!(
                    "整合包 Mod「{}」路径不在实例 Mods 目录中，拒绝启动",
                    pack_mod.title
                ));
            }
            verify_mod_file(
                &pack_mod.path,
                &pack_mod.sha1,
                &pack_mod.sha512,
                pack_mod.size,
            )
            .map_err(|error| {
                format!(
                    "整合包 Mod「{}」文件完整性校验失败：{error}",
                    pack_mod.title
                )
            })?;
            let metadata = inspect_mod_jar_for_loader(&pack_mod.path, loader)
                .map_err(|error| format!("整合包 Mod「{}」元数据无效：{error}", pack_mod.title))?;
            validate_jar_constraints(
                &metadata,
                &pack_mod.title,
                &instance.minecraft_version,
                loader,
                loader_version,
            )?;
            records.push(ActiveJarRecord {
                title: pack_mod.title.clone(),
                metadata,
            });
        }
        if allow_external_mods {
            let claimed_filenames = state
                .mods
                .values()
                .map(|installed| installed.filename.to_ascii_lowercase())
                .chain(pack_filenames.iter().cloned())
                .collect::<HashSet<_>>();
            records.extend(load_external_jar_records(
                &instance,
                loader,
                loader_version,
                &claimed_filenames,
            )?);
        }
        validate_jar_mod_compatibility(&records)?;
        Ok(())
    }
}

fn enabled_dependents(state: &PersistedMods, target: &InstalledMod) -> Vec<String> {
    state
        .mods
        .values()
        .filter(|other| other.enabled && other.project_id != target.project_id)
        .filter(|other| {
            other.dependencies.iter().any(|dependency| {
                dependency.dependency_type == "required"
                    && (dependency.project_id.as_deref() == Some(target.project_id.as_str())
                        || (dependency.project_id.is_none()
                            && dependency.version_id.as_deref()
                                == Some(target.version_id.as_str())))
            })
        })
        .map(|other| other.title.clone())
        .collect()
}

fn validate_mods_directory_layout(
    mods_dir: &Path,
    state: &PersistedMods,
    pack_filenames: &HashSet<String>,
    allow_external_mods: bool,
) -> Result<(), String> {
    let mut tracked = HashMap::new();
    for installed in state.mods.values() {
        let key = installed.filename.to_ascii_lowercase();
        if tracked.insert(key, installed).is_some() {
            return Err(format!("Mod 状态包含重复文件名：{}", installed.filename));
        }
    }

    match fs::read_dir(mods_dir) {
        Ok(entries) => {
            for entry in entries {
                let entry = entry.map_err(|error| format!("读取 Mods 目录失败：{error}"))?;
                let name = entry.file_name().to_string_lossy().to_string();
                let lower = name.to_ascii_lowercase();
                let file_type = entry
                    .file_type()
                    .map_err(|error| format!("读取 Mod 文件类型 {name} 失败：{error}"))?;
                if lower.starts_with(".lumen-staging-") {
                    continue;
                }
                if !lower.ends_with(".jar") {
                    continue;
                }
                if !file_type.is_file() {
                    return Err(format!("Mods 目录中的 {name} 不是普通 JAR 文件，拒绝启动"));
                }
                match tracked.get(&lower) {
                    None if pack_filenames.contains(&lower) => {}
                    None if allow_external_mods => {}
                    None => {
                        return Err(format!(
                            "检测到未由 LUMEN 跟踪的活动 Mod JAR：{name}；请移除该文件或通过模组页重新安装后再启动"
                        ));
                    }
                    Some(installed) if !installed.enabled => {
                        return Err(format!(
                            "「{}」状态为已禁用，但活动 JAR {name} 仍存在；拒绝启动",
                            installed.title
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("读取 Mods 目录失败：{error}")),
    }

    for installed in state.mods.values().filter(|installed| installed.enabled) {
        let residue = disabled_path(mods_dir, &installed.filename);
        if residue.exists() {
            return Err(format!(
                "「{}」处于启用状态，但发现残留的禁用文件 {}；请重新安装或清理后再启动",
                installed.title,
                residue.display()
            ));
        }
    }
    Ok(())
}

fn load_enabled_jar_records(
    instance: &ManagedInstance,
    state: &PersistedMods,
    excluded_project_ids: &HashSet<String>,
    allow_external_mods: bool,
) -> Result<Vec<ActiveJarRecord>, String> {
    let (loader, loader_version) = require_loaded_mod_loader(instance)?;
    let mods_dir = mods_directory(instance);
    let mut records = Vec::new();
    for existing in state.mods.values().filter(|installed| installed.enabled) {
        if excluded_project_ids.contains(&existing.project_id) {
            continue;
        }
        let path = mods_dir.join(&existing.filename);
        verify_mod_file(&path, &existing.sha1, &existing.sha512, existing.size).map_err(
            |error| {
                format!(
                    "已启用 Mod「{}」文件完整性校验失败：{error}",
                    existing.title
                )
            },
        )?;
        let metadata = inspect_mod_jar_for_loader(&path, loader)?;
        validate_jar_constraints(
            &metadata,
            &existing.title,
            &instance.minecraft_version,
            loader,
            loader_version,
        )?;
        if !allow_external_mods {
            check_enabled_mod_dependencies(state, existing)?;
        }
        records.push(ActiveJarRecord {
            title: existing.title.clone(),
            metadata,
        });
    }
    Ok(records)
}

fn load_external_jar_records(
    instance: &ManagedInstance,
    loader: &str,
    loader_version: &str,
    claimed_filenames: &HashSet<String>,
) -> Result<Vec<ActiveJarRecord>, String> {
    let mods_dir = mods_directory(instance);
    let entries = match fs::read_dir(&mods_dir) {
        Ok(entries) => entries
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("读取 Mods 目录失败：{error}"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("读取 Mods 目录失败：{error}")),
    };
    let mut records = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().to_string();
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".jar") || claimed_filenames.contains(&lower) {
            continue;
        }
        let path = entry.path();
        let metadata = inspect_mod_jar_for_loader(&path, loader)
            .map_err(|error| format!("导入的外部 Mod「{name}」元数据无效：{error}"))?;
        validate_jar_constraints(
            &metadata,
            &name,
            &instance.minecraft_version,
            loader,
            loader_version,
        )?;
        records.push(ActiveJarRecord {
            title: name,
            metadata,
        });
    }
    Ok(records)
}

fn check_enabled_mod_dependencies(
    state: &PersistedMods,
    target: &InstalledMod,
) -> Result<(), String> {
    for dependency in &target.dependencies {
        if dependency.dependency_type == "required" {
            let project_id = dependency
                .project_id
                .as_deref()
                .ok_or_else(|| format!("「{}」的必需依赖缺少项目 ID，请重新安装", target.title))?;
            let installed = state.mods.get(project_id).ok_or_else(|| {
                format!(
                    "「{}」缺少必需依赖 {project_id}，请先安装依赖",
                    target.title
                )
            })?;
            if !installed.enabled {
                return Err(format!(
                    "「{}」依赖的「{}」当前已禁用，请先启用依赖",
                    target.title, installed.title
                ));
            }
            if let Some(required_version) = dependency.version_id.as_deref() {
                if installed.version_id != required_version {
                    return Err(format!(
                        "「{}」要求依赖版本 {}，但当前安装的是 {}",
                        target.title, required_version, installed.version_id
                    ));
                }
            }
        } else if dependency.dependency_type == "incompatible" {
            if let Some(project_id) = dependency.project_id.as_deref() {
                if let Some(conflict) = state
                    .mods
                    .get(project_id)
                    .filter(|installed| installed.enabled)
                {
                    return Err(format!(
                        "「{}」声明与已启用的「{}」不兼容",
                        target.title, conflict.title
                    ));
                }
            }
            if let Some(version_id) = dependency.version_id.as_deref() {
                if let Some(conflict) = state
                    .mods
                    .values()
                    .find(|installed| installed.enabled && installed.version_id == version_id)
                {
                    return Err(format!(
                        "「{}」声明与已启用的「{}」版本 {} 不兼容",
                        target.title, conflict.title, conflict.version_number
                    ));
                }
            }
        }
    }
    Ok(())
}

fn check_other_mods_incompatible_with(
    state: &PersistedMods,
    target: &InstalledMod,
) -> Result<(), String> {
    for other in state
        .mods
        .values()
        .filter(|other| other.enabled && other.project_id != target.project_id)
    {
        for dependency in &other.dependencies {
            if dependency.dependency_type != "incompatible" {
                continue;
            }
            let by_project = dependency.project_id.as_deref() == Some(target.project_id.as_str());
            let by_version = dependency.project_id.is_none()
                && dependency.version_id.as_deref() == Some(target.version_id.as_str());
            if by_project || by_version {
                return Err(format!(
                    "已启用的「{}」声明与「{}」不兼容，无法启用",
                    other.title, target.title
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
fn inspect_mod_jar(path: &Path) -> Result<ModJarMetadata, String> {
    inspect_mod_jar_with_loader(path, "fabric")
}

fn inspect_mod_jar_for_loader(path: &Path, loader: &str) -> Result<ModJarMetadata, String> {
    inspect_mod_jar_with_loader(path, loader)
}

fn inspect_mod_jar_with_loader(path: &Path, loader: &str) -> Result<ModJarMetadata, String> {
    let file = File::open(path)
        .map_err(|error| format!("打开 Mod JAR {} 失败：{error}", path.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|_| format!("Mod 文件不是有效的 JAR：{}", path.display()))?;
    archive
        .validate_header_consistency()
        .map_err(|error| format!("Mod 文件头信息不一致：{}：{error}", path.display()))?;
    inspect_mod_jar_archive(&mut archive, &path.display().to_string(), 0, loader)
}

fn inspect_mod_jar_archive<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    label: &str,
    depth: usize,
    loader: &str,
) -> Result<ModJarMetadata, String> {
    let (value, mut metadata, format) = read_mod_metadata(archive, label, loader)?;
    if depth >= MAX_NESTED_DEPTH {
        return Ok(metadata);
    }

    let nested_paths = extract_nested_jar_paths(value.as_ref(), format, label)?;
    if nested_paths.len() > MAX_EMBEDDED_MODS {
        return Err(format!(
            "{label} 声明了过多内嵌 JAR，超过安全限制 {MAX_EMBEDDED_MODS}"
        ));
    }

    for nested_path in nested_paths {
        if metadata.embedded.len() >= MAX_EMBEDDED_MODS {
            return Err(format!(
                "{label} 的内嵌 Mod 数量超过安全限制 {MAX_EMBEDDED_MODS}"
            ));
        }
        let bytes = read_archive_entry_limited(
            archive,
            &nested_path,
            MAX_NESTED_JAR_BYTES,
            &format!("{label}!{nested_path}"),
        )?;
        let nested_label = format!("{label}!{nested_path}");
        let mut nested_archive = ZipArchive::new(Cursor::new(bytes))
            .map_err(|_| format!("内嵌 JAR 无效：{nested_label}"))?;
        nested_archive
            .validate_header_consistency()
            .map_err(|error| format!("内嵌 JAR 头信息不一致：{nested_label}：{error}"))?;
        let nested =
            inspect_mod_jar_archive(&mut nested_archive, &nested_label, depth + 1, loader)?;
        if nested.format == ModMetadataFormat::Quilt || nested.contains_quilt_only {
            metadata.contains_quilt_only = true;
        }
        metadata.embedded.push(JarModIdentity {
            id: nested.id.clone(),
            version: nested.version.clone(),
            provides: nested.provides.clone(),
        });
        metadata.embedded.extend(nested.embedded);
        if metadata.embedded.len() > MAX_EMBEDDED_MODS {
            return Err(format!(
                "{label} 的内嵌 Mod 数量超过安全限制 {MAX_EMBEDDED_MODS}"
            ));
        }
        metadata
            .loader_constraints
            .extend(nested.loader_constraints);
        metadata
            .minecraft_constraints
            .extend(nested.minecraft_constraints);
        metadata.loader_breaks.extend(nested.loader_breaks);
        metadata.minecraft_breaks.extend(nested.minecraft_breaks);
        metadata.mod_dependencies.extend(nested.mod_dependencies);
        metadata.mod_breaks.extend(nested.mod_breaks);
    }
    Ok(metadata)
}

fn extract_nested_jar_paths(
    value: Option<&Value>,
    format: ModMetadataFormat,
    label: &str,
) -> Result<Vec<String>, String> {
    if format == ModMetadataFormat::Forge {
        return Ok(Vec::new());
    }
    let value = value.ok_or_else(|| format!("{label} 缺少可用于解析内嵌 JAR 的元数据对象"))?;
    let jars = match format {
        ModMetadataFormat::Fabric => value.get("jars"),
        ModMetadataFormat::Quilt => value
            .get("quilt_loader")
            .and_then(|loader| loader.get("jars")),
        ModMetadataFormat::Forge => unreachable!(),
    };
    let Some(jars) = jars else {
        return Ok(Vec::new());
    };
    let items = jars
        .as_array()
        .ok_or_else(|| format!("{label} 的 jars 字段不是数组"))?;
    let mut result = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let path = match item {
            Value::String(path) => Some(path.trim()),
            Value::Object(_) => item.get("file").and_then(Value::as_str).map(str::trim),
            _ => None,
        }
        .filter(|path| !path.is_empty())
        .ok_or_else(|| format!("{label} 的 jars[{index}] 缺少有效的内嵌 JAR 路径"))?;
        result.push(path.to_string());
    }
    Ok(result)
}

fn read_mod_metadata<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    label: &str,
    loader: &str,
) -> Result<(Option<Value>, ModJarMetadata, ModMetadataFormat), String> {
    if loader == "forge" {
        let bytes = read_archive_entry_limited(
            archive,
            "META-INF/mods.toml",
            MAX_MOD_METADATA_BYTES,
            label,
        )
        .map_err(|_| format!("该 JAR 缺少 META-INF/mods.toml，不是有效的 Forge Mod：{label}"))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| format!("{label} 的 META-INF/mods.toml 不是有效 UTF-8 文本"))?;
        let jar_version = read_jar_manifest_version(archive);
        let metadata = parse_forge_mod_metadata(text, jar_version.as_deref(), label)?;
        return Ok((None, metadata, ModMetadataFormat::Forge));
    }
    let prefer_quilt = loader == "quilt";
    let has_fabric = archive.by_name("fabric.mod.json").is_ok();
    let has_quilt = archive.by_name("quilt.mod.json").is_ok();
    let (filename, format) = if prefer_quilt && has_quilt {
        ("quilt.mod.json", ModMetadataFormat::Quilt)
    } else if has_fabric {
        ("fabric.mod.json", ModMetadataFormat::Fabric)
    } else if has_quilt {
        ("quilt.mod.json", ModMetadataFormat::Quilt)
    } else {
        return Err(
            "该 JAR 缺少 fabric.mod.json 或 quilt.mod.json，不是有效的 Fabric/Quilt Mod"
                .to_string(),
        );
    };
    let bytes = read_archive_entry_limited(archive, filename, MAX_MOD_METADATA_BYTES, label)?;
    let value =
        serde_json::from_slice(&bytes).map_err(|_| format!("{label} 的 {filename} 格式无效"))?;
    let metadata = match format {
        ModMetadataFormat::Fabric => parse_fabric_mod_metadata(&value, label)?,
        ModMetadataFormat::Quilt => parse_quilt_mod_metadata(&value, label)?,
        ModMetadataFormat::Forge => unreachable!(),
    };
    Ok((Some(value), metadata, format))
}

fn read_archive_entry_limited<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: u64,
    label: &str,
) -> Result<Vec<u8>, String> {
    let mut entry = archive
        .by_name(name)
        .map_err(|_| format!("{label} 缺少 {name}"))?;
    if entry.size() > limit {
        return Err(format!("{label} 的 {name} 大小异常，拒绝读取"));
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry
        .by_ref()
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("读取 {label} 的 {name} 失败：{error}"))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{label} 的 {name} 大小超过安全限制"));
    }
    Ok(bytes)
}

fn read_jar_manifest_version<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
) -> Option<String> {
    let bytes = {
        let mut entry = archive.by_name("META-INF/MANIFEST.MF").ok()?;
        if entry.size() > MAX_MOD_METADATA_BYTES {
            return None;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes).ok()?;
        bytes
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut unfolded = String::new();
    for raw in text.lines() {
        if let Some(continuation) = raw.strip_prefix(' ') {
            unfolded.push_str(continuation);
        } else {
            unfolded.push('\n');
            unfolded.push_str(raw);
        }
    }
    let mut headers = HashMap::new();
    for line in unfolded.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if !value.is_empty() {
            headers.insert(key.trim().to_ascii_lowercase(), value.to_string());
        }
    }
    [
        "implementation-version",
        "specification-version",
        "bundle-version",
    ]
    .into_iter()
    .find_map(|key| headers.get(key).cloned())
}

#[derive(Debug)]
struct ForgeModEntry {
    id: String,
    version: String,
    name: String,
    line: usize,
}

#[derive(Debug)]
struct ForgeDependencyEntry {
    _owner: String,
    mod_id: String,
    mandatory: Option<bool>,
    version_range: String,
    side: Option<String>,
    line: usize,
}

#[derive(Debug)]
enum ForgeTomlSection {
    Root,
    Mods,
    Dependencies,
    Other,
}

#[derive(Debug)]
enum TomlScalar {
    String(String),
    Bool(bool),
    Bare(String),
}

fn parse_forge_mod_metadata(
    text: &str,
    jar_version: Option<&str>,
    label: &str,
) -> Result<ModJarMetadata, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut mod_loader = String::new();
    let mut loader_version = String::new();
    let mut mods: Vec<ForgeModEntry> = Vec::new();
    let mut dependencies: Vec<ForgeDependencyEntry> = Vec::new();
    let mut section = ForgeTomlSection::Root;
    let mut multiline_delimiter: Option<&'static str> = None;

    for (index, raw_line) in text.lines().enumerate() {
        let line_number = index + 1;
        let raw_line = raw_line.trim();
        if let Some(delimiter) = multiline_delimiter {
            if raw_line.contains(delimiter) {
                multiline_delimiter = None;
            }
            continue;
        }
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line
            .strip_prefix("[[")
            .and_then(|value| value.strip_suffix("]]"))
        {
            let header = header.trim();
            if header == "mods" {
                mods.push(ForgeModEntry {
                    id: String::new(),
                    version: String::new(),
                    name: String::new(),
                    line: line_number,
                });
                section = ForgeTomlSection::Mods;
            } else if let Some(owner) = header.strip_prefix("dependencies.") {
                let owner = normalize_toml_key(owner.trim());
                if owner.is_empty() {
                    return Err(format!(
                        "{label} 的 META-INF/mods.toml 第 {line_number} 行缺少依赖所属 Mod ID"
                    ));
                }
                dependencies.push(ForgeDependencyEntry {
                    _owner: owner,
                    mod_id: String::new(),
                    mandatory: None,
                    version_range: String::new(),
                    side: None,
                    line: line_number,
                });
                section = ForgeTomlSection::Dependencies;
            } else {
                section = ForgeTomlSection::Other;
            }
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = ForgeTomlSection::Other;
            continue;
        }
        let Some((key, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "{label} 的 META-INF/mods.toml 第 {line_number} 行格式无效"
            ));
        };
        let key = normalize_toml_key(key.trim());
        let raw_value = raw_value.trim();
        if raw_value.starts_with("'''") || raw_value.starts_with("\"\"\"") {
            let delimiter = if raw_value.starts_with("'''") {
                "'''"
            } else {
                "\"\"\""
            };
            if raw_value[3..].contains(delimiter) {
                continue;
            }
            multiline_delimiter = Some(delimiter);
            continue;
        }
        let value = parse_toml_scalar(raw_value, label, line_number)?;
        match &section {
            ForgeTomlSection::Root => match key.as_str() {
                "modLoader" => mod_loader = toml_string(value, label, line_number, "modLoader")?,
                "loaderVersion" => {
                    loader_version = toml_string(value, label, line_number, "loaderVersion")?
                }
                _ => {}
            },
            ForgeTomlSection::Mods => {
                let entry = mods
                    .last_mut()
                    .ok_or_else(|| format!("{label} 的 META-INF/mods.toml 缺少 [[mods]] 表头"))?;
                match key.as_str() {
                    "modId" => entry.id = toml_string(value, label, line_number, "modId")?,
                    "version" => entry.version = toml_string(value, label, line_number, "version")?,
                    "displayName" => {
                        entry.name = toml_string(value, label, line_number, "displayName")?
                    }
                    _ => {}
                }
            }
            ForgeTomlSection::Dependencies => {
                let entry = dependencies.last_mut().ok_or_else(|| {
                    format!("{label} 的 META-INF/mods.toml 缺少 [[dependencies]] 表头")
                })?;
                match key.as_str() {
                    "modId" => entry.mod_id = toml_string(value, label, line_number, "modId")?,
                    "mandatory" => {
                        entry.mandatory = Some(toml_bool(value, label, line_number, "mandatory")?)
                    }
                    "versionRange" => {
                        entry.version_range =
                            toml_string(value, label, line_number, "versionRange")?
                    }
                    "side" => entry.side = Some(toml_string(value, label, line_number, "side")?),
                    _ => {}
                }
            }
            ForgeTomlSection::Other => {}
        }
    }

    if mod_loader.trim().is_empty() {
        return Err(format!("{label} 的 META-INF/mods.toml 缺少 modLoader"));
    }
    let normalized_loader = mod_loader.trim().to_ascii_lowercase();
    if !matches!(normalized_loader.as_str(), "javafml" | "lowcodefml") {
        return Err(format!(
            "不兼容：{label} 使用不受支持的 Forge 语言加载器 {}",
            mod_loader.trim()
        ));
    }
    let loader_version = loader_version.trim();
    if loader_version.is_empty() {
        return Err(format!("{label} 的 META-INF/mods.toml 缺少 loaderVersion"));
    }
    let primary = mods
        .first()
        .ok_or_else(|| format!("{label} 的 META-INF/mods.toml 缺少 [[mods]]"))?;
    let id = primary.id.trim();
    if id.is_empty() {
        return Err(format!(
            "{label} 的 META-INF/mods.toml 第 {} 行缺少 modId",
            primary.line
        ));
    }
    let version = expand_forge_version(primary.version.trim(), jar_version);
    if version.is_empty() {
        return Err(format!(
            "{label} 的 META-INF/mods.toml 第 {} 行缺少 version",
            primary.line
        ));
    }
    let name = if primary.name.trim().is_empty() {
        id.to_string()
    } else {
        primary.name.trim().to_string()
    };
    let mut embedded = Vec::new();
    for entry in mods.iter().skip(1) {
        let embedded_id = entry.id.trim();
        if embedded_id.is_empty() {
            return Err(format!(
                "{label} 的 META-INF/mods.toml 第 {} 行缺少 modId",
                entry.line
            ));
        }
        let embedded_version = expand_forge_version(entry.version.trim(), jar_version);
        if embedded_version.is_empty() {
            return Err(format!(
                "{label} 的 META-INF/mods.toml 第 {} 行缺少 version",
                entry.line
            ));
        }
        embedded.push(JarModIdentity {
            id: embedded_id.to_string(),
            version: embedded_version,
            provides: Vec::new(),
        });
    }

    let mut metadata = ModJarMetadata {
        format: ModMetadataFormat::Forge,
        id: id.to_string(),
        version,
        name,
        environment: None,
        loader_constraints: vec![loader_version.to_string()],
        minecraft_constraints: Vec::new(),
        loader_breaks: Vec::new(),
        minecraft_breaks: Vec::new(),
        mod_dependencies: Vec::new(),
        mod_breaks: Vec::new(),
        provides: Vec::new(),
        embedded,
        contains_quilt_only: false,
    };
    for dependency in dependencies {
        let mandatory = dependency.mandatory.ok_or_else(|| {
            format!(
                "{label} 的 META-INF/mods.toml 第 {} 行依赖缺少 mandatory",
                dependency.line
            )
        })?;
        if !mandatory {
            continue;
        }
        let side = dependency
            .side
            .as_deref()
            .unwrap_or("BOTH")
            .trim()
            .to_ascii_uppercase();
        if !matches!(side.as_str(), "BOTH" | "CLIENT" | "SERVER") {
            return Err(format!(
                "{label} 的 META-INF/mods.toml 第 {} 行依赖 side 无效：{side}",
                dependency.line
            ));
        }
        if side == "SERVER" {
            continue;
        }
        let dependency_id = dependency.mod_id.trim();
        if dependency_id.is_empty() {
            return Err(format!(
                "{label} 的 META-INF/mods.toml 第 {} 行依赖缺少 modId",
                dependency.line
            ));
        }
        let range = dependency.version_range.trim();
        if range.is_empty() {
            return Err(format!(
                "{label} 的 META-INF/mods.toml 第 {} 行依赖 {} 缺少 versionRange",
                dependency.line, dependency_id
            ));
        }
        match dependency_id {
            "minecraft" => metadata.minecraft_constraints.push(range.to_string()),
            "forge" => metadata.loader_constraints.push(range.to_string()),
            "java" | "javafml" | "lowcodefml" => {}
            other => metadata.mod_dependencies.push(JarModRequirement {
                id: other.to_string(),
                constraint: range.to_string(),
            }),
        }
    }
    Ok(metadata)
}

fn expand_forge_version(raw: &str, jar_version: Option<&str>) -> String {
    let fallback = jar_version
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("0");
    let expanded = raw
        .replace("${file.jarVersion}", fallback)
        .replace("${version}", fallback);
    if expanded.contains("${") {
        fallback.to_string()
    } else {
        expanded
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_basic_string = false;
    let mut in_literal_string = false;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if in_basic_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_basic_string = false;
            }
            continue;
        }
        if in_literal_string {
            if character == '\'' {
                in_literal_string = false;
            }
            continue;
        }
        match character {
            '"' => in_basic_string = true,
            '\'' => in_literal_string = true,
            '#' => return &line[..index],
            _ => {}
        }
    }
    line
}

fn normalize_toml_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_toml_scalar(raw: &str, label: &str, line: usize) -> Result<TomlScalar, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err(format!("{label} 的 META-INF/mods.toml 第 {line} 行缺少值"));
    }
    if let Some(inner) = raw.strip_prefix('"') {
        let Some(inner) = inner.strip_suffix('"') else {
            return Err(format!(
                "{label} 的 META-INF/mods.toml 第 {line} 行字符串未闭合"
            ));
        };
        return Ok(TomlScalar::String(unescape_toml_basic_string(
            inner, label, line,
        )?));
    }
    if let Some(inner) = raw.strip_prefix('\'') {
        let Some(inner) = inner.strip_suffix('\'') else {
            return Err(format!(
                "{label} 的 META-INF/mods.toml 第 {line} 行字符串未闭合"
            ));
        };
        return Ok(TomlScalar::String(inner.to_string()));
    }
    match raw {
        "true" => Ok(TomlScalar::Bool(true)),
        "false" => Ok(TomlScalar::Bool(false)),
        _ => Ok(TomlScalar::Bare(raw.to_string())),
    }
}

fn unescape_toml_basic_string(raw: &str, label: &str, line: usize) -> Result<String, String> {
    let mut result = String::with_capacity(raw.len());
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        let escaped = characters
            .next()
            .ok_or_else(|| format!("{label} 的 META-INF/mods.toml 第 {line} 行字符串转义无效"))?;
        match escaped {
            'b' => result.push('\u{0008}'),
            't' => result.push('\t'),
            'n' => result.push('\n'),
            'f' => result.push('\u{000c}'),
            'r' => result.push('\r'),
            '"' => result.push('"'),
            '\\' => result.push('\\'),
            _ => {
                return Err(format!(
                    "{label} 的 META-INF/mods.toml 第 {line} 行包含不支持的转义 \\{escaped}"
                ))
            }
        }
    }
    Ok(result)
}

fn toml_string(value: TomlScalar, label: &str, line: usize, key: &str) -> Result<String, String> {
    match value {
        TomlScalar::String(value) | TomlScalar::Bare(value) => Ok(value.trim().to_string()),
        TomlScalar::Bool(_) => Err(format!(
            "{label} 的 META-INF/mods.toml 第 {line} 行 {key} 必须是字符串"
        )),
    }
}

fn toml_bool(value: TomlScalar, label: &str, line: usize, key: &str) -> Result<bool, String> {
    match value {
        TomlScalar::Bool(value) => Ok(value),
        TomlScalar::Bare(value) if value == "true" => Ok(true),
        TomlScalar::Bare(value) if value == "false" => Ok(false),
        _ => Err(format!(
            "{label} 的 META-INF/mods.toml 第 {line} 行 {key} 必须是布尔值"
        )),
    }
}

fn parse_fabric_mod_metadata(value: &Value, label: &str) -> Result<ModJarMetadata, String> {
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("{label} 的 fabric.mod.json 缺少 Mod ID"))?
        .to_string();
    let version = value
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .ok_or_else(|| format!("{label} 的 fabric.mod.json 缺少 Mod 版本"))?
        .to_string();
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&id)
        .to_string();
    let environment = value
        .get("environment")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut metadata = ModJarMetadata {
        format: ModMetadataFormat::Fabric,
        id,
        version,
        name,
        environment,
        loader_constraints: Vec::new(),
        minecraft_constraints: Vec::new(),
        loader_breaks: Vec::new(),
        minecraft_breaks: Vec::new(),
        mod_dependencies: Vec::new(),
        mod_breaks: Vec::new(),
        provides: parse_fabric_provides(value, label)?,
        embedded: Vec::new(),
        contains_quilt_only: false,
    };
    parse_object_constraints(
        value.get("depends"),
        "fabric.mod.json",
        "depends",
        label,
        &mut metadata.minecraft_constraints,
        &mut metadata.loader_constraints,
        &mut metadata.mod_dependencies,
    )?;
    parse_object_constraints(
        value.get("breaks"),
        "fabric.mod.json",
        "breaks",
        label,
        &mut metadata.minecraft_breaks,
        &mut metadata.loader_breaks,
        &mut metadata.mod_breaks,
    )?;
    Ok(metadata)
}

fn parse_quilt_mod_metadata(value: &Value, label: &str) -> Result<ModJarMetadata, String> {
    let loader = value
        .get("quilt_loader")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{label} 的 quilt.mod.json 缺少 quilt_loader 对象"))?;
    let id = loader
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("{label} 的 quilt.mod.json 缺少 Mod ID"))?
        .to_string();
    let version = loader
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .ok_or_else(|| format!("{label} 的 quilt.mod.json 缺少 Mod 版本"))?
        .to_string();
    let name = loader
        .get("metadata")
        .and_then(|metadata| metadata.get("name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&id)
        .to_string();
    let environment = value
        .get("minecraft")
        .and_then(|minecraft| minecraft.get("environment"))
        .and_then(Value::as_str)
        .or_else(|| {
            loader
                .get("minecraft")
                .and_then(|minecraft| minecraft.get("environment"))
                .and_then(Value::as_str)
        })
        .map(str::to_string);
    let mut metadata = ModJarMetadata {
        format: ModMetadataFormat::Quilt,
        id,
        version,
        name,
        environment,
        loader_constraints: Vec::new(),
        minecraft_constraints: Vec::new(),
        loader_breaks: Vec::new(),
        minecraft_breaks: Vec::new(),
        mod_dependencies: Vec::new(),
        mod_breaks: Vec::new(),
        provides: parse_quilt_provides(loader.get("provides"), label)?,
        embedded: Vec::new(),
        contains_quilt_only: false,
    };
    parse_quilt_constraints(
        loader.get("depends"),
        "depends",
        label,
        &mut metadata.minecraft_constraints,
        &mut metadata.loader_constraints,
        &mut metadata.mod_dependencies,
    )?;
    parse_quilt_constraints(
        loader.get("breaks"),
        "breaks",
        label,
        &mut metadata.minecraft_breaks,
        &mut metadata.loader_breaks,
        &mut metadata.mod_breaks,
    )?;
    Ok(metadata)
}

fn parse_fabric_provides(value: &Value, label: &str) -> Result<Vec<String>, String> {
    let Some(provides) = value.get("provides") else {
        return Ok(Vec::new());
    };
    let items = provides
        .as_array()
        .ok_or_else(|| format!("{label} 的 fabric.mod.json provides 格式无效"))?;
    let mut result = Vec::new();
    for item in items {
        let provided = item
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{label} 的 fabric.mod.json provides 包含无效 ID"))?;
        if !result.iter().any(|existing| existing == provided) {
            result.push(provided.to_string());
        }
    }
    Ok(result)
}

fn parse_quilt_provides(provides: Option<&Value>, label: &str) -> Result<Vec<String>, String> {
    let Some(provides) = provides else {
        return Ok(Vec::new());
    };
    let items = provides
        .as_array()
        .ok_or_else(|| format!("{label} 的 quilt.mod.json provides 格式无效"))?;
    let mut result = Vec::new();
    for item in items {
        let provided = match item {
            Value::String(id) => Some(id.as_str()),
            Value::Object(_) => item.get("id").and_then(Value::as_str),
            _ => None,
        }
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{label} 的 quilt.mod.json provides 包含无效 ID"))?;
        if !result.iter().any(|existing| existing == provided) {
            result.push(provided.to_string());
        }
    }
    Ok(result)
}

fn parse_object_constraints(
    section: Option<&Value>,
    document: &str,
    section_name: &str,
    label: &str,
    minecraft_target: &mut Vec<String>,
    loader_target: &mut Vec<String>,
    mod_target: &mut Vec<JarModRequirement>,
) -> Result<(), String> {
    let Some(section) = section else {
        return Ok(());
    };
    let entries = section
        .as_object()
        .ok_or_else(|| format!("{label} 的 {document} {section_name} 不是对象"))?;
    for (id, value) in entries {
        let id = id.trim();
        if id.is_empty() {
            return Err(format!(
                "{label} 的 {document} {section_name} 包含空 Mod ID"
            ));
        }
        let Some(constraint) = parse_constraint_value(value, document, section_name, id)? else {
            continue;
        };
        record_jar_constraint(id, constraint, minecraft_target, loader_target, mod_target);
    }
    Ok(())
}

fn parse_quilt_constraints(
    section: Option<&Value>,
    section_name: &str,
    label: &str,
    minecraft_target: &mut Vec<String>,
    loader_target: &mut Vec<String>,
    mod_target: &mut Vec<JarModRequirement>,
) -> Result<(), String> {
    let Some(section) = section else {
        return Ok(());
    };
    if section.is_object() {
        return parse_object_constraints(
            Some(section),
            "quilt.mod.json",
            section_name,
            label,
            minecraft_target,
            loader_target,
            mod_target,
        );
    }
    let entries = section
        .as_array()
        .ok_or_else(|| format!("{label} 的 quilt.mod.json {section_name} 格式无效"))?;
    for (index, entry) in entries.iter().enumerate() {
        let object = entry
            .as_object()
            .ok_or_else(|| format!("{label} 的 quilt.mod.json {section_name}[{index}] 不是对象"))?;
        if object
            .get("optional")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || object.get("unless").is_some()
        {
            continue;
        }
        let id = object
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                format!("{label} 的 quilt.mod.json {section_name}[{index}] 缺少 Mod ID")
            })?;
        let constraint = match object.get("versions") {
            Some(value) => parse_constraint_value(value, "quilt.mod.json", section_name, id)?
                .unwrap_or_else(|| "*".to_string()),
            None => "*".to_string(),
        };
        record_jar_constraint(id, constraint, minecraft_target, loader_target, mod_target);
    }
    Ok(())
}

fn record_jar_constraint(
    id: &str,
    constraint: String,
    minecraft_target: &mut Vec<String>,
    loader_target: &mut Vec<String>,
    mod_target: &mut Vec<JarModRequirement>,
) {
    match id {
        "minecraft" => minecraft_target.push(constraint),
        "fabricloader" | "fabric-loader" | "quilt_loader" | "quilt-loader" => {
            loader_target.push(constraint)
        }
        "java" => {}
        _ => mod_target.push(JarModRequirement {
            id: id.to_string(),
            constraint,
        }),
    }
}

fn parse_constraint_value(
    value: &Value,
    document: &str,
    section_name: &str,
    id: &str,
) -> Result<Option<String>, String> {
    match value {
        Value::String(constraint) => {
            let trimmed = constraint.trim();
            if trimmed.is_empty() {
                return Err(format!("{document} 的 {section_name}.{id} 约束为空"));
            }
            Ok(Some(trimmed.to_string()))
        }
        Value::Array(items) => {
            let mut constraints = Vec::new();
            for item in items {
                let constraint = item.as_str().map(str::trim).unwrap_or_default();
                if constraint.is_empty() {
                    return Err(format!("{document} 的 {section_name}.{id} 包含无效约束"));
                }
                constraints.push(constraint.to_string());
            }
            if constraints.is_empty() {
                Ok(None)
            } else {
                Ok(Some(constraints.join(" || ")))
            }
        }
        _ => Err(format!("{document} 的 {section_name}.{id} 约束格式无效")),
    }
}

fn validate_jar_constraints(
    metadata: &ModJarMetadata,
    title: &str,
    minecraft_version: &str,
    loader: &str,
    loader_version: &str,
) -> Result<(), String> {
    if loader == "forge" && metadata.format != ModMetadataFormat::Forge {
        return Err(format!(
            "不兼容：「{}」不包含 Forge META-INF/mods.toml 元数据",
            title
        ));
    }
    if loader != "forge" && metadata.format == ModMetadataFormat::Forge {
        return Err(format!(
            "不兼容：「{}」是 Forge Mod，不能用于 {} 实例",
            title, loader
        ));
    }
    if loader == "fabric"
        && (metadata.format == ModMetadataFormat::Quilt || metadata.contains_quilt_only)
    {
        return Err(format!(
            "不兼容：「{}」包含原生 Quilt Mod 元数据，不能用于 Fabric 实例",
            title
        ));
    }
    if metadata
        .environment
        .as_deref()
        .is_some_and(|environment| environment.eq_ignore_ascii_case("server"))
    {
        return Err(format!("「{}」声明仅支持服务端，不能用于客户端实例", title));
    }
    for constraint in &metadata.loader_constraints {
        if !version_matches_constraint(loader_version, constraint)? {
            return Err(format!(
                "不兼容：「{}」要求 {} Loader {}，当前安装 {} {}",
                title, loader, constraint, loader, loader_version
            ));
        }
    }
    for constraint in &metadata.minecraft_constraints {
        if !version_matches_constraint(minecraft_version, constraint)? {
            return Err(format!(
                "不兼容：「{}」要求 Minecraft {}，当前实例为 {}",
                title, constraint, minecraft_version
            ));
        }
    }
    for constraint in &metadata.loader_breaks {
        if version_matches_constraint(loader_version, constraint)? {
            return Err(format!(
                "不兼容：「{}」明确声明不支持当前 {} Loader {}（冲突范围 {}）",
                title, loader, loader_version, constraint
            ));
        }
    }
    for constraint in &metadata.minecraft_breaks {
        if version_matches_constraint(minecraft_version, constraint)? {
            return Err(format!(
                "不兼容：「{}」明确声明不支持 Minecraft {}（冲突范围 {}）",
                title, minecraft_version, constraint
            ));
        }
    }
    let _ = (&metadata.id, &metadata.version, &metadata.name);
    Ok(())
}

fn validate_jar_mod_compatibility(records: &[ActiveJarRecord]) -> Result<(), String> {
    let mut identities: Vec<(usize, JarModIdentity)> = Vec::new();
    for (index, record) in records.iter().enumerate() {
        identities.push((
            index,
            JarModIdentity {
                id: record.metadata.id.clone(),
                version: record.metadata.version.clone(),
                provides: record.metadata.provides.clone(),
            },
        ));
        identities.extend(
            record
                .metadata
                .embedded
                .iter()
                .cloned()
                .map(|identity| (index, identity)),
        );
    }

    for (index, record) in records.iter().enumerate() {
        for dependency in &record.metadata.mod_dependencies {
            let candidates = identities
                .iter()
                .filter(|(_, identity)| {
                    identity.id == dependency.id
                        || identity.provides.iter().any(|id| id == &dependency.id)
                })
                .collect::<Vec<_>>();
            if candidates.is_empty() {
                return Err(format!(
                    "不兼容：「{}」缺少必需依赖 {}（{}）",
                    record.title, dependency.id, dependency.constraint
                ));
            }
            let mut matched = false;
            for (_, identity) in candidates {
                if version_matches_constraint(&identity.version, &dependency.constraint)? {
                    matched = true;
                    break;
                }
            }
            if !matched {
                return Err(format!(
                    "不兼容：「{}」要求 {} {}，当前已安装版本不满足",
                    record.title, dependency.id, dependency.constraint
                ));
            }
        }

        for conflict in &record.metadata.mod_breaks {
            for (owner, identity) in &identities {
                if *owner == index {
                    continue;
                }
                let id_matches = identity.id == conflict.id
                    || identity.provides.iter().any(|id| id == &conflict.id);
                if id_matches
                    && version_matches_constraint(&identity.version, &conflict.constraint)?
                {
                    return Err(format!(
                        "不兼容：「{}」声明与 {} {} 冲突（冲突范围 {}）",
                        record.title, identity.id, identity.version, conflict.constraint
                    ));
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ComparableVersion {
    core: Vec<u64>,
    prerelease: Option<String>,
}

fn parse_comparable_version(raw: &str) -> Result<ComparableVersion, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("版本号为空".to_string());
    }
    let primary = trimmed.split('+').next().unwrap_or(trimmed);
    let (core_text, prerelease) = match primary.split_once('-') {
        Some((core, pre)) if !pre.is_empty() => (core, Some(pre.to_ascii_lowercase())),
        Some((core, _)) => (core, None),
        None => (primary, None),
    };
    let mut core = Vec::new();
    for component in core_text.split('.') {
        if component.is_empty() {
            continue;
        }
        let digits = component
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect::<String>();
        if digits.is_empty() {
            return Err(format!("无法解析版本号 {raw}"));
        }
        core.push(
            digits
                .parse::<u64>()
                .map_err(|_| format!("版本号数值超出范围：{raw}"))?,
        );
    }
    if core.is_empty() {
        return Err(format!("无法解析版本号 {raw}"));
    }
    Ok(ComparableVersion { core, prerelease })
}

fn compare_versions(left: &ComparableVersion, right: &ComparableVersion) -> std::cmp::Ordering {
    let length = left.core.len().max(right.core.len());
    for index in 0..length {
        let left_number = left.core.get(index).copied().unwrap_or(0);
        let right_number = right.core.get(index).copied().unwrap_or(0);
        if left_number != right_number {
            return left_number.cmp(&right_number);
        }
    }
    match (&left.prerelease, &right.prerelease) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(_), None) => std::cmp::Ordering::Less,
        (Some(left_pre), Some(right_pre)) => left_pre.cmp(right_pre),
    }
}

fn version_matches_constraint(version: &str, constraint: &str) -> Result<bool, String> {
    if constraint.trim().is_empty() {
        return Err("版本约束为空".to_string());
    }
    let parsed_version = parse_comparable_version(version)?;
    for alternative in constraint.split("||") {
        let alternative = alternative.trim();
        if alternative.is_empty() {
            return Err(format!("版本约束格式无效：{constraint}"));
        }
        let matched = if alternative.starts_with('[') || alternative.starts_with('(') {
            version_matches_maven_range(&parsed_version, alternative)?
        } else {
            version_matches_all_tokens(&parsed_version, alternative)?
        };
        if matched {
            return Ok(true);
        }
    }
    Ok(false)
}

fn version_matches_maven_range(
    version: &ComparableVersion,
    expression: &str,
) -> Result<bool, String> {
    let characters = expression.chars().collect::<Vec<_>>();
    let mut index = 0;
    let mut saw_range = false;
    loop {
        while index < characters.len()
            && (characters[index].is_whitespace() || characters[index] == ',')
        {
            index += 1;
        }
        if index >= characters.len() {
            break;
        }
        let opening = characters[index];
        if !matches!(opening, '[' | '(') {
            return Err(format!("Maven 版本范围格式无效：{expression}"));
        }
        let content_start = index + 1;
        let mut closing_index = content_start;
        while closing_index < characters.len() && !matches!(characters[closing_index], ']' | ')') {
            closing_index += 1;
        }
        if closing_index >= characters.len() {
            return Err(format!("Maven 版本范围缺少结束符：{expression}"));
        }
        let closing = characters[closing_index];
        let content = characters[content_start..closing_index]
            .iter()
            .collect::<String>();
        let matched = if !content.contains(',') {
            if opening != '[' || closing != ']' {
                return Err(format!("Maven 精确版本范围格式无效：{expression}"));
            }
            let target = parse_comparable_version(content.trim())?;
            compare_versions(version, &target) == std::cmp::Ordering::Equal
        } else {
            let (lower, upper) = content
                .split_once(',')
                .ok_or_else(|| format!("Maven 版本范围格式无效：{expression}"))?;
            if upper.contains(',') {
                return Err(format!("Maven 版本范围格式无效：{expression}"));
            }
            let lower = lower.trim();
            let upper = upper.trim();
            let lower_matches = if lower.is_empty() {
                true
            } else {
                let target = parse_comparable_version(lower)?;
                let ordering = compare_versions(version, &target);
                if opening == '[' {
                    ordering != std::cmp::Ordering::Less
                } else {
                    ordering == std::cmp::Ordering::Greater
                }
            };
            let upper_matches = if upper.is_empty() {
                true
            } else {
                let target = parse_comparable_version(upper)?;
                let ordering = compare_versions(version, &target);
                if closing == ']' {
                    ordering != std::cmp::Ordering::Greater
                } else {
                    ordering == std::cmp::Ordering::Less
                }
            };
            lower_matches && upper_matches
        };
        saw_range = true;
        if matched {
            return Ok(true);
        }
        index = closing_index + 1;
    }
    if !saw_range {
        return Err(format!("Maven 版本范围为空：{expression}"));
    }
    Ok(false)
}

fn version_matches_all_tokens(
    version: &ComparableVersion,
    expression: &str,
) -> Result<bool, String> {
    if expression.is_empty() || expression == "*" || expression.eq_ignore_ascii_case("x") {
        return Ok(true);
    }
    let normalized = expression.replace(',', " ");
    let raw_tokens = normalized.split_whitespace().collect::<Vec<_>>();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < raw_tokens.len() {
        let token = raw_tokens[index];
        if matches!(token, ">=" | "<=" | ">" | "<" | "=" | "~" | "^") {
            let next = raw_tokens
                .get(index + 1)
                .ok_or_else(|| format!("版本约束缺少数值：{expression}"))?;
            tokens.push(format!("{token}{next}"));
            index += 2;
        } else {
            tokens.push(token.to_string());
            index += 1;
        }
    }
    for token in tokens {
        if !version_matches_token(version, &token)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn version_matches_token(version: &ComparableVersion, token: &str) -> Result<bool, String> {
    let (operator, raw_target) = if let Some(target) = token.strip_prefix(">=") {
        (">=", target)
    } else if let Some(target) = token.strip_prefix("<=") {
        ("<=", target)
    } else if let Some(target) = token.strip_prefix('>') {
        (">", target)
    } else if let Some(target) = token.strip_prefix('<') {
        ("<", target)
    } else if let Some(target) = token.strip_prefix('=') {
        ("=", target)
    } else if let Some(target) = token.strip_prefix('~') {
        ("~", target)
    } else if let Some(target) = token.strip_prefix('^') {
        ("^", target)
    } else {
        ("exact", token)
    };
    if raw_target.is_empty() {
        return Err(format!("版本约束缺少数值：{token}"));
    }
    if raw_target
        .split('.')
        .any(|component| component.eq_ignore_ascii_case("x") || component == "*")
    {
        return wildcard_matches(version, raw_target);
    }
    let target = parse_comparable_version(raw_target)?;
    let ordering = compare_versions(version, &target);
    let result = match operator {
        ">=" => ordering != std::cmp::Ordering::Less,
        "<=" => ordering != std::cmp::Ordering::Greater,
        ">" => ordering == std::cmp::Ordering::Greater,
        "<" => ordering == std::cmp::Ordering::Less,
        "=" | "exact" => ordering == std::cmp::Ordering::Equal,
        "~" => {
            ordering != std::cmp::Ordering::Less
                && version.core.first().copied().unwrap_or(0)
                    == target.core.first().copied().unwrap_or(0)
                && (target.core.len() == 1
                    || version.core.get(1).copied().unwrap_or(0)
                        == target.core.get(1).copied().unwrap_or(0))
        }
        "^" => {
            let major = target.core.first().copied().unwrap_or(0);
            let minor = target.core.get(1).copied().unwrap_or(0);
            let patch = target.core.get(2).copied().unwrap_or(0);
            let upper = if major > 0 {
                ComparableVersion {
                    core: vec![major + 1, 0, 0],
                    prerelease: None,
                }
            } else if minor > 0 {
                ComparableVersion {
                    core: vec![0, minor + 1, 0],
                    prerelease: None,
                }
            } else {
                ComparableVersion {
                    core: vec![0, 0, patch + 1],
                    prerelease: None,
                }
            };
            ordering != std::cmp::Ordering::Less
                && compare_versions(version, &upper) == std::cmp::Ordering::Less
        }
        _ => return Err(format!("不支持的版本约束：{token}")),
    };
    Ok(result)
}

fn wildcard_matches(version: &ComparableVersion, raw_target: &str) -> Result<bool, String> {
    let target_parts = raw_target.split('.').collect::<Vec<_>>();
    if target_parts.is_empty() {
        return Err(format!("无效的通配符版本约束：{raw_target}"));
    }
    let mut numeric_prefix = Vec::new();
    for part in target_parts {
        if part.eq_ignore_ascii_case("x") || part == "*" {
            break;
        }
        let numeric = part
            .parse::<u64>()
            .map_err(|_| format!("无效的通配符版本约束：{raw_target}"))?;
        numeric_prefix.push(numeric);
    }
    if numeric_prefix.is_empty() {
        return Ok(true);
    }
    if version.core.len() < numeric_prefix.len() {
        return Ok(false);
    }
    Ok(version
        .core
        .iter()
        .zip(numeric_prefix.iter())
        .all(|(left, right)| left == right))
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_forge_metadata_and_client_dependencies() {
        let source = r#"
modLoader="javafml"
loaderVersion="[51,)"
[[mods]]
modId="example"
version="1.2.0"
displayName="Example"
[[dependencies.example]]
modId="minecraft"
mandatory=true
versionRange="[1.21.1]"
side="BOTH"
[[dependencies.example]]
modId="forge"
mandatory=true
versionRange="[52,)"
side="CLIENT"
[[dependencies.example]]
modId="serverlib"
mandatory=true
versionRange="[1,)"
side="SERVER"
[[dependencies.example]]
modId="optional"
mandatory=false
versionRange="[1,)"
side="BOTH"
"#;
        let metadata = parse_forge_mod_metadata(source, None, "example.jar").unwrap();
        assert_eq!(metadata.id, "example");
        assert_eq!(metadata.minecraft_constraints, vec!["[1.21.1]"]);
        assert_eq!(metadata.loader_constraints, vec!["[51,)", "[52,)"]);
        assert!(metadata.mod_dependencies.is_empty());
        validate_jar_constraints(&metadata, "Example", "1.21.1", "forge", "52.1.22").unwrap();
        assert!(
            validate_jar_constraints(&metadata, "Example", "1.20.1", "forge", "47.3.0").is_err()
        );
    }
    use super::*;
    use crate::instances::InstanceInput;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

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
                "lumen-modrinth-tests-{label}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temp root");
            Self { path }
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn instance_for_tests() -> ManagedInstance {
        ManagedInstance {
            id: "fabric-test".to_string(),
            name: "Fabric Test".to_string(),
            minecraft_version: "1.21.1".to_string(),
            memory_mb: 4096,
            java_path: String::new(),
            mod_loader: "fabric".to_string(),
            mod_loader_version: "0.20.1".to_string(),
            game_directory: "game".to_string(),
            instance_directory: "instance".to_string(),
            config_path: "instance/instance.json".to_string(),
            created_at: 1,
            updated_at: 1,
        }
    }

    fn version_for_test(
        id: &str,
        project_id: &str,
        game_version: &str,
        loader: &str,
        filename: &str,
    ) -> ModVersion {
        ModVersion {
            id: id.to_string(),
            project_id: project_id.to_string(),
            name: format!("Test {project_id}"),
            version_number: "1.0.0".to_string(),
            version_type: "release".to_string(),
            game_versions: vec![game_version.to_string()],
            loaders: vec![loader.to_string()],
            dependencies: Vec::new(),
            files: vec![ModFile {
                url: "https://cdn.modrinth.com/data/test/test.jar".to_string(),
                filename: filename.to_string(),
                primary: true,
                size: 10,
                sha1: "a".repeat(40),
                sha512: "b".repeat(128),
            }],
            date_published: "2026-01-01T00:00:00Z".to_string(),
            downloads: 1,
            environment: Some("client_only".to_string()),
        }
    }

    fn write_test_jar(path: &Path, id: &str, dependencies: Value) {
        let metadata = json!({
            "schemaVersion": 1,
            "id": id,
            "version": "1.0.0",
            "name": format!("Test {id}"),
            "environment": "client",
            "depends": dependencies
        });
        fs::write(path, jar_bytes(&metadata, &[])).expect("write test jar");
    }

    fn jar_bytes(metadata: &Value, nested_files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        writer
            .start_file("fabric.mod.json", options)
            .expect("start file");
        writer
            .write_all(serde_json::to_string(metadata).unwrap().as_bytes())
            .expect("write metadata");
        for (name, bytes) in nested_files {
            writer
                .start_file(*name, options)
                .expect("start nested file");
            writer.write_all(bytes).expect("write nested file");
        }
        writer.finish().expect("finish jar").into_inner()
    }

    fn write_loader_fixture(instance: &ManagedInstance, loader: &str, version: &str) {
        let directory = PathBuf::from(&instance.instance_directory)
            .join(&instance.game_directory)
            .join("modloaders")
            .join(loader)
            .join(storage_segment(version));
        fs::create_dir_all(&directory).expect("create loader fixture");
        let metadata = json!({
            "id": format!("{loader}-loader-{version}-{}", instance.minecraft_version),
            "mainClass": format!("example.{loader}.Main")
        });
        write_atomic_json(&directory.join("launch.json"), &metadata).expect("write launch fixture");
        write_atomic_json(&directory.join("profile.json"), &metadata)
            .expect("write profile fixture");
    }

    fn installed_mod(
        project_id: &str,
        version_id: &str,
        filename: &str,
        path: &Path,
        dependencies: Vec<InstalledModDependency>,
    ) -> InstalledMod {
        let bytes = fs::read(path).expect("read jar");
        InstalledMod {
            project_id: project_id.to_string(),
            version_id: version_id.to_string(),
            slug: project_id.to_lowercase(),
            title: format!("Mod {project_id}"),
            version_number: "1.0.0".to_string(),
            filename: filename.to_string(),
            enabled: true,
            sha1: crate::vanilla::download::sha1_bytes(&bytes),
            sha512: {
                let mut hasher = Sha512::new();
                hasher.update(&bytes);
                format!("{:x}", hasher.finalize())
            },
            size: bytes.len() as u64,
            icon_url: None,
            installed_at: 1,
            dependencies,
        }
    }

    #[test]
    fn validates_filenames_urls_and_hashes() {
        for filename in [
            "sodium-fabric-0.8.15+mc1.21.1.jar",
            "mod with spaces.jar",
            "fabric-api-0.116.0+1.21.1.jar",
        ] {
            assert!(validate_mod_filename(filename).is_ok(), "{filename}");
        }
        for filename in [
            "../escape.jar",
            "sub/mod.jar",
            "sub\\mod.jar",
            ".hidden.jar",
            "CON.jar",
            "mod.zip",
            "mod.jar.exe",
            "mod..jar",
        ] {
            assert!(validate_mod_filename(filename).is_err(), "{filename}");
        }
        let mut file = version_for_test("v1", "P1", "1.21.1", "fabric", "ok.jar").files[0].clone();
        assert!(validate_mod_file(&file).is_ok());
        file.url = "http://cdn.modrinth.com/file.jar".to_string();
        assert!(validate_mod_file(&file).unwrap_err().contains("HTTPS"));
        file.url = "https://example.com/file.jar".to_string();
        assert!(validate_mod_file(&file).unwrap_err().contains("官方 CDN"));
        file.url = "https://cdn.modrinth.com/file.jar".to_string();
        file.sha512 = "1234".to_string();
        assert!(validate_mod_file(&file).unwrap_err().contains("SHA-512"));
    }

    #[test]
    fn maps_current_modrinth_project_field_names() {
        let raw: RawProject = serde_json::from_value(json!({
            "id": "AANobbMI",
            "slug": "sodium",
            "title": "Sodium",
            "project_type": "mod",
            "followers": 12345,
            "updated": "2026-12-20T00:00:00Z",
            "downloads": 999999
        }))
        .unwrap();
        let project = map_project(raw).unwrap();
        assert_eq!(project.follows, 12345);
        assert_eq!(project.date_modified, "2026-12-20T00:00:00Z");
        assert!(project.author.is_empty());
    }

    #[test]
    fn checks_minecraft_and_loader_compatibility() {
        let instance = instance_for_tests();
        let version = version_for_test("v1", "P1", "1.21.1", "fabric", "ok.jar");
        ensure_version_compatible(&instance, &version).unwrap();

        let mut wrong_mc = version.clone();
        wrong_mc.game_versions = vec!["1.20.6".to_string()];
        assert!(ensure_version_compatible(&instance, &wrong_mc)
            .unwrap_err()
            .contains("Minecraft 1.21.1"));

        let mut wrong_loader = version.clone();
        wrong_loader.loaders = vec!["quilt".to_string()];
        assert!(ensure_version_compatible(&instance, &wrong_loader)
            .unwrap_err()
            .contains("fabric Loader"));

        let mut server_only = version;
        server_only.environment = Some("server_only".to_string());
        assert!(ensure_version_compatible(&instance, &server_only)
            .unwrap_err()
            .contains("仅支持服务端"));

        let mut quilt_instance = instance_for_tests();
        quilt_instance.mod_loader = "quilt".to_string();
        let mut fabric_version = version_for_test("v2", "P2", "1.21.1", "fabric", "ok.jar");
        fabric_version.environment = None;
        ensure_version_compatible(&quilt_instance, &fabric_version).unwrap();
        assert_eq!(loader_candidates("quilt"), vec!["quilt", "fabric"]);
    }

    #[test]
    fn evaluates_fabric_semver_constraints() {
        assert!(version_matches_constraint("0.20.1", ">=0.15.0").unwrap());
        assert!(!version_matches_constraint("0.14.9", ">=0.15.0").unwrap());
        assert!(version_matches_constraint("1.21.1", "~1.21.1").unwrap());
        assert!(!version_matches_constraint("1.22.0", "~1.21.1").unwrap());
        assert!(version_matches_constraint("1.21.3", "1.21.x").unwrap());
        assert!(!version_matches_constraint("1.20.4", "1.21.x").unwrap());
        assert!(version_matches_constraint("26.4.1", ">=26.4").unwrap());
        assert!(!version_matches_constraint("26.4.1", "<26.4").unwrap());
        assert!(version_matches_constraint("0.20.1", ">=0.15.0 <0.30.0").unwrap());
        assert!(version_matches_constraint("0.20.1", ">=0.30.0 || >=0.15.0 <0.25.0").unwrap());
        assert!(version_matches_constraint("1.21.1", "*").unwrap());
        assert!(version_matches_constraint("0.20.1", "").is_err());
    }

    #[test]
    fn inspects_fabric_mod_metadata_and_constraints() {
        let root = TempRoot::new("jar");
        let jar = root.path.join("test.jar");
        write_test_jar(
            &jar,
            "testmod",
            json!({
                "minecraft": "~1.21.1",
                "fabricloader": ">=0.15.0"
            }),
        );
        let metadata = inspect_mod_jar(&jar).unwrap();
        assert_eq!(metadata.id, "testmod");
        assert_eq!(metadata.loader_constraints, vec![">=0.15.0"]);
        assert_eq!(metadata.minecraft_constraints, vec!["~1.21.1"]);
        validate_jar_constraints(&metadata, "Test", "1.21.1", "fabric", "0.20.1").unwrap();
        assert!(
            validate_jar_constraints(&metadata, "Test", "1.21.1", "fabric", "0.14.0")
                .unwrap_err()
                .contains("Loader")
        );
        assert!(
            validate_jar_constraints(&metadata, "Test", "1.20.6", "fabric", "0.20.1")
                .unwrap_err()
                .contains("Minecraft")
        );

        let not_mod = root.path.join("not-mod.jar");
        let file = File::create(&not_mod).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"hello").unwrap();
        writer.finish().unwrap();
        assert!(inspect_mod_jar(&not_mod)
            .unwrap_err()
            .contains("quilt.mod.json"));
    }

    #[test]
    fn parses_quilt_metadata_and_embedded_fabric_modules() {
        let root = TempRoot::new("quilt-jar");
        let quilt_jar = root.path.join("geckolib-quilt.jar");
        let mut quilt_writer = zip::ZipWriter::new(File::create(&quilt_jar).unwrap());
        quilt_writer
            .start_file("quilt.mod.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        let quilt_metadata = json!({
            "schema_version": 1,
            "quilt_loader": {
                "id": "geckolib",
                "version": "4.1.3",
                "metadata": {"name": "GeckoLib"},
                "depends": [
                    {"id": "quilt_loader", "versions": ">=0.18.5"},
                    {"id": "minecraft", "versions": ">=1.19.4"},
                    {"id": "quilted_fabric_api", "versions": ">=5.0.0-"}
                ],
                "breaks": [
                    {"id": "optifine", "versions": "*"}
                ]
            },
            "minecraft": {"environment": "*"}
        });
        quilt_writer
            .write_all(serde_json::to_string(&quilt_metadata).unwrap().as_bytes())
            .unwrap();
        quilt_writer.finish().unwrap();
        let metadata = inspect_mod_jar(&quilt_jar).unwrap();
        assert_eq!(metadata.id, "geckolib");
        assert_eq!(metadata.name, "GeckoLib");
        assert!(metadata
            .loader_constraints
            .contains(&">=0.18.5".to_string()));
        assert!(metadata
            .minecraft_constraints
            .contains(&">=1.19.4".to_string()));
        assert!(metadata
            .mod_dependencies
            .iter()
            .any(|dependency| dependency.id == "quilted_fabric_api"));
        assert!(metadata
            .mod_breaks
            .iter()
            .any(|conflict| conflict.id == "optifine"));
        validate_jar_constraints(&metadata, "GeckoLib", "1.19.4", "quilt", "0.20.0-beta.9")
            .unwrap();
        assert!(
            validate_jar_constraints(&metadata, "GeckoLib", "1.19.4", "fabric", "0.20.1",)
                .unwrap_err()
                .contains("Quilt")
        );

        let embedded = jar_bytes(
            &json!({
                "schemaVersion": 1,
                "id": "fabric-api-base",
                "version": "0.4.42+test",
                "depends": {"fabricloader": ">=0.15.0"}
            }),
            &[],
        );
        let outer_metadata = json!({
            "schemaVersion": 1,
            "id": "sodium",
            "version": "0.8.15+mc1.21.1",
            "depends": {
                "minecraft": "1.21.1",
                "fabricloader": ">=0.16.0",
                "fabric-api-base": "*"
            },
            "breaks": {"iris": "<1.8.13"},
            "jars": [{"file": "META-INF/jars/base.jar"}]
        });
        let outer = root.path.join("sodium-like.jar");
        fs::write(
            &outer,
            jar_bytes(&outer_metadata, &[("META-INF/jars/base.jar", embedded)]),
        )
        .unwrap();
        let outer_metadata = inspect_mod_jar(&outer).unwrap();
        assert_eq!(outer_metadata.embedded.len(), 1);
        assert_eq!(outer_metadata.embedded[0].id, "fabric-api-base");

        let sodium_record = ActiveJarRecord {
            title: "Sodium".to_string(),
            metadata: outer_metadata,
        };
        validate_jar_mod_compatibility(&[sodium_record]).unwrap();

        let iris_jar = root.path.join("iris.jar");
        fs::write(
            &iris_jar,
            jar_bytes(
                &json!({
                    "schemaVersion": 1,
                    "id": "iris",
                    "version": "1.8.12",
                    "depends": {"minecraft": "1.21.1"}
                }),
                &[],
            ),
        )
        .unwrap();
        let iris = ActiveJarRecord {
            title: "Iris".to_string(),
            metadata: inspect_mod_jar(&iris_jar).unwrap(),
        };
        let sodium = ActiveJarRecord {
            title: "Sodium".to_string(),
            metadata: inspect_mod_jar(&outer).unwrap(),
        };
        assert!(validate_jar_mod_compatibility(&[sodium, iris])
            .unwrap_err()
            .contains("冲突"));

        let native_quilt = ActiveJarRecord {
            title: "GeckoLib".to_string(),
            metadata: inspect_mod_jar(&quilt_jar).unwrap(),
        };
        assert!(validate_jar_mod_compatibility(&[native_quilt])
            .unwrap_err()
            .contains("quilted_fabric_api"));
    }

    #[test]
    fn requires_real_loader_installation_files() {
        let root = TempRoot::new("loader-state");
        let manager = InstanceManager::new(root.path.clone());
        let state = manager
            .create_instance(InstanceInput {
                name: "Loader State Test".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "fabric".to_string(),
                mod_loader_version: String::new(),
            })
            .unwrap();
        let instance_id = state.selected_instance_id.unwrap();
        manager
            .set_mod_loader_version(&instance_id, "fabric", "0.20.1")
            .unwrap();
        let instance = manager.resolve_instance(&instance_id).unwrap();
        assert!(require_loaded_mod_loader(&instance)
            .unwrap_err()
            .contains("缺少已安装的 launch.json"));
        write_loader_fixture(&instance, "fabric", "0.20.1");
        require_loaded_mod_loader(&instance).unwrap();
    }

    #[test]
    fn launch_layout_accepts_pack_owned_jars_but_not_untracked_ones() {
        let root = TempRoot::new("pack-owned-layout");
        let mods_dir = root.path.join("mods");
        fs::create_dir_all(&mods_dir).unwrap();
        let pack_jar = mods_dir.join("pack-owned.jar");
        fs::write(&pack_jar, b"pack-owned").unwrap();
        let state = PersistedMods::default();
        let pack_filenames = HashSet::from(["pack-owned.jar".to_string()]);

        validate_mods_directory_layout(&mods_dir, &state, &pack_filenames, false).unwrap();

        let untracked = mods_dir.join("manual.jar");
        fs::write(&untracked, b"manual").unwrap();
        let error = validate_mods_directory_layout(&mods_dir, &state, &pack_filenames, false)
            .expect_err("untracked jar must still be rejected");
        assert!(error.contains("未由 LUMEN 跟踪"));
    }

    #[test]
    fn local_mod_state_enable_disable_integrity_and_delete_rules() {
        let root = TempRoot::new("state");
        let manager = InstanceManager::new(root.path.clone());
        let state = manager
            .create_instance(InstanceInput {
                name: "Fabric Mods Test".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "fabric".to_string(),
                mod_loader_version: String::new(),
            })
            .unwrap();
        let instance_id = state
            .instances
            .iter()
            .find(|instance| instance.mod_loader == "fabric")
            .expect("fabric instance")
            .id
            .clone();
        manager
            .set_mod_loader_version(&instance_id, "fabric", "0.20.1")
            .unwrap();
        let instance = manager.resolve_instance(&instance_id).unwrap();
        write_loader_fixture(&instance, "fabric", "0.20.1");
        let mods_dir = mods_directory(&instance);
        fs::create_dir_all(&mods_dir).unwrap();
        let jar_a = mods_dir.join("mod-a.jar");
        let jar_b = mods_dir.join("mod-b.jar");
        write_test_jar(
            &jar_a,
            "mod-a",
            json!({ "minecraft": "1.21.1", "fabricloader": ">=0.15.0" }),
        );
        write_test_jar(
            &jar_b,
            "mod-b",
            json!({ "minecraft": "1.21.1", "fabricloader": ">=0.15.0" }),
        );
        let mod_a = installed_mod("P_A", "V_A", "mod-a.jar", &jar_a, vec![]);
        let mod_b = installed_mod(
            "P_B",
            "V_B",
            "mod-b.jar",
            &jar_b,
            vec![InstalledModDependency {
                project_id: Some("P_A".to_string()),
                version_id: Some("V_A".to_string()),
                dependency_type: "required".to_string(),
            }],
        );
        let mut persisted = PersistedMods::default();
        persisted.mods.insert("P_A".to_string(), mod_a.clone());
        persisted.mods.insert("P_B".to_string(), mod_b);
        write_mod_state(&mods_dir, &persisted).unwrap();
        let modrinth = ModrinthManager::new();

        modrinth.prepare_launch(&manager, &instance_id).unwrap();
        assert!(modrinth.delete(&manager, &instance_id, "P_A").is_err());
        assert!(modrinth
            .set_enabled(&manager, &instance_id, "P_A", false)
            .unwrap_err()
            .contains("依赖它"));

        modrinth
            .set_enabled(&manager, &instance_id, "P_B", false)
            .unwrap();
        let disabled = modrinth
            .set_enabled(&manager, &instance_id, "P_A", false)
            .unwrap();
        assert!(
            !disabled
                .iter()
                .find(|item| item.project_id == "P_A")
                .unwrap()
                .enabled
        );
        assert!(!mods_dir.join("mod-a.jar").exists());
        assert!(disabled_path(&mods_dir, "mod-a.jar").is_file());
        fs::copy(disabled_path(&mods_dir, "mod-a.jar"), &jar_a).unwrap();
        assert!(modrinth
            .prepare_launch(&manager, &instance_id)
            .unwrap_err()
            .contains("状态为已禁用"));
        fs::remove_file(&jar_a).unwrap();
        modrinth.prepare_launch(&manager, &instance_id).unwrap();

        modrinth
            .set_enabled(&manager, &instance_id, "P_A", true)
            .unwrap();
        modrinth
            .set_enabled(&manager, &instance_id, "P_B", true)
            .unwrap();

        fs::write(&jar_a, b"corrupted").unwrap();
        let error = modrinth.prepare_launch(&manager, &instance_id).unwrap_err();
        assert!(error.contains("完整性校验失败"));

        fs::remove_file(&jar_a).unwrap();
        write_test_jar(&jar_a, "mod-a", json!({ "minecraft": "1.21.1" }));
        let refreshed = installed_mod("P_A", "V_A", "mod-a.jar", &jar_a, vec![]);
        persisted.mods.insert("P_A".to_string(), refreshed);
        write_mod_state(&mods_dir, &persisted).unwrap();
        let untracked = mods_dir.join("manual.jar");
        write_test_jar(&untracked, "manual", json!({ "minecraft": "1.21.1" }));
        assert!(modrinth
            .prepare_launch(&manager, &instance_id)
            .unwrap_err()
            .contains("未由 LUMEN 跟踪"));
        fs::remove_file(&untracked).unwrap();

        modrinth.delete(&manager, &instance_id, "P_B").unwrap();
        let remaining = modrinth.delete(&manager, &instance_id, "P_A").unwrap();
        assert!(remaining.is_empty());
        assert!(!jar_a.exists());
    }

    #[test]
    fn detects_duplicate_filenames_and_incompatibility() {
        let installed = BTreeMap::from([(
            "P1".to_string(),
            InstalledMod {
                project_id: "P1".to_string(),
                version_id: "V1".to_string(),
                slug: "one".to_string(),
                title: "One".to_string(),
                version_number: "1".to_string(),
                filename: "same.jar".to_string(),
                enabled: true,
                sha1: "a".repeat(40),
                sha512: "b".repeat(128),
                size: 1,
                icon_url: None,
                installed_at: 1,
                dependencies: vec![InstalledModDependency {
                    project_id: Some("P2".to_string()),
                    version_id: None,
                    dependency_type: "incompatible".to_string(),
                }],
            },
        )]);
        assert!(ensure_filename_available("same.jar", "P2", &installed, &[]).is_err());
        let project = ModProject {
            id: "P2".to_string(),
            slug: "two".to_string(),
            title: "Two".to_string(),
            description: String::new(),
            body: String::new(),
            project_type: "mod".to_string(),
            author: String::new(),
            icon_url: None,
            downloads: 0,
            follows: 0,
            categories: Vec::new(),
            display_categories: Vec::new(),
            game_versions: vec!["1.21.1".to_string()],
            loaders: vec!["fabric".to_string()],
            versions: Vec::new(),
            client_side: "required".to_string(),
            server_side: "optional".to_string(),
            source_url: None,
            issues_url: None,
            wiki_url: None,
            date_modified: String::new(),
        };
        let version = version_for_test("V2", "P2", "1.21.1", "fabric", "two.jar");
        let file = select_mod_file(&version).unwrap();
        let entry = build_planned_entry(
            project.clone(),
            version.clone(),
            file.clone(),
            None,
            false,
            false,
            true,
            &installed,
        );
        let planned = vec![entry];
        assert!(check_installed_incompatibilities(&installed, &planned)
            .unwrap_err()
            .contains("不兼容"));
        let mut conflict_version = version;
        conflict_version.dependencies = vec![ModDependency {
            version_id: None,
            project_id: Some("P1".to_string()),
            dependency_type: "incompatible".to_string(),
        }];
        assert!(check_planned_incompatibilities(
            &[build_planned_entry(
                project,
                conflict_version,
                file,
                None,
                false,
                false,
                true,
                &installed
            )],
            &installed
        )
        .unwrap_err()
        .contains("不兼容"));
    }

    #[test]
    fn rejects_pack_owned_and_untracked_existing_mod_destinations() {
        let root = TempRoot::new("destination-conflicts");
        let mods_dir = root.path.join("mods");
        fs::create_dir_all(&mods_dir).unwrap();
        let installed = BTreeMap::from([(
            "P_OWNED".to_string(),
            InstalledMod {
                project_id: "P_OWNED".to_string(),
                version_id: "V_OLD".to_string(),
                slug: "owned".to_string(),
                title: "Owned".to_string(),
                version_number: "1".to_string(),
                filename: "owned.jar".to_string(),
                enabled: true,
                sha1: "a".repeat(40),
                sha512: "b".repeat(128),
                size: 1,
                icon_url: None,
                installed_at: 1,
                dependencies: Vec::new(),
            },
        )]);

        fs::write(mods_dir.join("pack-owned.jar"), b"pack").unwrap();
        let pack_filenames = HashSet::from(["pack-owned.jar".to_string()]);
        let error = ensure_mod_destination_available(
            &mods_dir,
            "pack-owned.jar",
            "P_NEW",
            &installed,
            &[],
            &pack_filenames,
        )
        .unwrap_err();
        assert!(error.contains("整合包管理"));

        fs::write(mods_dir.join("manual.jar"), b"manual").unwrap();
        let error = ensure_mod_destination_available(
            &mods_dir,
            "manual.jar",
            "P_NEW",
            &installed,
            &[],
            &HashSet::new(),
        )
        .unwrap_err();
        assert!(error.contains("未由 LUMEN 跟踪"));

        fs::write(mods_dir.join("other.jar.disabled"), b"disabled").unwrap();
        let error = ensure_mod_destination_available(
            &mods_dir,
            "other.jar",
            "P_NEW",
            &installed,
            &[],
            &HashSet::new(),
        )
        .unwrap_err();
        assert!(error.contains("未由 LUMEN 跟踪"));

        fs::write(mods_dir.join("owned.jar"), b"old-version").unwrap();
        ensure_mod_destination_available(
            &mods_dir,
            "owned.jar",
            "P_OWNED",
            &installed,
            &[],
            &HashSet::new(),
        )
        .unwrap();
    }
}
