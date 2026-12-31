use crate::forge::ForgeManager;
use crate::game::GameManager;
use crate::instances::{InstanceInput, InstanceManager, ManagedInstance};
use crate::java::JavaManager;
use crate::memory::AUTOMATIC_MEMORY_MB;
use crate::modloaders::FabricManager;
use crate::vanilla::download::{
    copy_file_atomic_cancellable, copy_file_atomic_cancellable_sync, copy_file_atomic_sync,
    download_task, normalize_sha1, now_millis, validate_version_id, write_atomic_json,
    DownloadControl, DownloadError, FileKind, FileTask,
};
use crate::vanilla::VanillaManager;
use futures_util::{stream, StreamExt};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha1::{Digest, Sha1};
use sha2::Sha512;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub const MODPACK_PROGRESS_EVENT: &str = "modpack-progress";
const API_BASE: &str = "https://api.modrinth.com/v2";
const STATE_SCHEMA_VERSION: u32 = 1;
const STATE_FILE: &str = ".lumen-modpack.json";
const MOD_STATE_FILE: &str = ".lumen-mod-state.json";
const UPDATE_JOURNAL_FILE: &str = "update-journal.json";
const UPDATE_JOURNAL_SCHEMA_VERSION: u32 = 1;
const MAX_LIMIT: u32 = 20;
const MAX_API_BYTES: usize = 8 * 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_INDEX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_UNCOMPRESSED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 16_384;
const MAX_EXPORT_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const DOWNLOAD_CONCURRENCY: usize = 6;
const REDIRECT_LIMIT: usize = 8;
const ALLOWED_PACK_HOSTS: &[&str] = &[
    "cdn.modrinth.com",
    "github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
];
const KNOWN_LOADERS: &[&str] = &["vanilla", "fabric", "quilt", "forge", "neoforge"];
const RESERVED_ROOT_PATHS: &[&str] = &[
    "versions",
    "modloaders",
    "vanilla-installations.json",
    ".lumen-modpack.json",
    ".lumen-mod-state.json",
    ".lumen-staging",
    "backups",
];

static NEXT_OPERATION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackInstallSnapshot {
    pub job_id: String,
    pub operation: String,
    pub instance_id: Option<String>,
    pub pack_title: String,
    pub stage: String,
    pub message: String,
    pub current: u64,
    pub total: u64,
    pub percent: f64,
    pub error: Option<String>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackSearchResult {
    pub hits: Vec<ModpackSearchHit>,
    pub offset: u32,
    pub limit: u32,
    pub total_hits: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackSearchHit {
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
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub date_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackProject {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub body: String,
    pub author: String,
    pub icon_url: Option<String>,
    pub downloads: u64,
    pub follows: u64,
    pub categories: Vec<String>,
    pub display_categories: Vec<String>,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub versions: Vec<String>,
    pub source_url: Option<String>,
    pub issues_url: Option<String>,
    pub wiki_url: Option<String>,
    pub date_modified: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackVersionFile {
    pub url: String,
    pub filename: String,
    pub primary: bool,
    pub size: u64,
    pub sha1: String,
    pub sha512: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackVersion {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub version_number: String,
    pub version_type: String,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub files: Vec<ModpackVersionFile>,
    pub date_published: String,
    pub downloads: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledModpack {
    pub instance_id: String,
    pub instance_name: String,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub slug: Option<String>,
    pub title: String,
    pub version_number: String,
    pub minecraft_version: String,
    pub loader: String,
    pub loader_version: String,
    pub icon_url: Option<String>,
    pub source: String,
    pub installed_at: u64,
    pub updated_at: u64,
    pub file_count: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackArchiveInspection {
    pub file_name: String,
    pub pack_name: String,
    pub version_number: String,
    pub minecraft_version: String,
    pub loader: String,
    pub loader_version: String,
    pub files: usize,
    pub total_bytes: u64,
    pub overrides: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackInstallResult {
    pub instance_id: String,
    pub instance_name: String,
    pub pack: InstalledModpack,
    pub files_downloaded: usize,
    pub files_reused: usize,
    pub overrides_applied: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackUpdateInfo {
    pub instance_id: String,
    pub instance_name: String,
    pub project_id: Option<String>,
    pub current_version_id: Option<String>,
    pub current_version_number: String,
    pub latest_version_id: Option<String>,
    pub latest_version_number: Option<String>,
    pub latest_version_type: Option<String>,
    pub update_available: bool,
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub date_published: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackUpdateResult {
    pub pack: InstalledModpack,
    pub backup_path: String,
    pub added_files: usize,
    pub updated_files: usize,
    pub removed_files: usize,
    pub preserved_files: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModpackExportResult {
    pub path: String,
    pub file_name: String,
    pub files: usize,
    pub total_bytes: u64,
    pub manifest_files: usize,
    pub override_files: usize,
    pub warnings: Vec<String>,
}

struct ActiveOperation {
    job_id: String,
    cancel: Arc<AtomicBool>,
}

pub struct ModpackManager {
    root: PathBuf,
    client: Client,
    operation_lock: tokio::sync::Mutex<()>,
    active: Mutex<Option<ActiveOperation>>,
}

impl ModpackManager {
    pub fn new(app_data_root: PathBuf) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(300))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if attempt.previous().len() >= REDIRECT_LIMIT {
                    return attempt.error("重定向次数过多");
                }
                let url = attempt.url();
                if url.scheme() == "https"
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.host_str().is_some_and(host_is_public)
                {
                    attempt.follow()
                } else {
                    attempt.error("拒绝不安全的重定向地址")
                }
            }))
            .user_agent(format!("LUMEN-Launcher/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            root: app_data_root,
            client,
            operation_lock: tokio::sync::Mutex::new(()),
            active: Mutex::new(None),
        }
    }

    fn shared_root(&self) -> PathBuf {
        self.root.join("shared").join("modpacks")
    }

    fn cache_file_path(&self, sha1: &str) -> Result<PathBuf, String> {
        let sha1 = normalize_sha1(sha1)?;
        Ok(self.shared_root().join("files").join(sha1))
    }

    fn cache_archive_path(&self, sha1: &str) -> Result<PathBuf, String> {
        let sha1 = normalize_sha1(sha1)?;
        Ok(self
            .shared_root()
            .join("archives")
            .join(format!("{sha1}.mrpack")))
    }

    fn staging_root(&self, job_id: &str) -> PathBuf {
        self.shared_root().join("staging").join(job_id)
    }

    pub fn cleanup_stale_staging(&self) -> Vec<String> {
        let staging_root = self.shared_root().join("staging");
        let entries = match fs::read_dir(&staging_root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => {
                return vec![format!(
                    "读取整合包暂存目录 {} 失败：{error}",
                    staging_root.display()
                )];
            }
        };
        let mut issues = Vec::new();
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => {
                    issues.push(format!("读取整合包暂存目录项失败：{error}"));
                    continue;
                }
            };
            let name = entry.file_name().to_string_lossy().to_string();
            if !is_modpack_staging_job_name(&name) {
                continue;
            }
            let metadata = match fs::symlink_metadata(entry.path()) {
                Ok(metadata) => metadata,
                Err(error) => {
                    issues.push(format!(
                        "读取过期整合包暂存目录 {} 失败：{error}",
                        entry.path().display()
                    ));
                    continue;
                }
            };
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                continue;
            }
            if let Err(error) = fs::remove_dir_all(entry.path()) {
                issues.push(format!(
                    "清理过期整合包暂存目录 {} 失败：{error}",
                    entry.path().display()
                ));
            }
        }
        issues
    }

    pub fn cancel_operation(&self) -> bool {
        let active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(operation) = active.as_ref() {
            operation.cancel.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }

    fn begin_operation(&self) -> Result<ActiveOperation, String> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if active.is_some() {
            return Err("已有整合包任务正在进行，请等待完成或先取消".to_string());
        }
        let job_id = format!(
            "modpack-{}-{}",
            now_millis(),
            NEXT_OPERATION_ID.fetch_add(1, Ordering::Relaxed)
        );
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(ActiveOperation {
            job_id: job_id.clone(),
            cancel: cancel.clone(),
        });
        Ok(ActiveOperation { job_id, cancel })
    }

    fn finish_operation(&self, job_id: &str) {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if active.as_ref().is_some_and(|item| item.job_id == job_id) {
            *active = None;
        }
    }

    pub async fn search_modpacks(
        &self,
        query: &str,
        offset: u32,
        limit: u32,
        loader: Option<&str>,
        game_version: Option<&str>,
    ) -> Result<ModpackSearchResult, String> {
        let query = query.trim();
        let offset = offset.min(10_000);
        let limit = limit.clamp(1, MAX_LIMIT);
        let mut facets = vec![vec!["project_type:modpack".to_string()]];
        if let Some(game_version) = game_version
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            let game_version = validate_version_id(game_version)?;
            facets.push(vec![format!("versions:{game_version}")]);
        }
        if let Some(loader) = loader.map(str::trim).filter(|value| !value.is_empty()) {
            let loader = loader.to_ascii_lowercase();
            if !KNOWN_LOADERS.contains(&loader.as_str()) {
                return Err(format!("不支持的 Modrinth 整合包加载器筛选：{loader}"));
            }
            facets.push(vec![format!("categories:{loader}")]);
        }
        let request = self.client.get(format!("{API_BASE}/search")).query(&[
            ("query", query.to_string()),
            (
                "facets",
                serde_json::to_string(&facets).map_err(|error| error.to_string())?,
            ),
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
        let raw: RawSearchResponse =
            fetch_json_limited(&self.client, request, "搜索 Modrinth 整合包失败").await?;
        Ok(ModpackSearchResult {
            offset: raw.offset,
            limit: raw.limit,
            total_hits: raw.total_hits,
            hits: raw.hits.into_iter().map(map_search_hit).collect(),
        })
    }

    pub async fn modpack_project(&self, project_id: &str) -> Result<ModpackProject, String> {
        let project_id = validate_api_id(project_id, "Modrinth 项目 ID")?;
        let request = self.client.get(format!("{API_BASE}/project/{project_id}"));
        let raw: RawProject =
            fetch_json_limited(&self.client, request, "读取 Modrinth 整合包详情失败").await?;
        map_project(raw)
    }

    pub async fn modpack_versions(&self, project_id: &str) -> Result<Vec<ModpackVersion>, String> {
        let project_id = validate_api_id(project_id, "Modrinth 项目 ID")?;
        let request = self
            .client
            .get(format!("{API_BASE}/project/{project_id}/version"));
        let raw: Vec<RawVersion> =
            fetch_json_limited(&self.client, request, "读取 Modrinth 整合包版本失败").await?;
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
        sort_versions_newest_first(&mut versions);
        Ok(versions)
    }

    async fn get_modpack_version(&self, version_id: &str) -> Result<ModpackVersion, String> {
        let version_id = validate_api_id(version_id, "Modrinth 版本 ID")?;
        let request = self.client.get(format!("{API_BASE}/version/{version_id}"));
        let raw: RawVersion =
            fetch_json_limited(&self.client, request, "读取 Modrinth 整合包版本详情失败").await?;
        if raw
            .status
            .as_deref()
            .is_some_and(|status| status != "listed")
        {
            return Err("该 Modrinth 整合包版本当前未公开发布".to_string());
        }
        map_version(raw)
    }
}

fn is_modpack_staging_job_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("modpack-") else {
        return false;
    };
    let mut parts = rest.split('-');
    let Some(stamp) = parts.next() else {
        return false;
    };
    let Some(sequence) = parts.next() else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    !stamp.is_empty()
        && !sequence.is_empty()
        && stamp.bytes().all(|byte| byte.is_ascii_digit())
        && sequence.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod tests {
    use super::*;
    use crate::vanilla::download::sha1_bytes;
    use serde_json::{json, Value};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct TestRoot {
        path: PathBuf,
    }

    impl TestRoot {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "lumen-modpacks-{label}-{}-{}",
                std::process::id(),
                TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sha512_hex(bytes: &[u8]) -> String {
        let mut hasher = Sha512::new();
        hasher.update(bytes);
        format!("{:x}", hasher.finalize())
    }

    fn file_hashes_for(bytes: &[u8]) -> (String, String, u64) {
        (sha1_bytes(bytes), sha512_hex(bytes), bytes.len() as u64)
    }

    fn make_record(path: &str, origin: ManagedOrigin, bytes: &[u8]) -> ManagedFileRecord {
        let (sha1, sha512, size) = file_hashes_for(bytes);
        ManagedFileRecord {
            path: path.to_string(),
            origin,
            sha1,
            sha512,
            size,
            downloads: if origin == ManagedOrigin::Download {
                vec![format!(
                    "https://cdn.modrinth.com/data/proj/versions/ver/{}",
                    path.rsplit('/').next().unwrap_or("file.bin")
                )]
            } else {
                Vec::new()
            },
            env: None,
        }
    }

    fn write_zip(path: &Path, entries: Vec<(&str, Vec<u8>)>) {
        let file = File::create(path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o644);
        for (name, bytes) in entries {
            writer.start_file(name, options).unwrap();
            writer.write_all(&bytes).unwrap();
        }
        writer.finish().unwrap();
    }

    fn manifest_entry(path: &str, bytes: &[u8], env: Option<Value>) -> Value {
        let (sha1, sha512, size) = file_hashes_for(bytes);
        let filename = path.rsplit('/').next().unwrap_or("file.bin");
        let mut value = json!({
            "path": path,
            "hashes": { "sha1": sha1, "sha512": sha512 },
            "downloads": [format!("https://cdn.modrinth.com/data/proj/versions/ver/{filename}")],
            "fileSize": size
        });
        if let Some(env) = env {
            value["env"] = env;
        }
        value
    }

    fn index_value(version_id: &str, name: &str, files: Vec<Value>, dependencies: Value) -> Value {
        json!({
            "formatVersion": 1,
            "game": "minecraft",
            "versionId": version_id,
            "name": name,
            "summary": "local test pack",
            "files": files,
            "dependencies": dependencies
        })
    }

    fn write_pack(path: &Path, index: &Value, extra: Vec<(&str, Vec<u8>)>) {
        let mut entries = vec![(
            "modrinth.index.json",
            serde_json::to_vec_pretty(index).unwrap(),
        )];
        entries.extend(extra);
        write_zip(path, entries);
    }

    fn write_relative(root: &Path, relative: &str, bytes: &[u8]) {
        let path = join_relative(root, relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn read_relative(root: &Path, relative: &str) -> Vec<u8> {
        fs::read(join_relative(root, relative)).unwrap()
    }

    #[test]
    fn cleanup_stale_staging_removes_only_owned_job_directories() {
        let root = TestRoot::new("stale-staging");
        let manager = ModpackManager::new(root.path.clone());
        let staging = root.path.join("shared/modpacks/staging");
        write_relative(&staging, "modpack-100-2/game/mods/partial.jar", b"partial");
        write_relative(&staging, "user-created/keep.txt", b"keep");
        write_relative(&staging, "modpack-not-a-job/keep.txt", b"keep");

        let issues = manager.cleanup_stale_staging();
        assert!(issues.is_empty(), "unexpected cleanup issues: {issues:?}");
        assert!(!staging.join("modpack-100-2").exists());
        assert_eq!(read_relative(&staging, "user-created/keep.txt"), b"keep");
        assert_eq!(
            read_relative(&staging, "modpack-not-a-job/keep.txt"),
            b"keep"
        );
    }

    #[test]
    fn cancelled_override_extraction_stops_before_writing_and_staging_cleans_up() {
        let root = TestRoot::new("cancel-overrides");
        let archive = root.path.join("cancel.mrpack");
        write_pack(
            &archive,
            &index_value(
                "1.0.0",
                "Cancel Fixture",
                Vec::new(),
                json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" }),
            ),
            vec![("overrides/config/cancel.toml", b"should-not-write".to_vec())],
        );
        let parsed = parse_archive_path(&archive).unwrap();
        let staging = root.path.join("staging/modpack-100-3");
        fs::create_dir_all(&staging).unwrap();
        let cancel = AtomicBool::new(true);

        let error = extract_overrides_to_staging(&archive, &parsed, &staging, &cancel).unwrap_err();
        assert_eq!(error, "整合包操作已取消");
        assert!(!staging.join("overrides/config/cancel.toml").exists());
        fs::remove_dir_all(&staging).unwrap();
        assert!(!staging.exists());
    }

    #[test]
    fn maps_search_hits_and_loader_compatibility() {
        let hit = map_search_hit(RawSearchHit {
            project_id: "proj1234".to_string(),
            slug: "pack".to_string(),
            title: "Pack".to_string(),
            description: Some("Description".to_string()),
            author: Some("Author".to_string()),
            icon_url: Some("https://cdn.modrinth.com/icon.png".to_string()),
            downloads: Some(42),
            follows: Some(7),
            categories: Some(vec!["quilt".to_string(), "optimization".to_string()]),
            display_categories: Some(vec!["Quilt".to_string()]),
            versions: Some(vec!["1.21.1".to_string()]),
            date_modified: Some("2025-01-01T00:00:00Z".to_string()),
        });
        assert_eq!(hit.loaders, vec!["quilt"]);
        assert_eq!(hit.game_versions, vec!["1.21.1"]);
        assert_eq!(hit.display_categories, vec!["Quilt"]);

        let version = map_version(RawVersion {
            id: "version1".to_string(),
            project_id: "proj1234".to_string(),
            name: "1.0".to_string(),
            version_number: "1.0.0".to_string(),
            version_type: "release".to_string(),
            game_versions: vec!["1.21.1".to_string()],
            loaders: vec!["fabric".to_string()],
            files: vec![RawFile {
                url: "https://cdn.modrinth.com/data/proj1234/versions/version1/pack.mrpack"
                    .to_string(),
                filename: "pack.mrpack".to_string(),
                primary: true,
                size: 10,
                hashes: HashMap::from([
                    ("sha1".to_string(), "a".repeat(40)),
                    ("sha512".to_string(), "b".repeat(128)),
                ]),
            }],
            date_published: "2025-01-01T00:00:00Z".to_string(),
            downloads: 10,
            status: Some("listed".to_string()),
        })
        .unwrap();
        assert_eq!(version.project_id, "proj1234");
        assert!(version_compatible_with_installed_loader(&version, "quilt"));
        assert!(!version_compatible_with_installed_loader(
            &version, "vanilla"
        ));
    }

    #[test]
    fn parses_format_v1_and_rejects_unsafe_or_unsupported_archives() {
        let root = TestRoot::new("parse");
        let valid = root.path.join("valid.mrpack");
        let index = index_value(
            "1.0.0+1.21.1",
            "Valid Pack",
            Vec::new(),
            json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" }),
        );
        write_pack(&valid, &index, Vec::new());
        let inspection = inspect_modpack_archive(valid.to_str().unwrap()).unwrap();
        assert_eq!(inspection.version_number, "1.0.0+1.21.1");
        assert_eq!(inspection.loader, "fabric");
        assert_eq!(inspection.loader_version, "0.16.10");
        let parsed = parse_archive_path(&valid).unwrap();
        assert_eq!(parsed.index.version_id, "1.0.0+1.21.1");

        let forge = root.path.join("forge.mrpack");
        write_pack(
            &forge,
            &index_value(
                "forge-1",
                "Forge Pack",
                Vec::new(),
                json!({ "minecraft": "1.20.1", "forge": "47.3.0" }),
            ),
            Vec::new(),
        );
        let forge_inspection = inspect_modpack_archive(forge.to_str().unwrap()).unwrap();
        assert_eq!(forge_inspection.loader, "forge");
        assert_eq!(forge_inspection.loader_version, "47.3.0");

        for dependencies in [
            json!({ "minecraft": "1.21.1", "neoforge": "21.1.0" }),
            json!({ "minecraft": "1.20.1", "forge": "47.3.0", "fabric-loader": "0.16.10" }),
        ] {
            let path = root.path.join("unsupported.mrpack");
            write_pack(
                &path,
                &index_value("1", "Unsupported", Vec::new(), dependencies),
                Vec::new(),
            );
            let error = parse_archive_path(&path).unwrap_err();
            assert!(
                error.contains("NeoForge") || error.contains("同时"),
                "{error}"
            );
        }

        let format_two = root.path.join("format2.mrpack");
        let mut bad_index = index.clone();
        bad_index["formatVersion"] = json!(2);
        write_pack(&format_two, &bad_index, Vec::new());
        assert!(parse_archive_path(&format_two)
            .unwrap_err()
            .contains("formatVersion 1"));

        let missing_sha512 = root.path.join("missing-sha512.mrpack");
        let mut entry = manifest_entry("mods/a.jar", b"a", None);
        entry["hashes"].as_object_mut().unwrap().remove("sha512");
        write_pack(
            &missing_sha512,
            &index_value(
                "1",
                "Missing Hash",
                vec![entry],
                json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" }),
            ),
            Vec::new(),
        );
        assert!(parse_archive_path(&missing_sha512)
            .unwrap_err()
            .contains("SHA-512"));

        for unsafe_path in [
            "../escape.txt",
            "/absolute.txt",
            "C:/drive.txt",
            "a\\b.txt",
            "overrides/../escape.txt",
            "overrides/CON.txt",
            "overrides/.lumen-modpack.json",
        ] {
            let path = root.path.join("unsafe.mrpack");
            write_pack(
                &path,
                &index_value(
                    "1",
                    "Unsafe",
                    Vec::new(),
                    json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" }),
                ),
                vec![(
                    Box::leak(format!("overrides/{unsafe_path}").into_boxed_str()),
                    b"bad".to_vec(),
                )],
            );
            assert!(
                parse_archive_path(&path).is_err(),
                "unsafe path should fail: {unsafe_path}"
            );
        }

        let bad_manifest_path = root.path.join("bad-manifest-path.mrpack");
        write_pack(
            &bad_manifest_path,
            &index_value(
                "1",
                "Bad Path",
                vec![manifest_entry("../escape.jar", b"bad", None)],
                json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" }),
            ),
            Vec::new(),
        );
        assert!(parse_archive_path(&bad_manifest_path).is_err());

        let bad_url = root.path.join("bad-url.mrpack");
        let mut entry = manifest_entry("mods/a.jar", b"a", None);
        entry["downloads"] = json!(["http://cdn.modrinth.com/a.jar"]);
        write_pack(
            &bad_url,
            &index_value(
                "1",
                "Bad URL",
                vec![entry],
                json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" }),
            ),
            Vec::new(),
        );
        assert!(parse_archive_path(&bad_url).is_err());

        let duplicate = root.path.join("duplicate.mrpack");
        write_pack(
            &duplicate,
            &index_value(
                "1",
                "Duplicate",
                vec![
                    manifest_entry("mods/a.jar", b"a", None),
                    manifest_entry("mods/A.jar", b"b", None),
                ],
                json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" }),
            ),
            Vec::new(),
        );
        assert!(parse_archive_path(&duplicate).is_err());
    }

    #[test]
    fn applies_override_precedence_and_ignores_server_and_unsupported_files() {
        let root = TestRoot::new("overrides");
        let path = root.path.join("precedence.mrpack");
        let index = index_value(
            "1.0.0",
            "Precedence",
            vec![
                manifest_entry("config/shared.txt", b"download", None),
                manifest_entry("config/download-only.txt", b"download-only", None),
                manifest_entry(
                    "config/optional.txt",
                    b"optional",
                    Some(json!({ "client": "optional" })),
                ),
                manifest_entry(
                    "mods/server-only.jar",
                    b"server-only",
                    Some(json!({ "client": "unsupported", "server": "required" })),
                ),
            ],
            json!({ "minecraft": "1.21.1", "fabric-loader": "0.16.10" }),
        );
        write_pack(
            &path,
            &index,
            vec![
                ("overrides/config/shared.txt", b"override-layer".to_vec()),
                (
                    "overrides/config/override-only.txt",
                    b"override-only".to_vec(),
                ),
                (
                    "client-overrides/config/shared.txt",
                    b"client-layer".to_vec(),
                ),
                (
                    "client-overrides/config/client-only.txt",
                    b"client-only".to_vec(),
                ),
                (
                    "server-overrides/config/server.txt",
                    b"server-only".to_vec(),
                ),
            ],
        );
        let parsed = parse_archive_path(&path).unwrap();
        assert_eq!(parsed.manifest_files.len(), 3);
        assert_eq!(parsed.overrides.len(), 3);
        assert_eq!(
            parsed.overrides["config/shared.txt"].layer,
            ManagedOrigin::ClientOverride
        );
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.contains("server-overrides")));
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.contains("1 个客户端不支持")));
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.contains("可选客户端文件")));

        let staging = root.path.join("staging");
        let records =
            extract_overrides_to_staging(&path, &parsed, &staging, &AtomicBool::new(false))
                .unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(
            fs::read(staging.join("overrides/config/shared.txt")).unwrap(),
            b"client-layer"
        );
        assert_eq!(
            fs::read(staging.join("overrides/config/override-only.txt")).unwrap(),
            b"override-only"
        );
        assert_eq!(
            fs::read(staging.join("overrides/config/client-only.txt")).unwrap(),
            b"client-only"
        );
        assert!(!staging.join("overrides/config/server.txt").exists());
    }

    #[tokio::test]
    async fn update_plan_backs_up_and_protects_modified_custom_and_protected_files() {
        let root = TestRoot::new("update");
        let instances = InstanceManager::new(root.path.join("appdata"));
        let created = instances
            .create_instance(InstanceInput {
                name: "Update Fixture".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "fabric".to_string(),
                mod_loader_version: "0.16.10".to_string(),
            })
            .unwrap();
        let instance_id = created.selected_instance_id.unwrap();
        let instance = instances.resolve_instance(&instance_id).unwrap();
        let game_root = game_root(&instance);
        let canonical_root = canonical_game_root(&instance).unwrap();

        write_relative(&game_root, "mods/update.jar", b"old-update");
        write_relative(&game_root, "mods/remove.jar", b"old-remove");
        write_relative(&game_root, "config/modified.toml", b"user-edit");
        write_relative(&game_root, "config/removed-modified.toml", b"user-kept");
        write_relative(&game_root, "config/custom-conflict.toml", b"custom-value");
        write_relative(&game_root, "options.txt", b"fov:90\n");
        write_relative(&game_root, "saves/World/level.dat", b"precious-world");

        let old_records = BTreeMap::from([
            (
                "mods/update.jar".to_string(),
                make_record("mods/update.jar", ManagedOrigin::Download, b"old-update"),
            ),
            (
                "mods/remove.jar".to_string(),
                make_record("mods/remove.jar", ManagedOrigin::Download, b"old-remove"),
            ),
            (
                "config/modified.toml".to_string(),
                make_record("config/modified.toml", ManagedOrigin::Override, b"baseline"),
            ),
            (
                "config/removed-modified.toml".to_string(),
                make_record(
                    "config/removed-modified.toml",
                    ManagedOrigin::Override,
                    b"baseline-removed",
                ),
            ),
            (
                "options.txt".to_string(),
                make_record("options.txt", ManagedOrigin::Override, b"fov:90\n"),
            ),
        ]);
        let target_records = BTreeMap::from([
            (
                "mods/update.jar".to_string(),
                make_record("mods/update.jar", ManagedOrigin::Download, b"new-update"),
            ),
            (
                "mods/add.jar".to_string(),
                make_record("mods/add.jar", ManagedOrigin::Download, b"new-add"),
            ),
            (
                "mods/tracked.jar".to_string(),
                make_record(
                    "mods/tracked.jar",
                    ManagedOrigin::Download,
                    b"tracked-target",
                ),
            ),
            (
                "config/modified.toml".to_string(),
                make_record(
                    "config/modified.toml",
                    ManagedOrigin::Override,
                    b"target-modified",
                ),
            ),
            (
                "config/custom-conflict.toml".to_string(),
                make_record(
                    "config/custom-conflict.toml",
                    ManagedOrigin::Override,
                    b"target-custom",
                ),
            ),
            (
                "config/new.toml".to_string(),
                make_record("config/new.toml", ManagedOrigin::Override, b"new-config"),
            ),
            (
                "options.txt".to_string(),
                make_record("options.txt", ManagedOrigin::Override, b"fov:70\n"),
            ),
            (
                "saves/InjectedWorld/level.dat".to_string(),
                make_record(
                    "saves/InjectedWorld/level.dat",
                    ManagedOrigin::Override,
                    b"injected-world",
                ),
            ),
            (
                "logs/injected.log".to_string(),
                make_record(
                    "logs/injected.log",
                    ManagedOrigin::Override,
                    b"injected-log",
                ),
            ),
        ]);
        let staging_game = root.path.join("staging/game");
        write_relative(&staging_game, "mods/update.jar", b"new-update");
        write_relative(&staging_game, "mods/add.jar", b"new-add");
        write_relative(&staging_game, "mods/tracked.jar", b"tracked-target");
        write_relative(&staging_game, "config/modified.toml", b"target-modified");
        write_relative(
            &staging_game,
            "config/custom-conflict.toml",
            b"target-custom",
        );
        write_relative(&staging_game, "config/new.toml", b"new-config");
        write_relative(&staging_game, "options.txt", b"fov:70\n");
        write_relative(
            &staging_game,
            "saves/InjectedWorld/level.dat",
            b"injected-world",
        );
        write_relative(&staging_game, "logs/injected.log", b"injected-log");

        let protected_mod_paths = HashSet::from(["mods/tracked.jar".to_string()]);
        let plan = build_update_plan(
            &canonical_root,
            &staging_game,
            &old_records,
            &target_records,
            &protected_mod_paths,
        )
        .unwrap();
        assert_eq!(plan.added, 2);
        assert_eq!(plan.updated, 1);
        assert_eq!(plan.removed, 1);
        assert_eq!(plan.preserved, 7);
        assert!(!plan.final_records.contains_key("mods/tracked.jar"));
        assert!(!plan
            .final_records
            .contains_key("saves/InjectedWorld/level.dat"));
        assert!(!plan.final_records.contains_key("logs/injected.log"));
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.contains("Modrinth 模组管理")));
        assert!(plan
            .warnings
            .iter()
            .any(|warning| warning.contains("未创建更新文件")));

        let old_state = PersistedModpackState {
            schema_version: STATE_SCHEMA_VERSION,
            pack: InstalledModpack {
                instance_id: instance.id.clone(),
                instance_name: instance.name.clone(),
                project_id: Some("proj1234".to_string()),
                version_id: Some("version1".to_string()),
                slug: Some("fixture".to_string()),
                title: "Update Fixture".to_string(),
                version_number: "1.0.0".to_string(),
                minecraft_version: "1.21.1".to_string(),
                loader: "fabric".to_string(),
                loader_version: "0.16.10".to_string(),
                icon_url: None,
                source: "modrinth".to_string(),
                installed_at: 1,
                updated_at: 1,
                file_count: old_records.len(),
                total_bytes: 0,
            },
            manifest_version_id: "1.0.0".to_string(),
            manifest_name: "Update Fixture".to_string(),
            manifest_summary: None,
            dependencies: BTreeMap::from([
                ("minecraft".to_string(), "1.21.1".to_string()),
                ("fabric-loader".to_string(), "0.16.10".to_string()),
            ]),
            managed_files: old_records,
        };
        write_persisted_state(&instance, &old_state).unwrap();
        let backup_dir = create_update_backup_dir(&instance).unwrap();
        prepare_update_backup(
            &instance,
            &old_state,
            &plan,
            &backup_dir,
            &canonical_root,
            None,
        )
        .unwrap();
        assert_eq!(
            fs::read(backup_dir.join("saves/World/level.dat")).unwrap(),
            b"precious-world"
        );
        assert_eq!(
            fs::read(backup_dir.join("options.txt")).unwrap(),
            b"fov:90\n"
        );
        assert_eq!(
            fs::read(backup_dir.join("files/config/modified.toml")).unwrap(),
            b"user-edit"
        );
        assert_eq!(
            fs::read(backup_dir.join("files/config/custom-conflict.toml")).unwrap(),
            b"custom-value"
        );

        let applied = apply_update_plan(
            &canonical_root,
            &backup_dir,
            &plan,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert_eq!(read_relative(&game_root, "mods/update.jar"), b"new-update");
        assert_eq!(read_relative(&game_root, "mods/add.jar"), b"new-add");
        assert!(!game_root.join("mods/remove.jar").exists());
        assert_eq!(
            read_relative(&game_root, "config/modified.toml"),
            b"user-edit"
        );
        assert_eq!(
            read_relative(&game_root, "config/removed-modified.toml"),
            b"user-kept"
        );
        assert_eq!(
            read_relative(&game_root, "config/custom-conflict.toml"),
            b"custom-value"
        );
        assert_eq!(read_relative(&game_root, "options.txt"), b"fov:90\n");
        assert_eq!(
            read_relative(&game_root, "saves/World/level.dat"),
            b"precious-world"
        );
        assert!(!game_root.join("saves/InjectedWorld").exists());
        assert!(!game_root.join("logs/injected.log").exists());
        assert_eq!(read_relative(&game_root, "config/new.toml"), b"new-config");

        rollback_applied_changes(&applied).unwrap();
        assert_eq!(read_relative(&game_root, "mods/update.jar"), b"old-update");
        assert_eq!(read_relative(&game_root, "mods/remove.jar"), b"old-remove");
        assert!(!game_root.join("mods/add.jar").exists());
        assert!(!game_root.join("config/new.toml").exists());
    }

    struct UpdateRecoveryFixture {
        _root: TestRoot,
        instances: InstanceManager,
        instance: ManagedInstance,
        plan: UpdatePlan,
        backup_dir: PathBuf,
        old_state: PersistedModpackState,
        canonical_root: PathBuf,
        target: UpdateJournalTarget,
        journal_path: PathBuf,
    }

    fn update_recovery_fixture(label: &str) -> UpdateRecoveryFixture {
        let root = TestRoot::new(label);
        let instances = InstanceManager::new(root.path.clone());
        let created = instances
            .create_instance(InstanceInput {
                name: "Recovery Pack".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "fabric".to_string(),
                mod_loader_version: "0.16.10".to_string(),
            })
            .unwrap();
        let instance_id = created.selected_instance_id.unwrap();
        let instance = instances.resolve_instance(&instance_id).unwrap();
        let canonical_root = canonical_game_root(&instance).unwrap();
        let game_root = game_root(&instance);
        write_relative(&game_root, "mods/update.jar", b"old-update");
        write_relative(&game_root, "mods/remove.jar", b"old-remove");
        let old_records = BTreeMap::from([
            (
                "mods/remove.jar".to_string(),
                make_record("mods/remove.jar", ManagedOrigin::Download, b"old-remove"),
            ),
            (
                "mods/update.jar".to_string(),
                make_record("mods/update.jar", ManagedOrigin::Download, b"old-update"),
            ),
        ]);
        let old_state = PersistedModpackState {
            schema_version: STATE_SCHEMA_VERSION,
            pack: InstalledModpack {
                instance_id: instance.id.clone(),
                instance_name: instance.name.clone(),
                project_id: Some("proj1234".to_string()),
                version_id: Some("version1".to_string()),
                slug: Some("fixture".to_string()),
                title: "Recovery Pack".to_string(),
                version_number: "1.0.0".to_string(),
                minecraft_version: "1.21.1".to_string(),
                loader: "fabric".to_string(),
                loader_version: "0.16.10".to_string(),
                icon_url: None,
                source: "modrinth".to_string(),
                installed_at: 1,
                updated_at: 1,
                file_count: old_records.len(),
                total_bytes: 0,
            },
            manifest_version_id: "1.0.0".to_string(),
            manifest_name: "Recovery Pack".to_string(),
            manifest_summary: None,
            dependencies: BTreeMap::from([("minecraft".to_string(), "1.21.1".to_string())]),
            managed_files: old_records,
        };
        write_persisted_state(&instance, &old_state).unwrap();

        let staging_game = root.path.join("staging/game");
        write_relative(&staging_game, "mods/update.jar", b"new-update");
        write_relative(&staging_game, "mods/add.jar", b"new-add");
        let target_records = BTreeMap::from([
            (
                "mods/add.jar".to_string(),
                make_record("mods/add.jar", ManagedOrigin::Download, b"new-add"),
            ),
            (
                "mods/update.jar".to_string(),
                make_record("mods/update.jar", ManagedOrigin::Download, b"new-update"),
            ),
        ]);
        let plan = build_update_plan(
            &canonical_root,
            &staging_game,
            &old_state.managed_files,
            &target_records,
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(plan.added, 1);
        assert_eq!(plan.updated, 1);
        assert_eq!(plan.removed, 1);

        let backup_dir = create_update_backup_dir(&instance).unwrap();
        prepare_update_backup(
            &instance,
            &old_state,
            &plan,
            &backup_dir,
            &canonical_root,
            None,
        )
        .unwrap();
        let target = UpdateJournalTarget {
            manifest_version_id: "2.0.0".to_string(),
            pack_version_id: "version2".to_string(),
            pack_version_number: "2.0.0".to_string(),
            pack_updated_at: 700,
        };
        let journal_path = write_update_journal(
            &instance,
            &plan,
            &backup_dir,
            &canonical_root,
            target.clone(),
        )
        .unwrap();
        assert!(journal_path.is_file());
        assert!(backup_dir.join("instance.json").is_file());

        UpdateRecoveryFixture {
            _root: root,
            instances,
            instance,
            plan,
            backup_dir,
            old_state,
            canonical_root,
            target,
            journal_path,
        }
    }

    #[tokio::test]
    async fn update_journal_rolls_back_partial_apply_after_crash() {
        let fixture = update_recovery_fixture("recovery-rollback");
        let applied = apply_update_plan(
            &fixture.canonical_root,
            &fixture.backup_dir,
            &fixture.plan,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        drop(applied);
        let game_root = game_root(&fixture.instance);
        assert_eq!(read_relative(&game_root, "mods/update.jar"), b"new-update");
        assert_eq!(read_relative(&game_root, "mods/add.jar"), b"new-add");
        assert!(!game_root.join("mods/remove.jar").exists());

        fixture
            .instances
            .set_mod_loader_version(&fixture.instance.id, "fabric", "0.17.0")
            .unwrap();
        assert_eq!(
            recover_instance_update_journals(&fixture.instance).unwrap(),
            1
        );

        assert_eq!(read_relative(&game_root, "mods/update.jar"), b"old-update");
        assert_eq!(read_relative(&game_root, "mods/remove.jar"), b"old-remove");
        assert!(!game_root.join("mods/add.jar").exists());
        let restored_instance = fixture
            .instances
            .resolve_instance(&fixture.instance.id)
            .unwrap();
        assert_eq!(restored_instance.mod_loader_version, "0.16.10");
        let restored_state = load_persisted_state(&restored_instance)
            .unwrap()
            .expect("restored modpack state");
        assert_eq!(restored_state.manifest_version_id, "1.0.0");
        assert_eq!(restored_state.pack.version_id.as_deref(), Some("version1"));
        assert!(!fixture.journal_path.exists());
    }

    #[tokio::test]
    async fn update_journal_keeps_committed_target_and_only_clears_journal() {
        let fixture = update_recovery_fixture("recovery-committed");
        let applied = apply_update_plan(
            &fixture.canonical_root,
            &fixture.backup_dir,
            &fixture.plan,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        drop(applied);
        fixture
            .instances
            .set_mod_loader_version(&fixture.instance.id, "fabric", "0.17.0")
            .unwrap();
        let updated_instance = fixture
            .instances
            .resolve_instance(&fixture.instance.id)
            .unwrap();
        let mut updated_pack = fixture.old_state.pack.clone();
        updated_pack.version_id = Some(fixture.target.pack_version_id.clone());
        updated_pack.version_number = fixture.target.pack_version_number.clone();
        updated_pack.loader_version = "0.17.0".to_string();
        updated_pack.updated_at = fixture.target.pack_updated_at;
        updated_pack.file_count = fixture.plan.final_records.len();
        let new_state = PersistedModpackState {
            schema_version: STATE_SCHEMA_VERSION,
            pack: updated_pack,
            manifest_version_id: fixture.target.manifest_version_id.clone(),
            manifest_name: "Recovery Pack 2.0".to_string(),
            manifest_summary: None,
            dependencies: fixture.old_state.dependencies.clone(),
            managed_files: fixture.plan.final_records.clone(),
        };
        write_persisted_state(&updated_instance, &new_state).unwrap();

        assert_eq!(
            recover_instance_update_journals(&fixture.instance).unwrap(),
            1
        );

        let game_root = game_root(&fixture.instance);
        assert_eq!(read_relative(&game_root, "mods/update.jar"), b"new-update");
        assert_eq!(read_relative(&game_root, "mods/add.jar"), b"new-add");
        assert!(!game_root.join("mods/remove.jar").exists());
        let committed_instance = fixture
            .instances
            .resolve_instance(&fixture.instance.id)
            .unwrap();
        assert_eq!(committed_instance.mod_loader_version, "0.17.0");
        let committed_state = load_persisted_state(&committed_instance)
            .unwrap()
            .expect("committed modpack state");
        assert_eq!(
            committed_state.manifest_version_id,
            fixture.target.manifest_version_id
        );
        assert_eq!(
            committed_state.pack.updated_at,
            fixture.target.pack_updated_at
        );
        assert!(!fixture.journal_path.exists());
    }

    #[tokio::test]
    async fn recovery_preserves_corrupt_journal_and_still_rolls_back_valid_journal() {
        let fixture = update_recovery_fixture("recovery-corrupt-isolated");
        let applied = apply_update_plan(
            &fixture.canonical_root,
            &fixture.backup_dir,
            &fixture.plan,
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        drop(applied);

        let corrupt_dir = fixture.backup_dir.parent().unwrap().join("modpack-corrupt");
        fs::create_dir_all(&corrupt_dir).unwrap();
        let corrupt_path = corrupt_dir.join(UPDATE_JOURNAL_FILE);
        let corrupt_bytes = b"{not valid journal json";
        fs::write(&corrupt_path, corrupt_bytes).unwrap();

        let error = recover_instance_update_journals(&fixture.instance).unwrap_err();
        assert!(error.contains("更新恢复日志损坏"));
        assert_eq!(fs::read(&corrupt_path).unwrap(), corrupt_bytes);
        assert!(!fixture.journal_path.exists());

        let game_root = game_root(&fixture.instance);
        assert_eq!(read_relative(&game_root, "mods/update.jar"), b"old-update");
        assert_eq!(read_relative(&game_root, "mods/remove.jar"), b"old-remove");
        assert!(!game_root.join("mods/add.jar").exists());
    }

    #[tokio::test]
    async fn recovery_rejects_unsafe_journal_path_without_touching_the_target() {
        let fixture = update_recovery_fixture("recovery-unsafe-path");
        let mut journal = read_update_journal(&fixture.journal_path).unwrap();
        journal.changes[0].path = "../escape.txt".to_string();
        journal.changes[0].original_existed = false;
        let journal_bytes = serde_json::to_vec(&journal).unwrap();
        fs::write(&fixture.journal_path, &journal_bytes).unwrap();
        let escaped_target = PathBuf::from(&fixture.instance.instance_directory).join("escape.txt");
        fs::write(&escaped_target, b"sentinel").unwrap();

        let error = recover_instance_update_journals(&fixture.instance).unwrap_err();
        assert!(error.contains("不安全路径段"));
        assert_eq!(fs::read(&fixture.journal_path).unwrap(), journal_bytes);
        assert_eq!(fs::read(&escaped_target).unwrap(), b"sentinel");
        let game_root = game_root(&fixture.instance);
        assert_eq!(read_relative(&game_root, "mods/update.jar"), b"old-update");
        assert_eq!(read_relative(&game_root, "mods/remove.jar"), b"old-remove");
    }

    #[tokio::test]
    async fn exports_existing_instance_with_modrinth_manifest_and_user_overrides() {
        let root = TestRoot::new("export-existing");
        let instances = InstanceManager::new(root.path.join("appdata"));
        let created = instances
            .create_instance(InstanceInput {
                name: "Existing Fabric".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "fabric".to_string(),
                mod_loader_version: "0.16.10".to_string(),
            })
            .unwrap();
        let instance_id = created.selected_instance_id.unwrap();
        let instance = instances.resolve_instance(&instance_id).unwrap();
        let game_root = game_root(&instance);
        let tracked_bytes = b"tracked-mod-bytes";
        let (sha1, sha512, size) = file_hashes_for(tracked_bytes);
        write_relative(&game_root, "mods/tracked.jar", tracked_bytes);
        write_relative(&game_root, "mods/manual.jar", b"manual-mod");
        write_relative(&game_root, "config/custom.toml", b"custom=true\n");
        write_relative(&game_root, "resourcepacks/pack.zip", b"resource-pack");
        write_relative(&game_root, "options.txt", b"fov:100\n");
        write_relative(&game_root, "saves/World/level.dat", b"private-world");
        write_relative(&game_root, "logs/latest.log", b"private-log");
        let mod_state = json!({
            "schemaVersion": 1,
            "mods": {
                "AANobbMI": {
                    "projectId": "AANobbMI",
                    "versionId": "abc12345",
                    "filename": "tracked.jar",
                    "enabled": true,
                    "sha1": sha1,
                    "sha512": sha512,
                    "size": size
                }
            }
        });
        write_relative(
            &game_root,
            "mods/.lumen-mod-state.json",
            &serde_json::to_vec_pretty(&mod_state).unwrap(),
        );

        let manager = ModpackManager::new(root.path.join("appdata"));
        let destination = root.path.join("existing-export.mrpack");
        let result = export_pack_core_blocking(
            &instance,
            None,
            destination.to_str().unwrap(),
            Arc::new(AtomicBool::new(false)),
            None,
        )
        .unwrap();
        assert_eq!(result.manifest_files, 1);
        assert_eq!(result.override_files, 4);
        assert_eq!(result.files, 5);
        assert!(result
            .warnings
            .iter()
            .any(|warning| warning.contains("已排除目录：saves")));
        assert!(result
            .warnings
            .iter()
            .any(|warning| warning.contains("已排除目录：logs")));
        assert!(!state_path(&instance).exists());
        let _ = manager;

        let parsed = parse_archive_path(&destination).unwrap();
        assert_eq!(parsed.index.format_version, 1);
        assert_eq!(parsed.index.dependencies["minecraft"], "1.21.1");
        assert_eq!(parsed.index.dependencies["fabric-loader"], "0.16.10");
        assert_eq!(parsed.manifest_files.len(), 1);
        assert_eq!(parsed.manifest_files[0].path, "mods/tracked.jar");
        assert_eq!(
            parsed.manifest_files[0].downloads,
            vec!["https://cdn.modrinth.com/data/AANobbMI/versions/abc12345/tracked.jar"]
        );
        assert!(parsed.overrides.contains_key("config/custom.toml"));
        assert!(parsed.overrides.contains_key("mods/manual.jar"));
        assert!(parsed.overrides.contains_key("options.txt"));
        assert!(parsed.overrides.contains_key("resourcepacks/pack.zip"));
        assert!(!parsed
            .overrides
            .keys()
            .any(|path| path.starts_with("saves/")));
        assert!(!parsed
            .overrides
            .keys()
            .any(|path| path.starts_with("logs/")));
        assert!(!parsed
            .overrides
            .keys()
            .any(|path| path.contains(".lumen-mod-state")));
    }

    #[tokio::test]
    async fn export_import_roundtrip_preserves_overrides_and_manifest_version_id() {
        let root = TestRoot::new("roundtrip");
        let instances = InstanceManager::new(root.path.join("appdata"));
        let created = instances
            .create_instance(InstanceInput {
                name: "Roundtrip Pack".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 4096,
                java_path: String::new(),
                mod_loader: "fabric".to_string(),
                mod_loader_version: "0.16.10".to_string(),
            })
            .unwrap();
        let instance_id = created.selected_instance_id.unwrap();
        let instance = instances.resolve_instance(&instance_id).unwrap();
        let game_root = game_root(&instance);
        let settings = b"setting=true\n";
        let local_jar = b"local-mod-bytes";
        let options = b"fov:90\n";
        write_relative(&game_root, "config/settings.toml", settings);
        write_relative(&game_root, "mods/local.jar", local_jar);
        write_relative(&game_root, "options.txt", options);
        write_relative(&game_root, "config/untracked.toml", b"extra=true\n");
        let records = BTreeMap::from([
            (
                "config/settings.toml".to_string(),
                make_record("config/settings.toml", ManagedOrigin::Override, settings),
            ),
            (
                "mods/local.jar".to_string(),
                make_record("mods/local.jar", ManagedOrigin::Override, local_jar),
            ),
            (
                "options.txt".to_string(),
                make_record("options.txt", ManagedOrigin::ClientOverride, options),
            ),
        ]);
        let state = PersistedModpackState {
            schema_version: STATE_SCHEMA_VERSION,
            pack: InstalledModpack {
                instance_id: instance.id.clone(),
                instance_name: instance.name.clone(),
                project_id: None,
                version_id: None,
                slug: None,
                title: "Roundtrip Pack".to_string(),
                version_number: "1.0.0+1.21.1".to_string(),
                minecraft_version: "1.21.1".to_string(),
                loader: "fabric".to_string(),
                loader_version: "0.16.10".to_string(),
                icon_url: None,
                source: "local".to_string(),
                installed_at: 1,
                updated_at: 1,
                file_count: records.len(),
                total_bytes: 0,
            },
            manifest_version_id: "1.0.0+1.21.1".to_string(),
            manifest_name: "Roundtrip Pack".to_string(),
            manifest_summary: Some("roundtrip".to_string()),
            dependencies: BTreeMap::from([
                ("minecraft".to_string(), "1.21.1".to_string()),
                ("fabric-loader".to_string(), "0.16.10".to_string()),
            ]),
            managed_files: records,
        };
        write_persisted_state(&instance, &state).unwrap();
        let owned = pack_owned_mod_files(&instance).unwrap();
        assert_eq!(owned.len(), 1);
        assert_eq!(owned[0].filename, "local.jar");
        assert_eq!(owned[0].path, game_root.join("mods").join("local.jar"));

        let destination = root.path.join("roundtrip.mrpack");
        let result = export_pack_core_blocking(
            &instance,
            Some(&state),
            destination.to_str().unwrap(),
            Arc::new(AtomicBool::new(false)),
            None,
        )
        .unwrap();
        assert_eq!(result.manifest_files, 0);
        assert_eq!(result.override_files, 4);
        assert_eq!(result.files, 4);

        let parsed = parse_archive_path(&destination).unwrap();
        assert_eq!(parsed.index.version_id, "1.0.0+1.21.1");
        assert!(parsed.manifest_files.is_empty());
        assert_eq!(parsed.overrides.len(), 4);
        assert_eq!(
            parsed.overrides["options.txt"].layer,
            ManagedOrigin::ClientOverride
        );

        let staging = root.path.join("import-staging");
        let imported_records =
            extract_overrides_to_staging(&destination, &parsed, &staging, &AtomicBool::new(false))
                .unwrap();
        let staged_game = staging.join("game");
        copy_tree(&staging.join("overrides"), &staged_game).unwrap();
        let imported_game = root.path.join("imported-game");
        fs::create_dir_all(&imported_game).unwrap();
        let canonical_imported = imported_game.canonicalize().unwrap();
        commit_staged_tree(
            &staged_game,
            &canonical_imported,
            &imported_records,
            &Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert_eq!(
            read_relative(&imported_game, "config/settings.toml"),
            settings
        );
        assert_eq!(
            read_relative(&imported_game, "config/untracked.toml"),
            b"extra=true\n"
        );
        assert_eq!(read_relative(&imported_game, "mods/local.jar"), local_jar);
        assert_eq!(read_relative(&imported_game, "options.txt"), options);
    }

    #[tokio::test]
    #[ignore = "访问真实 Modrinth API 并下载整合包归档"]
    async fn real_modrinth_metadata_and_archive_inspection() {
        let root = TestRoot::new("real-modrinth");
        let manager = ModpackManager::new(root.path.clone());
        let search = manager
            .search_modpacks("Fabulously Optimized", 0, 5, Some("fabric"), None)
            .await
            .unwrap();
        assert!(search.hits.iter().any(|hit| hit.project_id == "1KVo5zza"));
        let project = manager.modpack_project("1KVo5zza").await.unwrap();
        assert_eq!(project.id, "1KVo5zza");
        assert!(project.loaders.iter().any(|loader| loader == "fabric"));
        let versions = manager.modpack_versions("1KVo5zza").await.unwrap();
        let version = versions
            .iter()
            .find(|version| version.version_number == "15.0.0")
            .expect("known Fabulously Optimized release");
        let inspection = manager
            .inspect_modrinth_modpack_version(&version.id)
            .await
            .unwrap();
        assert_eq!(inspection.minecraft_version, "26.3");
        assert_eq!(inspection.loader, "fabric");
        assert_eq!(inspection.loader_version, "0.20.1");
        assert!(inspection.files > 0);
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
    description: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    downloads: Option<u64>,
    #[serde(default, alias = "followers")]
    follows: Option<u64>,
    #[serde(default)]
    categories: Option<Vec<String>>,
    #[serde(default)]
    display_categories: Option<Vec<String>>,
    #[serde(default)]
    versions: Option<Vec<String>>,
    #[serde(default, alias = "updated")]
    date_modified: Option<String>,
}

fn map_search_hit(raw: RawSearchHit) -> ModpackSearchHit {
    let categories = raw.categories.unwrap_or_default();
    let loaders = derive_loaders(&categories);
    let display_categories = raw
        .display_categories
        .filter(|items| !items.is_empty())
        .unwrap_or_else(|| categories.clone());
    ModpackSearchHit {
        project_id: raw.project_id,
        slug: raw.slug,
        title: raw.title,
        description: raw.description.unwrap_or_default(),
        author: raw.author.unwrap_or_default(),
        icon_url: safe_optional_modrinth_url(raw.icon_url),
        downloads: raw.downloads.unwrap_or_default(),
        follows: raw.follows.unwrap_or_default(),
        display_categories,
        categories,
        game_versions: raw.versions.unwrap_or_default(),
        loaders,
        date_modified: raw.date_modified.unwrap_or_default(),
    }
}

#[derive(Debug, Deserialize)]
struct RawProject {
    id: String,
    slug: String,
    title: String,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    project_type: Option<String>,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    icon_url: Option<String>,
    #[serde(default)]
    downloads: Option<u64>,
    #[serde(default, alias = "followers")]
    follows: Option<u64>,
    #[serde(default)]
    categories: Option<Vec<String>>,
    #[serde(default)]
    display_categories: Option<Vec<String>>,
    #[serde(default)]
    game_versions: Option<Vec<String>>,
    #[serde(default)]
    loaders: Option<Vec<String>>,
    #[serde(default)]
    versions: Option<Vec<String>>,
    #[serde(default)]
    source_url: Option<String>,
    #[serde(default)]
    issues_url: Option<String>,
    #[serde(default)]
    wiki_url: Option<String>,
    #[serde(default, alias = "updated")]
    date_modified: Option<String>,
}

fn map_project(raw: RawProject) -> Result<ModpackProject, String> {
    validate_api_id(&raw.id, "Modrinth 项目 ID")?;
    if raw.project_type.as_deref() != Some("modpack") {
        return Err("该项目不是 Modrinth 整合包项目".to_string());
    }
    let categories = raw.categories.unwrap_or_default();
    let loaders = raw.loaders.unwrap_or_default();
    let loaders = if loaders.is_empty() {
        derive_loaders(&categories)
    } else {
        loaders
    };
    let display_categories = raw
        .display_categories
        .filter(|items| !items.is_empty())
        .unwrap_or_else(|| categories.clone());
    Ok(ModpackProject {
        id: raw.id,
        slug: raw.slug,
        title: raw.title,
        description: raw.description.unwrap_or_default(),
        body: raw.body.unwrap_or_default(),
        author: raw.author.unwrap_or_default(),
        icon_url: safe_optional_modrinth_url(raw.icon_url),
        downloads: raw.downloads.unwrap_or_default(),
        follows: raw.follows.unwrap_or_default(),
        display_categories,
        categories,
        game_versions: raw.game_versions.unwrap_or_default(),
        loaders,
        versions: raw.versions.unwrap_or_default(),
        source_url: safe_optional_https_url(raw.source_url),
        issues_url: safe_optional_https_url(raw.issues_url),
        wiki_url: safe_optional_https_url(raw.wiki_url),
        date_modified: raw.date_modified.unwrap_or_default(),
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
    files: Vec<RawFile>,
    #[serde(default)]
    date_published: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    status: Option<String>,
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

fn map_version(raw: RawVersion) -> Result<ModpackVersion, String> {
    validate_api_id(&raw.id, "Modrinth 版本 ID")?;
    validate_api_id(&raw.project_id, "Modrinth 项目 ID")?;
    if raw
        .status
        .as_deref()
        .is_some_and(|status| status != "listed")
    {
        return Err("该 Modrinth 版本当前未公开发布".to_string());
    }
    let files = raw
        .files
        .into_iter()
        .map(|file| ModpackVersionFile {
            url: file.url,
            filename: file.filename,
            primary: file.primary,
            size: file.size,
            sha1: file.hashes.get("sha1").cloned().unwrap_or_default(),
            sha512: file.hashes.get("sha512").cloned().unwrap_or_default(),
        })
        .collect();
    Ok(ModpackVersion {
        id: raw.id,
        project_id: raw.project_id,
        name: raw.name,
        version_number: raw.version_number,
        version_type: raw.version_type,
        game_versions: raw.game_versions,
        loaders: raw.loaders,
        files,
        date_published: raw.date_published,
        downloads: raw.downloads,
    })
}

fn derive_loaders(categories: &[String]) -> Vec<String> {
    let mut present = HashSet::new();
    for category in categories {
        let lower = category.to_ascii_lowercase();
        if KNOWN_LOADERS.contains(&lower.as_str()) {
            present.insert(lower);
        }
    }
    KNOWN_LOADERS
        .iter()
        .filter(|loader| present.contains(**loader))
        .map(|loader| (*loader).to_string())
        .collect()
}

async fn fetch_json_limited<T: for<'de> Deserialize<'de>>(
    _client: &Client,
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
            400 => format!("{context}：请求参数无效"),
            404 => format!("{context}：请求的项目或版本不存在"),
            429 => format!("{context}：Modrinth 请求过于频繁，请稍后重试"),
            500..=599 => format!("{context}：Modrinth 服务暂时不可用"),
            code => format!("{context}：HTTP {code}"),
        });
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_API_BYTES as u64)
    {
        return Err(format!("{context}：Modrinth 响应过大"));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| format!("{context}：读取 Modrinth 响应失败"))?;
    if bytes.len() > MAX_API_BYTES {
        return Err(format!("{context}：Modrinth 响应过大"));
    }
    serde_json::from_slice(&bytes).map_err(|_| format!("{context}：Modrinth 响应格式异常"))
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
    let parsed = Url::parse(&raw).ok()?;
    if parsed.scheme() != "https" || parsed.username() != "" || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    (host == "modrinth.com" || host.ends_with(".modrinth.com")).then(|| parsed.to_string())
}

fn safe_optional_https_url(raw: Option<String>) -> Option<String> {
    let raw = raw?.trim().to_string();
    let parsed = Url::parse(&raw).ok()?;
    (parsed.scheme() == "https" && parsed.host_str().is_some()).then(|| parsed.to_string())
}

fn sort_versions_newest_first(versions: &mut [ModpackVersion]) {
    versions.sort_by(|left, right| {
        let left_time = parse_rfc3339_millis(&left.date_published);
        let right_time = parse_rfc3339_millis(&right.date_published);
        right_time
            .cmp(&left_time)
            .then_with(|| right.date_published.cmp(&left.date_published))
            .then_with(|| left.id.cmp(&right.id))
    });
}

fn parse_rfc3339_millis(raw: &str) -> i128 {
    let Some((date, time_and_zone)) = raw.trim().split_once('T') else {
        return i128::MIN;
    };
    let Some((time, zone)) = time_and_zone
        .strip_suffix('Z')
        .map(|time| (time, "Z"))
        .or_else(|| {
            let mut split_at = None;
            for (index, character) in time_and_zone.char_indices() {
                if index > 0 && matches!(character, '+' | '-') {
                    split_at = Some(index);
                    break;
                }
            }
            split_at.map(|index| (&time_and_zone[..index], &time_and_zone[index..]))
        })
    else {
        return i128::MIN;
    };
    let date_parts = date
        .split('-')
        .map(str::parse::<i64>)
        .collect::<Result<Vec<_>, _>>();
    let Ok(date_parts) = date_parts else {
        return i128::MIN;
    };
    if date_parts.len() != 3 {
        return i128::MIN;
    }
    let time_parts = time
        .split(':')
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>();
    let Ok(time_parts) = time_parts else {
        return i128::MIN;
    };
    if time_parts.len() != 3 {
        return i128::MIN;
    }
    let offset_seconds = if zone == "Z" {
        0_i64
    } else {
        let sign = if zone.starts_with('+') { 1_i64 } else { -1_i64 };
        let Some((hours, minutes)) = zone[1..].split_once(':') else {
            return i128::MIN;
        };
        let (Ok(hours), Ok(minutes)) = (hours.parse::<i64>(), minutes.parse::<i64>()) else {
            return i128::MIN;
        };
        sign * (hours * 3600 + minutes * 60)
    };
    let days = days_from_civil(date_parts[0], date_parts[1], date_parts[2]);
    let seconds = days * 86_400
        + time_parts[0] as i64 * 3600
        + time_parts[1] as i64 * 60
        + time_parts[2] as i64
        - offset_seconds;
    let millis = (time_parts[2].fract().abs() * 1000.0).round() as i64;
    (seconds as i128) * 1000 + millis as i128
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct MrpackIndex {
    format_version: u32,
    game: String,
    version_id: String,
    name: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    files: Vec<MrpackFile>,
    #[serde(default)]
    dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct MrpackFile {
    path: String,
    #[serde(default)]
    hashes: BTreeMap<String, String>,
    #[serde(default)]
    env: Option<MrpackEnv>,
    #[serde(default)]
    downloads: Vec<String>,
    #[serde(default)]
    file_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct MrpackEnv {
    #[serde(default = "default_env_value")]
    client: String,
    #[serde(default = "default_env_value")]
    server: String,
}

fn default_env_value() -> String {
    "required".to_string()
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ManagedOrigin {
    Download,
    Override,
    ClientOverride,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct ManagedFileRecord {
    path: String,
    origin: ManagedOrigin,
    sha1: String,
    sha512: String,
    size: u64,
    #[serde(default)]
    downloads: Vec<String>,
    #[serde(default)]
    env: Option<MrpackEnv>,
}

#[derive(Debug, Clone)]
struct PreparedManifestFile {
    path: String,
    sha1: String,
    sha512: String,
    size: u64,
    downloads: Vec<String>,
    env: MrpackEnv,
}

impl PreparedManifestFile {
    fn to_record(&self) -> ManagedFileRecord {
        ManagedFileRecord {
            path: self.path.clone(),
            origin: ManagedOrigin::Download,
            sha1: self.sha1.clone(),
            sha512: self.sha512.clone(),
            size: self.size,
            downloads: self.downloads.clone(),
            env: Some(self.env.clone()),
        }
    }
}

#[derive(Debug, Clone)]
struct PreparedOverride {
    path: String,
    zip_index: usize,
    zip_name: String,
    layer: ManagedOrigin,
    size: u64,
}

#[derive(Debug, Clone)]
struct ParsedArchive {
    index: MrpackIndex,
    manifest_files: Vec<PreparedManifestFile>,
    overrides: BTreeMap<String, PreparedOverride>,
    total_bytes: u64,
    warnings: Vec<String>,
}

fn parse_archive_path(path: &Path) -> Result<ParsedArchive, String> {
    parse_archive_path_with_cancel(path, None)
}

fn parse_archive_path_with_cancel(
    path: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<ParsedArchive, String> {
    if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
        return Err("整合包操作已取消".to_string());
    }
    let metadata = fs::metadata(path)
        .map_err(|error| format!("读取整合包文件 {} 失败：{error}", path.display()))?;
    if !metadata.is_file() {
        return Err("整合包路径不是普通文件".to_string());
    }
    if metadata.len() == 0 || metadata.len() > MAX_ARCHIVE_BYTES {
        return Err(format!(
            "整合包文件大小异常：{} 字节（上限 {} 字节）",
            metadata.len(),
            MAX_ARCHIVE_BYTES
        ));
    }
    let file =
        File::open(path).map_err(|error| format!("打开整合包 {} 失败：{error}", path.display()))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("解析 .mrpack ZIP 失败：{error}"))?;
    archive
        .validate_header_consistency()
        .map_err(|error| format!(".mrpack ZIP 头信息不一致：{error}"))?;
    if archive.is_empty() || archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(format!(
            "整合包条目数量异常：{}（上限 {}）",
            archive.len(),
            MAX_ARCHIVE_ENTRIES
        ));
    }

    let mut seen_archive_names = HashSet::new();
    let mut declared_uncompressed = 0_u64;
    let mut index_bytes: Option<Vec<u8>> = None;
    let mut override_candidates: BTreeMap<String, PreparedOverride> = BTreeMap::new();
    let mut ignored_server_overrides = false;

    for index in 0..archive.len() {
        if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            return Err("整合包操作已取消".to_string());
        }
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取整合包条目失败：{error}"))?;
        let raw_name = entry
            .name()
            .map_err(|error| format!("读取整合包条目名称失败：{error}"))?
            .to_string();
        if raw_name.is_empty() || raw_name.contains('\\') {
            return Err(format!("整合包包含不安全条目路径：{raw_name}"));
        }
        let is_dir = raw_name.ends_with('/');
        let normalized_name = if is_dir {
            raw_name.trim_end_matches('/').to_string()
        } else {
            raw_name.clone()
        };
        if normalized_name.is_empty() {
            continue;
        }
        validate_relative_path(&normalized_name, "整合包条目路径")?;
        if !seen_archive_names.insert(normalized_name.to_ascii_lowercase()) {
            return Err(format!(
                "整合包包含重复条目（不区分大小写）：{normalized_name}"
            ));
        }
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170_000;
            if kind == 0o120_000 {
                return Err(format!("整合包拒绝符号链接条目：{normalized_name}"));
            }
            if kind != 0 && kind != 0o100_000 && kind != 0o040_000 {
                return Err(format!("整合包包含不支持的文件类型：{normalized_name}"));
            }
        }
        let declared_size = entry.size();
        declared_uncompressed = declared_uncompressed.saturating_add(declared_size);
        if declared_uncompressed > MAX_UNCOMPRESSED_BYTES {
            return Err("整合包解压后体积超过安全上限".to_string());
        }

        if normalized_name == "modrinth.index.json" {
            if is_dir {
                return Err("modrinth.index.json 必须是文件".to_string());
            }
            if declared_size > MAX_INDEX_BYTES {
                return Err("modrinth.index.json 超过大小上限".to_string());
            }
            let mut bytes = Vec::new();
            entry
                .by_ref()
                .take(MAX_INDEX_BYTES + 1)
                .read_to_end(&mut bytes)
                .map_err(|error| format!("读取 modrinth.index.json 失败：{error}"))?;
            if bytes.len() as u64 > MAX_INDEX_BYTES {
                return Err("modrinth.index.json 超过大小上限".to_string());
            }
            index_bytes = Some(bytes);
            continue;
        }

        if let Some(rest) = normalized_name.strip_prefix("overrides/") {
            if !is_dir {
                insert_override_candidate(
                    &mut override_candidates,
                    rest,
                    index,
                    &normalized_name,
                    ManagedOrigin::Override,
                    declared_size,
                )?;
            }
        } else if let Some(rest) = normalized_name.strip_prefix("client-overrides/") {
            if !is_dir {
                insert_override_candidate(
                    &mut override_candidates,
                    rest,
                    index,
                    &normalized_name,
                    ManagedOrigin::ClientOverride,
                    declared_size,
                )?;
            }
        } else if normalized_name == "server-overrides"
            || normalized_name.starts_with("server-overrides/")
        {
            ignored_server_overrides = true;
        }
    }

    let index_bytes = index_bytes.ok_or_else(|| "整合包缺少 modrinth.index.json".to_string())?;
    let index: MrpackIndex = serde_json::from_slice(&index_bytes)
        .map_err(|error| format!("modrinth.index.json 格式无效：{error}"))?;
    validate_index(&index)?;
    let (manifest_files, skipped_files, optional_files) = prepare_manifest_files(&index)?;

    let mut all_paths = HashSet::new();
    for file in &manifest_files {
        let lower = file.path.to_ascii_lowercase();
        if !all_paths.insert(lower.clone()) {
            return Err(format!("整合包文件路径重复：{}", file.path));
        }
        if let Some(override_file) = override_candidates.get(&lower) {
            if override_file.path != file.path {
                return Err(format!(
                    "整合包清单文件与 overrides 路径大小写冲突：{} / {}",
                    file.path, override_file.path
                ));
            }
        }
    }
    for override_file in override_candidates.values() {
        all_paths.insert(override_file.path.to_ascii_lowercase());
    }
    validate_path_prefix_collisions(&all_paths)?;

    let mut total_bytes = manifest_files
        .iter()
        .fold(0_u64, |total, file| total.saturating_add(file.size));
    for item in override_candidates.values() {
        total_bytes = total_bytes.saturating_add(item.size);
    }
    if total_bytes > MAX_UNCOMPRESSED_BYTES {
        return Err("整合包安装文件总体积超过安全上限".to_string());
    }

    let mut warnings = Vec::new();
    if ignored_server_overrides {
        warnings.push("已忽略 server-overrides（仅服务端使用）".to_string());
    }
    if skipped_files > 0 {
        warnings.push(format!("已跳过 {skipped_files} 个客户端不支持的文件"));
    }
    if optional_files > 0 {
        warnings.push(format!(
            "包含 {optional_files} 个可选客户端文件，已按默认策略安装"
        ));
    }

    Ok(ParsedArchive {
        index,
        manifest_files,
        overrides: override_candidates,
        total_bytes,
        warnings,
    })
}

async fn parse_archive_path_async(
    path: &Path,
    cancel: Arc<AtomicBool>,
) -> Result<ParsedArchive, String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || {
        parse_archive_path_with_cancel(&path, Some(cancel.as_ref()))
    })
    .await
    .map_err(|error| format!("解析整合包归档任务异常：{error}"))?
}

fn insert_override_candidate(
    candidates: &mut BTreeMap<String, PreparedOverride>,
    relative: &str,
    zip_index: usize,
    zip_name: &str,
    layer: ManagedOrigin,
    size: u64,
) -> Result<(), String> {
    let destination = validate_relative_path(relative, "overrides 路径")?;
    if size > MAX_FILE_BYTES {
        return Err(format!("overrides 文件过大：{destination}"));
    }
    let key = destination.to_ascii_lowercase();
    let replace = match candidates.get(&key) {
        None => true,
        Some(existing) if existing.path != destination => {
            return Err(format!(
                "overrides 中存在路径大小写冲突：{} / {destination}",
                existing.path
            ));
        }
        Some(existing) => match (existing.layer, layer) {
            (ManagedOrigin::Override, ManagedOrigin::ClientOverride) => true,
            (ManagedOrigin::ClientOverride, ManagedOrigin::Override) => false,
            _ => return Err(format!("overrides 中存在重复目标路径：{destination}")),
        },
    };
    if replace {
        candidates.insert(
            key,
            PreparedOverride {
                path: destination,
                zip_index,
                zip_name: zip_name.to_string(),
                layer,
                size,
            },
        );
    }
    Ok(())
}

fn validate_index(index: &MrpackIndex) -> Result<(), String> {
    if index.format_version != 1 {
        return Err(format!(
            "不支持的 Modrinth 整合包格式版本：{}（仅支持 formatVersion 1）",
            index.format_version
        ));
    }
    if index.game != "minecraft" {
        return Err(format!("不支持的整合包游戏类型：{}", index.game));
    }
    if index.version_id.trim().is_empty()
        || index.version_id.chars().count() > 128
        || index.version_id.chars().any(char::is_control)
    {
        return Err("整合包 versionId 无效".to_string());
    }
    if index.name.trim().is_empty()
        || index.name.chars().count() > 200
        || index.name.chars().any(char::is_control)
    {
        return Err("整合包名称无效".to_string());
    }
    if index
        .summary
        .as_ref()
        .is_some_and(|summary| summary.chars().count() > 4000)
    {
        return Err("整合包 summary 过长".to_string());
    }
    let minecraft = index
        .dependencies
        .get("minecraft")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "整合包 dependencies 缺少 minecraft".to_string())?;
    validate_version_id(minecraft)?;
    let has_neoforge = index.dependencies.contains_key("neoforge");
    if has_neoforge {
        return Err("当前启动器尚不支持 NeoForge 整合包".to_string());
    }
    let forge = index.dependencies.get("forge");
    let fabric = index.dependencies.get("fabric-loader");
    let quilt = index.dependencies.get("quilt-loader");
    if usize::from(forge.is_some()) + usize::from(fabric.is_some()) + usize::from(quilt.is_some())
        > 1
    {
        return Err("整合包不能同时声明多个模组加载器".to_string());
    }
    if let Some(loader_version) = forge.or(fabric).or(quilt) {
        validate_loader_version(loader_version)?;
    }
    if index.files.len() > MAX_ARCHIVE_ENTRIES {
        return Err("整合包 files 数量超过安全上限".to_string());
    }
    Ok(())
}

fn prepare_manifest_files(
    index: &MrpackIndex,
) -> Result<(Vec<PreparedManifestFile>, usize, usize), String> {
    let mut files = Vec::new();
    let mut skipped = 0_usize;
    let mut optional = 0_usize;
    for raw in &index.files {
        let path = validate_relative_path(&raw.path, "整合包文件路径")?;
        if raw.file_size > MAX_FILE_BYTES {
            return Err(format!("整合包文件过大：{path}"));
        }
        let sha1 = raw
            .hashes
            .get("sha1")
            .ok_or_else(|| format!("整合包文件缺少 SHA-1：{path}"))?;
        let sha1 = normalize_sha1(sha1)?;
        let sha512 = raw
            .hashes
            .get("sha512")
            .ok_or_else(|| format!("整合包文件缺少 SHA-512：{path}"))?;
        let sha512 = normalize_sha512(sha512)?;
        if raw.downloads.is_empty() {
            return Err(format!("整合包文件缺少下载地址：{path}"));
        }
        for url in &raw.downloads {
            validate_download_url(url, true)?;
        }
        let env = normalize_env(raw.env.as_ref(), &path)?;
        if env.client == "unsupported" {
            skipped += 1;
            continue;
        }
        if env.client == "optional" {
            optional += 1;
        }
        files.push(PreparedManifestFile {
            path,
            sha1,
            sha512,
            size: raw.file_size,
            downloads: raw.downloads.clone(),
            env,
        });
    }
    Ok((files, skipped, optional))
}

fn normalize_env(raw: Option<&MrpackEnv>, path: &str) -> Result<MrpackEnv, String> {
    let normalize = |value: &str, label: &str| -> Result<String, String> {
        let value = value.trim().to_ascii_lowercase();
        match value.as_str() {
            "required" | "optional" | "unsupported" => Ok(value),
            _ => Err(format!("整合包文件 {path} 的 env.{label} 无效：{value}")),
        }
    };
    match raw {
        None => Ok(MrpackEnv {
            client: "required".to_string(),
            server: "required".to_string(),
        }),
        Some(env) => Ok(MrpackEnv {
            client: normalize(&env.client, "client")?,
            server: normalize(&env.server, "server")?,
        }),
    }
}

fn validate_path_prefix_collisions(paths: &HashSet<String>) -> Result<(), String> {
    for path in paths {
        let components = path.split('/').collect::<Vec<_>>();
        for end in 1..components.len() {
            let prefix = components[..end].join("/");
            if paths.contains(&prefix) {
                return Err(format!("整合包路径同时作为文件和目录：{prefix} / {path}"));
            }
        }
    }
    Ok(())
}

fn validate_relative_path(raw: &str, label: &str) -> Result<String, String> {
    if raw.is_empty()
        || raw.len() > 1024
        || raw != raw.trim()
        || raw.contains('\\')
        || raw.contains(':')
        || raw.chars().any(|character| {
            character.is_control() || matches!(character, '<' | '>' | '"' | '|' | '?' | '*')
        })
    {
        return Err(format!("{label}包含不安全字符：{raw}"));
    }
    if raw.starts_with('/') || raw.ends_with('/') {
        return Err(format!("{label}不允许绝对路径或尾部斜杠：{raw}"));
    }
    let components = raw.split('/').collect::<Vec<_>>();
    for (index, component) in components.iter().enumerate() {
        if component.is_empty() || *component == "." || *component == ".." {
            return Err(format!("{label}包含不安全路径段：{raw}"));
        }
        if component.ends_with('.') || component.ends_with(' ') {
            return Err(format!("{label}包含 Windows 不支持的路径结尾：{raw}"));
        }
        let lower = component.to_ascii_lowercase();
        let stem = lower.split('.').next().unwrap_or_default();
        let reserved = [
            "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
            "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
        ];
        if reserved.contains(&stem) {
            return Err(format!("{label}使用了 Windows 保留名称：{raw}"));
        }
        if lower.starts_with(".lumen-") {
            return Err(format!("{label}不能写入启动器内部状态路径：{raw}"));
        }
        if index == 0 && RESERVED_ROOT_PATHS.contains(&lower.as_str()) {
            return Err(format!("{label}不能覆盖启动器管理的路径：{raw}"));
        }
    }
    Ok(raw.to_string())
}

fn validate_loader_version(raw: &str) -> Result<String, String> {
    let normalized = raw.trim();
    if normalized.is_empty()
        || normalized.chars().count() > 64
        || normalized.chars().any(|character| {
            character.is_control()
                || !(character.is_ascii_alphanumeric()
                    || matches!(character, '.' | '-' | '_' | '+'))
        })
    {
        return Err(format!("整合包 Loader 版本无效：{raw}"));
    }
    Ok(normalized.to_string())
}

fn normalize_sha512(raw: &str) -> Result<String, String> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.len() != 128 || !normalized.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("无效的 SHA-512 校验值".to_string());
    }
    Ok(normalized)
}

fn validate_download_url(raw: &str, enforce_allowlist: bool) -> Result<String, String> {
    let parsed = Url::parse(raw.trim()).map_err(|_| "整合包下载地址格式无效".to_string())?;
    if parsed.scheme() != "https"
        || parsed.username() != ""
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return Err("整合包下载地址必须是无凭据、无自定义端口的 HTTPS URL".to_string());
    }
    let host = parsed
        .host_str()
        .map(|host| host.to_ascii_lowercase())
        .ok_or_else(|| "整合包下载地址缺少主机名".to_string())?;
    if enforce_allowlist {
        if !ALLOWED_PACK_HOSTS.contains(&host.as_str()) {
            return Err(format!("整合包下载地址使用了不受信任的主机：{host}"));
        }
    } else if !host_is_public(&host) {
        return Err(format!("整合包下载地址指向私有或本地主机：{host}"));
    }
    Ok(parsed.to_string())
}

fn host_is_public(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(ip) => {
                !(ip.is_private()
                    || ip.is_loopback()
                    || ip.is_link_local()
                    || ip.is_broadcast()
                    || ip.is_documentation()
                    || ip.is_unspecified())
            }
            std::net::IpAddr::V6(ip) => {
                !(ip.is_loopback()
                    || ip.is_unspecified()
                    || ip.is_unique_local()
                    || ip.is_unicast_link_local())
            }
        };
    }
    true
}

fn file_hashes_cancellable(
    path: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<(String, String, u64), String> {
    let metadata = fs::metadata(path).map_err(|error| format!("读取文件信息失败：{error}"))?;
    if !metadata.is_file() {
        return Err(format!("路径不是普通文件：{}", path.display()));
    }
    let mut file =
        File::open(path).map_err(|error| format!("读取文件 {} 失败：{error}", path.display()))?;
    let mut sha1 = Sha1::new();
    let mut sha512 = Sha512::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            return Err("整合包操作已取消".to_string());
        }
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("读取文件 {} 失败：{error}", path.display()))?;
        if read == 0 {
            break;
        }
        sha1.update(&buffer[..read]);
        sha512.update(&buffer[..read]);
    }
    Ok((
        format!("{:x}", sha1.finalize()),
        format!("{:x}", sha512.finalize()),
        metadata.len(),
    ))
}

fn file_hashes(path: &Path) -> Result<(String, String, u64), String> {
    file_hashes_cancellable(path, None)
}

fn verify_file_hashes(
    path: &Path,
    expected_sha1: &str,
    expected_sha512: &str,
    expected_size: u64,
) -> Result<(), String> {
    let (sha1, sha512, size) = file_hashes(path)?;
    if size != expected_size {
        return Err(format!("文件大小不符：期望 {expected_size}，实际 {size}"));
    }
    if !sha1.eq_ignore_ascii_case(expected_sha1) {
        return Err("文件 SHA-1 校验失败".to_string());
    }
    if !sha512.eq_ignore_ascii_case(expected_sha512) {
        return Err("文件 SHA-512 校验失败".to_string());
    }
    Ok(())
}

#[derive(Clone)]
struct ProgressReporter {
    app: Option<AppHandle>,
    snapshot: ModpackInstallSnapshot,
}

impl ProgressReporter {
    fn new(app: Option<&AppHandle>, job_id: &str, operation: &str, pack_title: &str) -> Self {
        Self {
            app: app.cloned(),
            snapshot: ModpackInstallSnapshot {
                job_id: job_id.to_string(),
                operation: operation.to_string(),
                instance_id: None,
                pack_title: pack_title.to_string(),
                stage: "starting".to_string(),
                message: "正在准备整合包操作…".to_string(),
                current: 0,
                total: 0,
                percent: 0.0,
                error: None,
                updated_at: now_millis(),
            },
        }
    }

    fn emit(&self) {
        if let Some(app) = self.app.as_ref() {
            let _ = app.emit(MODPACK_PROGRESS_EVENT, self.snapshot.clone());
        }
    }

    fn update(
        &mut self,
        stage: &str,
        message: impl Into<String>,
        current: u64,
        total: u64,
        percent: f64,
    ) {
        self.snapshot.stage = stage.to_string();
        self.snapshot.message = message.into();
        self.snapshot.current = current;
        self.snapshot.total = total;
        self.snapshot.percent = percent.clamp(0.0, 100.0);
        self.snapshot.error = None;
        self.snapshot.updated_at = now_millis();
        self.emit();
    }

    fn set_instance(&mut self, instance_id: &str, pack_title: Option<&str>) {
        self.snapshot.instance_id = Some(instance_id.to_string());
        if let Some(title) = pack_title {
            self.snapshot.pack_title = title.to_string();
        }
    }

    fn set_pack_title(&mut self, pack_title: &str) {
        if !pack_title.trim().is_empty() {
            self.snapshot.pack_title = pack_title.to_string();
        }
    }

    fn complete(&mut self, message: impl Into<String>) {
        let total = self.snapshot.total;
        self.complete_with_total(message, total);
    }

    fn complete_with_total(&mut self, message: impl Into<String>, total: u64) {
        self.snapshot.stage = "completed".to_string();
        self.snapshot.message = message.into();
        self.snapshot.current = total;
        self.snapshot.total = total;
        self.snapshot.percent = 100.0;
        self.snapshot.error = None;
        self.snapshot.updated_at = now_millis();
        self.emit();
    }

    fn fail(&mut self, error: &str) {
        self.snapshot.stage = "failed".to_string();
        self.snapshot.message = "整合包操作失败".to_string();
        self.snapshot.error = Some(error.to_string());
        self.snapshot.updated_at = now_millis();
        self.emit();
    }
}

fn inspection_from_parsed(
    parsed: &ParsedArchive,
    file_name: String,
    pack_name: String,
    version_number: String,
) -> ModpackArchiveInspection {
    let (minecraft_version, loader, loader_version) =
        index_runtime(&parsed.index).expect("validated index runtime");
    ModpackArchiveInspection {
        file_name,
        pack_name,
        version_number,
        minecraft_version,
        loader,
        loader_version,
        files: parsed.manifest_files.len(),
        total_bytes: parsed.total_bytes,
        overrides: parsed.overrides.len(),
        warnings: parsed.warnings.clone(),
    }
}

fn index_runtime(index: &MrpackIndex) -> Result<(String, String, String), String> {
    let minecraft = index
        .dependencies
        .get("minecraft")
        .map(|value| value.trim().to_string())
        .ok_or_else(|| "整合包缺少 minecraft 依赖".to_string())?;
    let minecraft = validate_version_id(&minecraft)?;
    if index.dependencies.contains_key("neoforge") {
        return Err("当前启动器尚不支持 NeoForge 整合包".to_string());
    }
    let declared = ["forge", "fabric-loader", "quilt-loader"]
        .into_iter()
        .filter(|key| index.dependencies.contains_key(*key))
        .count();
    if declared > 1 {
        return Err("整合包不能同时声明多个模组加载器".to_string());
    }
    if let Some(version) = index.dependencies.get("forge") {
        return Ok((
            minecraft,
            "forge".to_string(),
            validate_loader_version(version)?,
        ));
    }
    if let Some(version) = index.dependencies.get("fabric-loader") {
        return Ok((
            minecraft,
            "fabric".to_string(),
            validate_loader_version(version)?,
        ));
    }
    if let Some(version) = index.dependencies.get("quilt-loader") {
        return Ok((
            minecraft,
            "quilt".to_string(),
            validate_loader_version(version)?,
        ));
    }
    Ok((minecraft, "vanilla".to_string(), String::new()))
}

pub fn inspect_modpack_archive(path: &str) -> Result<ModpackArchiveInspection, String> {
    let path = Path::new(path.trim());
    if path.as_os_str().is_empty() {
        return Err("整合包路径不能为空".to_string());
    }
    if !path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mrpack"))
    {
        return Err("请选择扩展名为 .mrpack 的 Modrinth 整合包".to_string());
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("modpack.mrpack")
        .to_string();
    let parsed = parse_archive_path(path)?;
    Ok(inspection_from_parsed(
        &parsed,
        file_name,
        parsed.index.name.clone(),
        parsed.index.version_id.clone(),
    ))
}

fn extract_overrides_to_staging(
    archive_path: &Path,
    parsed: &ParsedArchive,
    staging_dir: &Path,
    cancel: &AtomicBool,
) -> Result<BTreeMap<String, ManagedFileRecord>, String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("整合包操作已取消".to_string());
    }
    let overrides_root = staging_dir.join("overrides");
    if overrides_root.exists() {
        fs::remove_dir_all(&overrides_root)
            .map_err(|error| format!("清理整合包 overrides 暂存目录失败：{error}"))?;
    }
    fs::create_dir_all(&overrides_root)
        .map_err(|error| format!("创建整合包 overrides 暂存目录失败：{error}"))?;
    if parsed.overrides.is_empty() {
        return Ok(BTreeMap::new());
    }

    let file = File::open(archive_path).map_err(|error| format!("打开整合包归档失败：{error}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("解析整合包归档失败：{error}"))?;
    archive
        .validate_header_consistency()
        .map_err(|error| format!("整合包归档头信息不一致：{error}"))?;
    let mut records = BTreeMap::new();
    let mut extracted_bytes = 0_u64;

    for item in parsed.overrides.values() {
        if cancel.load(Ordering::SeqCst) {
            return Err("整合包操作已取消".to_string());
        }
        let mut entry = archive
            .by_index(item.zip_index)
            .map_err(|error| format!("读取 overrides 条目 {} 失败：{error}", item.zip_name))?;
        let entry_name = entry
            .name()
            .map_err(|error| format!("读取 overrides 条目名称 {} 失败：{error}", item.path))?;
        if entry_name.as_ref() != item.zip_name.as_str() || entry_name.ends_with('/') {
            return Err(format!("overrides 条目索引不一致：{}", item.path));
        }
        let relative = PathBuf::from(item.path.replace('/', std::path::MAIN_SEPARATOR_STR));
        let destination = overrides_root.join(&relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("创建 overrides 目录失败：{error}"))?;
        }
        let mut output = File::create(&destination).map_err(|error| {
            format!(
                "创建 overrides 文件 {} 失败：{error}",
                destination.display()
            )
        })?;
        let mut sha1 = Sha1::new();
        let mut sha512 = Sha512::new();
        let mut size = 0_u64;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            if cancel.load(Ordering::SeqCst) {
                return Err("整合包操作已取消".to_string());
            }
            let read = entry
                .read(&mut buffer)
                .map_err(|error| format!("解压 overrides 文件 {} 失败：{error}", item.path))?;
            if read == 0 {
                break;
            }
            size = size.saturating_add(read as u64);
            if size > MAX_FILE_BYTES {
                return Err(format!("overrides 文件解压后过大：{}", item.path));
            }
            extracted_bytes = extracted_bytes.saturating_add(read as u64);
            if extracted_bytes > MAX_UNCOMPRESSED_BYTES {
                return Err("整合包 overrides 解压后总体积超过安全上限".to_string());
            }
            sha1.update(&buffer[..read]);
            sha512.update(&buffer[..read]);
            output
                .write_all(&buffer[..read])
                .map_err(|error| format!("写入 overrides 文件 {} 失败：{error}", item.path))?;
        }
        output
            .flush()
            .map_err(|error| format!("刷新 overrides 文件 {} 失败：{error}", item.path))?;
        records.insert(
            item.path.clone(),
            ManagedFileRecord {
                path: item.path.clone(),
                origin: item.layer,
                sha1: format!("{:x}", sha1.finalize()),
                sha512: format!("{:x}", sha512.finalize()),
                size,
                downloads: Vec::new(),
                env: None,
            },
        );
    }
    Ok(records)
}

fn select_mrpack_file(version: &ModpackVersion) -> Result<ModpackVersionFile, String> {
    let primary = version
        .files
        .iter()
        .find(|file| file.primary && file.filename.to_ascii_lowercase().ends_with(".mrpack"))
        .or_else(|| {
            version
                .files
                .iter()
                .find(|file| file.filename.to_ascii_lowercase().ends_with(".mrpack"))
        })
        .ok_or_else(|| "该整合包版本没有可下载的 .mrpack 文件".to_string())?;
    validate_download_url(&primary.url, true)?;
    if primary.filename.trim().is_empty()
        || primary.filename.chars().any(char::is_control)
        || primary.size == 0
        || primary.size > MAX_ARCHIVE_BYTES
    {
        return Err("整合包 .mrpack 文件大小或文件名无效".to_string());
    }
    normalize_sha1(&primary.sha1)?;
    normalize_sha512(&primary.sha512)?;
    Ok(primary.clone())
}

fn version_supports_manifest_loader(version: &ModpackVersion, loader: &str) -> bool {
    match loader {
        "fabric" | "quilt" => version
            .loaders
            .iter()
            .any(|value| matches!(value.to_ascii_lowercase().as_str(), "fabric" | "quilt")),
        "forge" => version
            .loaders
            .iter()
            .any(|value| value.eq_ignore_ascii_case("forge")),
        "vanilla" => {
            version.loaders.is_empty()
                || version.loaders.iter().any(|value| {
                    matches!(value.to_ascii_lowercase().as_str(), "vanilla" | "minecraft")
                })
        }
        _ => false,
    }
}

fn version_compatible_with_installed_loader(version: &ModpackVersion, loader: &str) -> bool {
    version_supports_manifest_loader(version, loader)
}

struct ArchiveDownload {
    path: PathBuf,
}

async fn download_version_archive(
    manager: &ModpackManager,
    version: &ModpackVersion,
    cancel: Arc<AtomicBool>,
) -> Result<ArchiveDownload, String> {
    let file = select_mrpack_file(version)?;
    let destination = manager.cache_archive_path(&file.sha1)?;
    if destination.is_file()
        && verify_file_hashes(&destination, &file.sha1, &file.sha512, file.size).is_ok()
    {
        return Ok(ArchiveDownload { path: destination });
    }
    if destination.exists() {
        let _ = fs::remove_file(&destination);
    }
    let task = FileTask {
        kind: FileKind::Library,
        label: format!("整合包 {}", file.filename),
        url: file.url.clone(),
        sha1: file.sha1.clone(),
        size: file.size,
        destination: destination.clone(),
    };
    let control = DownloadControl::new(cancel);
    match download_task(&manager.client, &task, &control).await {
        Ok(_) => {}
        Err(DownloadError::Cancelled | DownloadError::Stopped) => {
            return Err("整合包操作已取消".to_string())
        }
        Err(DownloadError::TimedOut(error)) => return Err(format!("下载整合包归档超时：{error}")),
        Err(DownloadError::Failed(error)) => return Err(format!("下载整合包归档失败：{error}")),
    }
    verify_file_hashes(&destination, &file.sha1, &file.sha512, file.size)
        .map_err(|error| format!("整合包归档校验失败：{error}"))?;
    Ok(ArchiveDownload { path: destination })
}

struct DownloadSummary {
    paths: HashMap<String, PathBuf>,
    downloaded: usize,
    reused: usize,
}

async fn download_manifest_files(
    manager: &ModpackManager,
    files: &[PreparedManifestFile],
    cancel: Arc<AtomicBool>,
    reporter: &mut ProgressReporter,
) -> Result<DownloadSummary, String> {
    if files.is_empty() {
        return Ok(DownloadSummary {
            paths: HashMap::new(),
            downloaded: 0,
            reused: 0,
        });
    }
    let control = DownloadControl::new(cancel.clone());
    let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let cache_locks: Arc<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let total = files.len() as u64;
    let mut completed = 0_u64;
    let mut downloaded = 0_usize;
    let mut reused = 0_usize;
    let mut paths = HashMap::new();
    let mut pending = stream::iter(files.iter().cloned().map(|file| {
        let client = manager.client.clone();
        let cache_path = manager.cache_file_path(&file.sha1);
        let control = control.clone();
        let failure = failure.clone();
        let cache_locks = cache_locks.clone();
        async move {
            if control.failure_kind().is_some() {
                return Ok(None);
            }
            let cache_path = match cache_path {
                Ok(path) => path,
                Err(error) => {
                    set_download_failure(&failure, &control, error.clone());
                    return Err(error);
                }
            };
            let cache_lock = {
                let mut locks = cache_locks
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                locks
                    .entry(cache_path.clone())
                    .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                    .clone()
            };
            let _cache_guard = cache_lock.lock().await;
            if let Some(stop) = control.failure_kind() {
                return match stop {
                    DownloadError::Cancelled | DownloadError::Stopped => {
                        Err("整合包操作已取消".to_string())
                    }
                    DownloadError::TimedOut(error) => Err(error),
                    DownloadError::Failed(error) => Err(error),
                };
            }
            if cache_path.is_file()
                && verify_file_hashes(&cache_path, &file.sha1, &file.sha512, file.size).is_ok()
            {
                return Ok(Some((file.path.clone(), cache_path, false)));
            }
            if cache_path.exists() {
                let _ = fs::remove_file(&cache_path);
            }
            let mut last_error = String::new();
            for url in &file.downloads {
                if let Some(stop) = control.failure_kind() {
                    return match stop {
                        DownloadError::Cancelled | DownloadError::Stopped => {
                            Err("整合包操作已取消".to_string())
                        }
                        DownloadError::TimedOut(error) => Err(error),
                        DownloadError::Failed(error) => Err(error),
                    };
                }
                let task = FileTask {
                    kind: FileKind::Library,
                    label: format!("整合包文件 {}", file.path),
                    url: url.clone(),
                    sha1: file.sha1.clone(),
                    size: file.size,
                    destination: cache_path.clone(),
                };
                match download_task(&client, &task, &control).await {
                    Ok(_) => {
                        if let Err(error) =
                            verify_file_hashes(&cache_path, &file.sha1, &file.sha512, file.size)
                        {
                            let _ = fs::remove_file(&cache_path);
                            last_error = error;
                            continue;
                        }
                        return Ok(Some((file.path.clone(), cache_path, true)));
                    }
                    Err(DownloadError::Cancelled | DownloadError::Stopped) => {
                        return Err("整合包操作已取消".to_string())
                    }
                    Err(DownloadError::TimedOut(error)) => {
                        last_error = format!("请求超时：{error}");
                    }
                    Err(DownloadError::Failed(error)) => {
                        last_error = error;
                    }
                }
            }
            let error = if last_error.is_empty() {
                format!("下载整合包文件 {} 失败", file.path)
            } else {
                format!("下载整合包文件 {} 失败：{last_error}", file.path)
            };
            set_download_failure(&failure, &control, error.clone());
            Err(error)
        }
    }))
    .buffer_unordered(DOWNLOAD_CONCURRENCY);

    while let Some(result) = pending.next().await {
        match result {
            Ok(Some((path, cache_path, was_downloaded))) => {
                if was_downloaded {
                    downloaded += 1;
                } else {
                    reused += 1;
                }
                paths.insert(path, cache_path);
            }
            Ok(None) => {}
            Err(error) => {
                if failure
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .is_none()
                {
                    set_download_failure(&failure, &control, error);
                }
            }
        }
        completed += 1;
        let percent = 15.0 + (completed as f64 / total as f64) * 65.0;
        reporter.update(
            "downloading",
            format!("正在下载并校验整合包文件 · {completed}/{total}"),
            completed,
            total,
            percent,
        );
    }

    if let Some(error) = failure
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    {
        return Err(error);
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("整合包操作已取消".to_string());
    }
    Ok(DownloadSummary {
        paths,
        downloaded,
        reused,
    })
}

fn set_download_failure(
    failure: &Arc<Mutex<Option<String>>>,
    control: &DownloadControl,
    error: String,
) {
    let mut slot = failure
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_none() {
        *slot = Some(error);
    }
    control.stopped.store(true, Ordering::SeqCst);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedModpackState {
    schema_version: u32,
    pack: InstalledModpack,
    manifest_version_id: String,
    manifest_name: String,
    #[serde(default)]
    manifest_summary: Option<String>,
    dependencies: BTreeMap<String, String>,
    managed_files: BTreeMap<String, ManagedFileRecord>,
}

impl PersistedModpackState {
    fn refreshed_pack(&self, instance: &ManagedInstance) -> InstalledModpack {
        let mut pack = self.pack.clone();
        pack.instance_id = instance.id.clone();
        pack.instance_name = instance.name.clone();
        pack.file_count = self.managed_files.len();
        pack.total_bytes = self
            .managed_files
            .values()
            .fold(0_u64, |total, file| total.saturating_add(file.size));
        pack
    }

    fn as_index(&self) -> MrpackIndex {
        MrpackIndex {
            format_version: 1,
            game: "minecraft".to_string(),
            version_id: self.manifest_version_id.clone(),
            name: self.manifest_name.clone(),
            summary: self.manifest_summary.clone(),
            files: Vec::new(),
            dependencies: self.dependencies.clone(),
        }
    }
}

fn game_root(instance: &ManagedInstance) -> PathBuf {
    PathBuf::from(&instance.instance_directory).join("game")
}

fn state_path(instance: &ManagedInstance) -> PathBuf {
    game_root(instance).join(STATE_FILE)
}

fn load_persisted_state(
    instance: &ManagedInstance,
) -> Result<Option<PersistedModpackState>, String> {
    let path = state_path(instance);
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(&path)
        .map_err(|error| format!("读取整合包状态 {} 失败：{error}", path.display()))?;
    let mut state: PersistedModpackState = serde_json::from_slice(&bytes)
        .map_err(|_| format!("整合包状态文件损坏：{}", path.display()))?;
    if state.schema_version == 0 {
        state.schema_version = STATE_SCHEMA_VERSION;
    }
    if state.schema_version != STATE_SCHEMA_VERSION {
        return Err(format!("整合包状态版本不受支持：{}", state.schema_version));
    }
    if state.pack.instance_id != instance.id {
        return Err("整合包状态中的实例 ID 与实例目录不一致".to_string());
    }
    if state.manifest_version_id.trim().is_empty()
        || state.manifest_version_id.chars().count() > 128
        || state.manifest_version_id.chars().any(char::is_control)
    {
        return Err("整合包状态中的 manifest versionId 无效".to_string());
    }
    validate_index(&state.as_index())?;
    let mut filenames = HashSet::new();
    for (key, record) in &state.managed_files {
        let normalized = validate_relative_path(&record.path, "整合包状态文件路径")?;
        if key != &record.path || normalized != record.path {
            return Err("整合包状态文件索引与路径不一致".to_string());
        }
        if !filenames.insert(record.path.to_ascii_lowercase()) {
            return Err(format!("整合包状态包含重复路径：{}", record.path));
        }
        normalize_sha1(&record.sha1)?;
        normalize_sha512(&record.sha512)?;
        if record.size > MAX_FILE_BYTES {
            return Err(format!("整合包状态文件过大：{}", record.path));
        }
        if record.origin == ManagedOrigin::Download {
            if record.downloads.is_empty() {
                return Err(format!("整合包状态下载文件缺少来源地址：{}", record.path));
            }
            for url in &record.downloads {
                validate_download_url(url, true)?;
            }
        }
        if let Some(env) = record.env.as_ref() {
            normalize_env(Some(env), &record.path)?;
        }
    }
    let paths = state
        .managed_files
        .keys()
        .map(|path| path.to_ascii_lowercase())
        .collect::<HashSet<_>>();
    validate_path_prefix_collisions(&paths)?;
    Ok(Some(state))
}

#[derive(Debug, Clone)]
pub(crate) struct PackOwnedMod {
    pub filename: String,
    pub title: String,
    pub path: PathBuf,
    pub sha1: String,
    pub sha512: String,
    pub size: u64,
}

pub(crate) fn pack_owned_mod_files(
    instance: &ManagedInstance,
) -> Result<Vec<PackOwnedMod>, String> {
    let Some(state) = load_persisted_state(instance)? else {
        return Ok(Vec::new());
    };
    let mods_dir = game_root(instance).join("mods");
    let mut owned = Vec::new();
    for record in state.managed_files.values() {
        let Some(filename) = record.path.strip_prefix("mods/") else {
            continue;
        };
        if filename.is_empty()
            || filename.contains('/')
            || !filename.to_ascii_lowercase().ends_with(".jar")
        {
            continue;
        }
        owned.push(PackOwnedMod {
            filename: filename.to_string(),
            title: format!("{} · {filename}", state.pack.title),
            path: mods_dir.join(filename),
            sha1: record.sha1.clone(),
            sha512: record.sha512.clone(),
            size: record.size,
        });
    }
    owned.sort_by(|left, right| left.filename.cmp(&right.filename));
    Ok(owned)
}

fn write_persisted_state(
    instance: &ManagedInstance,
    state: &PersistedModpackState,
) -> Result<(), String> {
    write_atomic_json(&state_path(instance), state)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawModState {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    mods: BTreeMap<String, RawInstalledMod>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawInstalledMod {
    #[serde(default)]
    project_id: String,
    #[serde(default)]
    version_id: String,
    filename: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    sha1: String,
    #[serde(default)]
    sha512: String,
    #[serde(default)]
    size: u64,
}

fn load_mod_state_for_pack(instance: &ManagedInstance) -> Result<Option<RawModState>, String> {
    let path = game_root(instance).join("mods").join(MOD_STATE_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let bytes = fs::read(&path)
        .map_err(|error| format!("读取 Modrinth 模组状态 {} 失败：{error}", path.display()))?;
    let mut state: RawModState = serde_json::from_slice(&bytes)
        .map_err(|_| format!("Modrinth 模组状态文件损坏：{}", path.display()))?;
    if state.schema_version == 0 {
        state.schema_version = 1;
    }
    if state.schema_version != 1 {
        return Err(format!(
            "Modrinth 模组状态版本不受支持：{}",
            state.schema_version
        ));
    }
    let mut names = HashSet::new();
    for installed in state.mods.values() {
        let relative = format!("mods/{}", installed.filename);
        validate_relative_path(&relative, "Modrinth 模组文件路径")?;
        if !names.insert(installed.filename.to_ascii_lowercase()) {
            return Err(format!(
                "Modrinth 模组状态包含重复文件名：{}",
                installed.filename
            ));
        }
    }
    Ok(Some(state))
}

fn mod_state_protected_paths(instance: &ManagedInstance) -> Result<HashSet<String>, String> {
    let mut paths = HashSet::new();
    let Some(state) = load_mod_state_for_pack(instance)? else {
        return Ok(paths);
    };
    for installed in state.mods.values() {
        paths.insert(format!("mods/{}", installed.filename).to_ascii_lowercase());
        paths.insert(format!("mods/{}.disabled", installed.filename).to_ascii_lowercase());
    }
    Ok(paths)
}

fn canonical_game_root(instance: &ManagedInstance) -> Result<PathBuf, String> {
    let root = game_root(instance);
    fs::create_dir_all(&root)
        .map_err(|error| format!("创建实例游戏目录 {} 失败：{error}", root.display()))?;
    root.canonicalize()
        .map_err(|error| format!("解析实例游戏目录 {} 失败：{error}", root.display()))
}

fn safe_destination(game_root_canonical: &Path, relative: &str) -> Result<PathBuf, String> {
    let relative = validate_relative_path(relative, "整合包目标路径")?;
    let components = relative.split('/').collect::<Vec<_>>();
    let mut current = game_root_canonical.to_path_buf();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        if current.exists() {
            let canonical = current
                .canonicalize()
                .map_err(|error| format!("解析目标路径 {} 失败：{error}", current.display()))?;
            if !canonical.starts_with(game_root_canonical) {
                return Err(format!("目标路径越出实例游戏目录：{relative}"));
            }
            if index + 1 < components.len() && !canonical.is_dir() {
                return Err(format!("目标路径的父级不是目录：{relative}"));
            }
        }
    }
    Ok(current)
}

#[cfg(test)]
fn copy_tree(source: &Path, destination: &Path) -> Result<(), String> {
    copy_tree_with_cancel(source, destination, None)
}

fn copy_tree_with_cancel(
    source: &Path,
    destination: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<(), String> {
    if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
        return Err("整合包操作已取消".to_string());
    }
    if !source.exists() {
        return Ok(());
    }
    let metadata = fs::symlink_metadata(source)
        .map_err(|error| format!("读取 {} 失败：{error}", source.display()))?;
    if metadata.file_type().is_symlink() {
        return Ok(());
    }
    if metadata.is_file() {
        copy_file_for_backup_with_cancel(source, destination, cancel)?;
        return Ok(());
    }
    if !metadata.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(destination)
        .map_err(|error| format!("创建备份目录 {} 失败：{error}", destination.display()))?;
    for entry in fs::read_dir(source)
        .map_err(|error| format!("读取目录 {} 失败：{error}", source.display()))?
    {
        let entry = entry.map_err(|error| format!("遍历备份目录失败：{error}"))?;
        copy_tree_with_cancel(&entry.path(), &destination.join(entry.file_name()), cancel)?;
    }
    Ok(())
}

fn is_protected_update_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower == "options.txt"
        || lower == "saves"
        || lower.starts_with("saves/")
        || lower == "logs"
        || lower.starts_with("logs/")
}

fn is_reserved_export_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let first = lower.split('/').next().unwrap_or_default();
    let mod_state_path = format!("mods/{MOD_STATE_FILE}");
    matches!(
        first,
        "saves"
            | "versions"
            | "modloaders"
            | "libraries"
            | "logs"
            | "crash-reports"
            | "backups"
            | "assets"
            | "natives"
            | "runtime"
            | "jre"
            | "java"
            | "temp"
            | "tmp"
    ) || lower == "vanilla-installations.json"
        || lower == STATE_FILE
        || lower == mod_state_path
        || lower
            .split('/')
            .any(|component| component.starts_with(".lumen-"))
}

fn percent_encode_path_segment(raw: &str) -> String {
    let mut encoded = String::new();
    for byte in raw.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn canonical_modrinth_file_url(
    project_id: &str,
    version_id: &str,
    filename: &str,
) -> Result<String, String> {
    let project_id = validate_api_id(project_id, "Modrinth 项目 ID")?;
    let version_id = validate_api_id(version_id, "Modrinth 版本 ID")?;
    let url = format!(
        "https://cdn.modrinth.com/data/{project_id}/versions/{version_id}/{}",
        percent_encode_path_segment(filename)
    );
    validate_download_url(&url, true)
}

fn unique_instance_name(
    instances: &InstanceManager,
    requested: Option<&str>,
    fallback: &str,
) -> Result<String, String> {
    if let Some(name) = requested.map(str::trim).filter(|value| !value.is_empty()) {
        return Ok(name.to_string());
    }
    let sanitized = fallback
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    let base = truncate_chars(sanitized.trim(), 44);
    let base = if base.is_empty() {
        "Modrinth 整合包".to_string()
    } else {
        base
    };
    let existing = instances
        .launcher_state()?
        .instances
        .into_iter()
        .map(|instance| instance.name.to_lowercase())
        .collect::<HashSet<_>>();
    if !existing.contains(&base.to_lowercase()) {
        return Ok(base);
    }
    for suffix in 2..=999_u32 {
        let candidate = format!("{base} ({suffix})");
        let candidate = truncate_chars(&candidate, 48);
        if !existing.contains(&candidate.to_lowercase()) {
            return Ok(candidate);
        }
    }
    Err("无法生成唯一的整合包实例名称，请手动指定实例名称".to_string())
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(Debug, Clone)]
struct ModpackInstallSource {
    project_id: Option<String>,
    version_id: Option<String>,
    slug: Option<String>,
    title: String,
    version_number: String,
    icon_url: Option<String>,
    source: String,
}

struct StagedPackContents {
    records: BTreeMap<String, ManagedFileRecord>,
    downloaded: usize,
    reused: usize,
    overrides_applied: usize,
    warnings: Vec<String>,
}

fn join_relative(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_path_buf();
    for component in relative.split('/') {
        path.push(component);
    }
    path
}

async fn copy_modpack_file_atomic(
    source: PathBuf,
    destination: PathBuf,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    match copy_file_atomic_cancellable(source, destination, cancel.clone()).await {
        Err(_) if cancel.load(Ordering::SeqCst) => Err("整合包操作已取消".to_string()),
        result => result,
    }
}

async fn discard_uncommitted_update_backup(backup_dir: PathBuf, error: String) -> String {
    match tokio::task::spawn_blocking(move || {
        if backup_dir.exists() {
            fs::remove_dir_all(&backup_dir)?;
        }
        Ok::<(), io::Error>(())
    })
    .await
    {
        Ok(Ok(())) => error,
        Ok(Err(cleanup)) => format!("{error}；清理未提交的更新备份失败：{cleanup}"),
        Err(join) => format!("{error}；清理未提交的更新备份任务异常：{join}"),
    }
}

async fn stage_pack_contents(
    manager: &ModpackManager,
    archive_path: &Path,
    parsed: &ParsedArchive,
    staging_dir: &Path,
    cancel: Arc<AtomicBool>,
    reporter: &mut ProgressReporter,
) -> Result<StagedPackContents, String> {
    let staged_game = staging_dir.join("game");
    if staged_game.exists() {
        fs::remove_dir_all(&staged_game)
            .map_err(|error| format!("清理整合包暂存目录失败：{error}"))?;
    }
    fs::create_dir_all(&staged_game).map_err(|error| format!("创建整合包暂存目录失败：{error}"))?;

    let total = parsed.manifest_files.len() as u64;
    reporter.update(
        "downloading",
        if total == 0 {
            "整合包清单没有需要下载的文件".to_string()
        } else {
            format!("正在下载并校验整合包文件 · 0/{total}")
        },
        0,
        total,
        15.0,
    );
    let summary =
        download_manifest_files(manager, &parsed.manifest_files, cancel.clone(), reporter).await?;

    let mut records = BTreeMap::new();
    for file in &parsed.manifest_files {
        if cancel.load(Ordering::SeqCst) {
            return Err("整合包操作已取消".to_string());
        }
        let cached = summary
            .paths
            .get(&file.path)
            .ok_or_else(|| format!("缺少已下载的整合包文件：{}", file.path))?;
        verify_file_hashes(cached, &file.sha1, &file.sha512, file.size)?;
        let destination = join_relative(&staged_game, &file.path);
        copy_modpack_file_atomic(cached.clone(), destination, &cancel).await?;
        records.insert(file.path.clone(), file.to_record());
    }

    reporter.update(
        "overrides",
        format!("正在解压并应用 overrides · {} 项", parsed.overrides.len()),
        parsed.manifest_files.len() as u64,
        parsed.manifest_files.len() as u64,
        82.0,
    );
    let override_archive = archive_path.to_path_buf();
    let override_parsed = parsed.clone();
    let override_staging = staging_dir.to_path_buf();
    let override_cancel = cancel.clone();
    let override_records = tokio::task::spawn_blocking(move || {
        extract_overrides_to_staging(
            &override_archive,
            &override_parsed,
            &override_staging,
            override_cancel.as_ref(),
        )
    })
    .await
    .map_err(|error| format!("解压整合包 overrides 任务异常：{error}"))??;
    let overrides_root = staging_dir.join("overrides");
    for (path, record) in override_records {
        if cancel.load(Ordering::SeqCst) {
            return Err("整合包操作已取消".to_string());
        }
        let source = join_relative(&overrides_root, &path);
        verify_file_hashes(&source, &record.sha1, &record.sha512, record.size)?;
        let destination = join_relative(&staged_game, &path);
        copy_modpack_file_atomic(source, destination, &cancel).await?;
        records.insert(path, record);
    }

    Ok(StagedPackContents {
        records,
        downloaded: summary.downloaded,
        reused: summary.reused,
        overrides_applied: parsed.overrides.len(),
        warnings: parsed.warnings.clone(),
    })
}

#[allow(clippy::too_many_arguments)]
async fn bootstrap_instance(
    app: &AppHandle,
    instances: &InstanceManager,
    vanilla: &VanillaManager,
    loaders: &FabricManager,
    forge: &ForgeManager,
    java: &JavaManager,
    instance_id: &str,
    minecraft_version: &str,
    loader: &str,
    loader_version: &str,
    cancel: &Arc<AtomicBool>,
    reporter: &mut ProgressReporter,
) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("整合包操作已取消".to_string());
    }
    reporter.update(
        "vanilla",
        format!("正在安装 Minecraft {minecraft_version} 基础文件…"),
        0,
        1,
        85.0,
    );
    vanilla
        .install(app, instances, instance_id, minecraft_version)
        .await?;
    if cancel.load(Ordering::SeqCst) {
        return Err("整合包操作已取消".to_string());
    }
    if loader != "vanilla" {
        reporter.update(
            "loader",
            format!("正在安装 {loader} Loader {loader_version}…"),
            0,
            1,
            92.0,
        );
        if loader == "forge" {
            forge
                .install_with_cancel(
                    app,
                    instances,
                    vanilla,
                    java,
                    instance_id,
                    Some(loader_version),
                    cancel.clone(),
                )
                .await?;
        } else {
            loaders
                .install(app, instances, vanilla, instance_id, Some(loader_version))
                .await?;
        }
    }
    if cancel.load(Ordering::SeqCst) {
        return Err("整合包操作已取消".to_string());
    }
    let instance = instances.resolve_instance(instance_id)?;
    if instance.minecraft_version != minecraft_version || instance.mod_loader != loader {
        return Err("实例运行环境与整合包要求不一致".to_string());
    }
    if loader != "vanilla" && instance.mod_loader_version != loader_version {
        return Err(format!(
            "实例 Loader 版本与整合包要求不一致：期望 {loader_version}，实际 {}",
            instance.mod_loader_version
        ));
    }
    Ok(())
}

async fn commit_staged_tree(
    staging_game: &Path,
    game_root_canonical: &Path,
    records: &BTreeMap<String, ManagedFileRecord>,
    cancel: &Arc<AtomicBool>,
) -> Result<(), String> {
    for (path, record) in records {
        if cancel.load(Ordering::SeqCst) {
            return Err("整合包操作已取消".to_string());
        }
        let source = join_relative(staging_game, path);
        verify_file_hashes(&source, &record.sha1, &record.sha512, record.size)?;
        let destination = safe_destination(game_root_canonical, path)?;
        if destination.is_dir() {
            return Err(format!("整合包文件目标位置是目录：{path}"));
        }
        copy_modpack_file_atomic(source, destination, cancel).await?;
    }
    Ok(())
}

fn rollback_created_instance(
    instances: &InstanceManager,
    instance_id: &str,
    previous_selected: Option<&str>,
) -> Result<(), String> {
    let delete_result = instances.delete_instance(instance_id.to_string());
    if let Some(previous) = previous_selected {
        if previous != instance_id {
            let still_exists = instances
                .launcher_state()
                .map(|state| state.instances.iter().any(|item| item.id == previous))
                .unwrap_or(false);
            if still_exists {
                let _ = instances.select_instance(previous.to_string());
            }
        }
    }
    delete_result.map(|_| ())
}

#[allow(clippy::too_many_arguments)]
async fn install_parsed_pack(
    app: &AppHandle,
    instances: &InstanceManager,
    vanilla: &VanillaManager,
    loaders: &FabricManager,
    forge: &ForgeManager,
    java: &JavaManager,
    manager: &ModpackManager,
    reporter: &mut ProgressReporter,
    cancel: Arc<AtomicBool>,
    archive_path: &Path,
    parsed: &ParsedArchive,
    source: ModpackInstallSource,
    requested_instance_name: Option<&str>,
    staging_dir: &Path,
) -> Result<ModpackInstallResult, String> {
    let pack_title = if source.title.trim().is_empty() {
        parsed.index.name.clone()
    } else {
        source.title.trim().to_string()
    };
    reporter.set_pack_title(&pack_title);
    let staged = stage_pack_contents(
        manager,
        archive_path,
        parsed,
        staging_dir,
        cancel.clone(),
        reporter,
    )
    .await?;
    if cancel.load(Ordering::SeqCst) {
        return Err("整合包操作已取消".to_string());
    }

    let (minecraft_version, loader, loader_version) = index_runtime(&parsed.index)?;
    let instance_name = unique_instance_name(instances, requested_instance_name, &pack_title)?;
    let previous_selected = instances.launcher_state()?.selected_instance_id;
    reporter.update(
        "instance",
        format!("正在创建实例「{instance_name}」…"),
        0,
        1,
        84.0,
    );
    let created = instances.create_instance(InstanceInput {
        name: instance_name,
        minecraft_version: minecraft_version.clone(),
        memory_mb: AUTOMATIC_MEMORY_MB,
        java_path: String::new(),
        mod_loader: loader.clone(),
        mod_loader_version: loader_version.clone(),
    })?;
    let instance_id = created
        .selected_instance_id
        .clone()
        .ok_or_else(|| "创建整合包实例后未选中新实例".to_string())?;

    let install_result: Result<ModpackInstallResult, String> = async {
        let instance = instances.resolve_instance(&instance_id)?;
        reporter.set_instance(&instance_id, Some(&pack_title));
        bootstrap_instance(
            app,
            instances,
            vanilla,
            loaders,
            forge,
            java,
            &instance_id,
            &minecraft_version,
            &loader,
            &loader_version,
            &cancel,
            reporter,
        )
        .await?;

        reporter.update(
            "committing",
            "正在写入整合包文件并保存安装状态…",
            0,
            staged.records.len() as u64,
            96.0,
        );
        let canonical_root = canonical_game_root(&instance)?;
        commit_staged_tree(
            &staging_dir.join("game"),
            &canonical_root,
            &staged.records,
            &cancel,
        )
        .await?;

        let now = now_millis();
        let total_bytes = staged
            .records
            .values()
            .fold(0_u64, |total, record| total.saturating_add(record.size));
        let pack = InstalledModpack {
            instance_id: instance.id.clone(),
            instance_name: instance.name.clone(),
            project_id: source.project_id,
            version_id: source.version_id,
            slug: source.slug,
            title: pack_title.clone(),
            version_number: if source.version_number.trim().is_empty() {
                parsed.index.version_id.clone()
            } else {
                source.version_number
            },
            minecraft_version: minecraft_version.clone(),
            loader: loader.clone(),
            loader_version: loader_version.clone(),
            icon_url: source.icon_url,
            source: source.source,
            installed_at: now,
            updated_at: now,
            file_count: staged.records.len(),
            total_bytes,
        };
        let state = PersistedModpackState {
            schema_version: STATE_SCHEMA_VERSION,
            pack: pack.clone(),
            manifest_version_id: parsed.index.version_id.clone(),
            manifest_name: parsed.index.name.clone(),
            manifest_summary: parsed.index.summary.clone(),
            dependencies: parsed.index.dependencies.clone(),
            managed_files: staged.records.clone(),
        };
        write_persisted_state(&instance, &state)?;
        Ok(ModpackInstallResult {
            instance_id: instance.id.clone(),
            instance_name: instance.name.clone(),
            pack,
            files_downloaded: staged.downloaded,
            files_reused: staged.reused,
            overrides_applied: staged.overrides_applied,
            warnings: staged.warnings.clone(),
        })
    }
    .await;

    match install_result {
        Ok(result) => Ok(result),
        Err(error) => {
            let rollback_error =
                rollback_created_instance(instances, &instance_id, previous_selected.as_deref())
                    .err();
            match rollback_error {
                Some(rollback_error) => Err(format!("{error}；回滚新实例失败：{rollback_error}")),
                None => Err(error),
            }
        }
    }
}

impl ModpackManager {
    pub async fn inspect_modrinth_modpack_version(
        &self,
        version_id: &str,
    ) -> Result<ModpackArchiveInspection, String> {
        let _operation_lock = self.operation_lock.lock().await;
        let operation = self.begin_operation()?;
        let result: Result<ModpackArchiveInspection, String> = async {
            let version = self.get_modpack_version(version_id).await?;
            if !version.loaders.is_empty()
                && version
                    .loaders
                    .iter()
                    .all(|loader| loader.eq_ignore_ascii_case("neoforge"))
            {
                return Err("当前启动器尚不支持 NeoForge 整合包".to_string());
            }
            let selected = select_mrpack_file(&version)?;
            let archive =
                download_version_archive(self, &version, operation.cancel.clone()).await?;
            let parsed = parse_archive_path_async(&archive.path, operation.cancel.clone()).await?;
            let (minecraft_version, loader, _) = index_runtime(&parsed.index)?;
            let mut inspection = inspection_from_parsed(
                &parsed,
                selected.filename,
                parsed.index.name.clone(),
                if version.version_number.trim().is_empty() {
                    parsed.index.version_id.clone()
                } else {
                    version.version_number.clone()
                },
            );
            if !version.game_versions.is_empty()
                && !version
                    .game_versions
                    .iter()
                    .any(|value| value == &minecraft_version)
            {
                inspection.warnings.push(format!(
                    "Modrinth 版本元数据未声明 Minecraft {minecraft_version}，以整合包清单为准"
                ));
            }
            if !version_compatible_with_installed_loader(&version, &loader) {
                inspection.warnings.push(format!(
                    "Modrinth 版本元数据未声明 {loader} 加载器，以整合包清单为准"
                ));
            }
            Ok(inspection)
        }
        .await;
        self.finish_operation(&operation.job_id);
        result
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn install_modrinth_modpack(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        loaders: &FabricManager,
        forge: &ForgeManager,
        java: &JavaManager,
        project_id: &str,
        version_id: &str,
        instance_name: Option<&str>,
    ) -> Result<ModpackInstallResult, String> {
        let _operation_lock = self.operation_lock.lock().await;
        let operation = self.begin_operation()?;
        let mut reporter =
            ProgressReporter::new(Some(app), &operation.job_id, "install", "Modrinth 整合包");
        let staging_dir = self.staging_root(&operation.job_id);
        let outcome: Result<ModpackInstallResult, String> = async {
            reporter.update("metadata", "正在读取 Modrinth 整合包信息…", 0, 1, 2.0);
            let project = self.modpack_project(project_id).await?;
            let version = self.get_modpack_version(version_id).await?;
            if version.project_id != project.id {
                return Err("所选 Modrinth 版本不属于该整合包项目".to_string());
            }
            reporter.set_pack_title(&project.title);
            reporter.update(
                "archive",
                format!("正在下载并校验 {}…", version.name),
                0,
                1,
                6.0,
            );
            let archive =
                download_version_archive(self, &version, operation.cancel.clone()).await?;
            if operation.cancel.load(Ordering::SeqCst) {
                return Err("整合包操作已取消".to_string());
            }
            reporter.update("parsing", "正在校验整合包清单与文件路径…", 0, 1, 11.0);
            let parsed = parse_archive_path_async(&archive.path, operation.cancel.clone()).await?;
            let (minecraft_version, loader, _) = index_runtime(&parsed.index)?;
            if !version.game_versions.is_empty()
                && !version
                    .game_versions
                    .iter()
                    .any(|value| value == &minecraft_version)
            {
                return Err(format!(
                    "该版本声明的 Minecraft 版本与整合包清单不一致（清单要求 {minecraft_version}）"
                ));
            }
            if !version_compatible_with_installed_loader(&version, &loader) {
                return Err(format!(
                    "该版本声明的加载器与整合包清单不一致（清单要求 {loader}）"
                ));
            }
            let source = ModpackInstallSource {
                project_id: Some(project.id),
                version_id: Some(version.id.clone()),
                slug: Some(project.slug),
                title: project.title,
                version_number: if version.version_number.trim().is_empty() {
                    parsed.index.version_id.clone()
                } else {
                    version.version_number
                },
                icon_url: project.icon_url,
                source: "modrinth".to_string(),
            };
            install_parsed_pack(
                app,
                instances,
                vanilla,
                loaders,
                forge,
                java,
                self,
                &mut reporter,
                operation.cancel.clone(),
                &archive.path,
                &parsed,
                source,
                instance_name,
                &staging_dir,
            )
            .await
        }
        .await;
        let _ = fs::remove_dir_all(&staging_dir);
        match outcome {
            Ok(result) => {
                reporter.complete(format!("整合包「{}」安装完成", result.pack.title));
                self.finish_operation(&operation.job_id);
                Ok(result)
            }
            Err(error) => {
                reporter.fail(&error);
                self.finish_operation(&operation.job_id);
                Err(error)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn import_modpack_archive(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        loaders: &FabricManager,
        forge: &ForgeManager,
        java: &JavaManager,
        path: &str,
        instance_name: Option<&str>,
    ) -> Result<ModpackInstallResult, String> {
        let _operation_lock = self.operation_lock.lock().await;
        let operation = self.begin_operation()?;
        let mut reporter =
            ProgressReporter::new(Some(app), &operation.job_id, "import", "本地整合包");
        let staging_dir = self.staging_root(&operation.job_id);
        let outcome: Result<ModpackInstallResult, String> = async {
            let trimmed = path.trim();
            let archive_path = Path::new(trimmed);
            if trimmed.is_empty() {
                return Err("整合包路径不能为空".to_string());
            }
            if !archive_path
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("mrpack"))
            {
                return Err("请选择扩展名为 .mrpack 的 Modrinth 整合包".to_string());
            }
            reporter.update(
                "parsing",
                "正在检查本地 .mrpack 清单与路径安全性…",
                0,
                1,
                5.0,
            );
            let parsed = parse_archive_path_async(archive_path, operation.cancel.clone()).await?;
            reporter.set_pack_title(&parsed.index.name);
            let source = ModpackInstallSource {
                project_id: None,
                version_id: None,
                slug: None,
                title: parsed.index.name.clone(),
                version_number: parsed.index.version_id.clone(),
                icon_url: None,
                source: "local".to_string(),
            };
            install_parsed_pack(
                app,
                instances,
                vanilla,
                loaders,
                forge,
                java,
                self,
                &mut reporter,
                operation.cancel.clone(),
                archive_path,
                &parsed,
                source,
                instance_name,
                &staging_dir,
            )
            .await
        }
        .await;
        let _ = fs::remove_dir_all(&staging_dir);
        match outcome {
            Ok(result) => {
                reporter.complete(format!("整合包「{}」导入完成", result.pack.title));
                self.finish_operation(&operation.job_id);
                Ok(result)
            }
            Err(error) => {
                reporter.fail(&error);
                self.finish_operation(&operation.job_id);
                Err(error)
            }
        }
    }

    pub fn list_installed_modpacks(
        &self,
        instances: &InstanceManager,
    ) -> Result<Vec<InstalledModpack>, String> {
        let mut packs = Vec::new();
        for instance in instances.launcher_state()?.instances {
            if let Some(state) = load_persisted_state(&instance)? {
                packs.push(state.refreshed_pack(&instance));
            }
        }
        packs.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left.title.cmp(&right.title))
        });
        Ok(packs)
    }

    pub fn get_instance_modpack(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
    ) -> Result<Option<InstalledModpack>, String> {
        let instance = instances.resolve_instance(instance_id)?;
        Ok(load_persisted_state(&instance)?.map(|state| state.refreshed_pack(&instance)))
    }

    pub async fn check_modpack_updates(
        &self,
        instances: &InstanceManager,
    ) -> Result<Vec<ModpackUpdateInfo>, String> {
        let mut updates = Vec::new();
        for instance in instances.launcher_state()?.instances {
            let Some(state) = load_persisted_state(&instance)? else {
                continue;
            };
            let Some(project_id) = state.pack.project_id.clone() else {
                continue;
            };
            let base = ModpackUpdateInfo {
                instance_id: instance.id.clone(),
                instance_name: instance.name.clone(),
                project_id: Some(project_id.clone()),
                current_version_id: state.pack.version_id.clone(),
                current_version_number: state.pack.version_number.clone(),
                latest_version_id: None,
                latest_version_number: None,
                latest_version_type: None,
                update_available: false,
                game_versions: Vec::new(),
                loaders: Vec::new(),
                date_published: None,
                error: None,
            };
            match self.modpack_versions(&project_id).await {
                Ok(versions) => {
                    let latest = versions.into_iter().find(|version| {
                        let game_matches = version.game_versions.is_empty()
                            || version
                                .game_versions
                                .iter()
                                .any(|value| value == &instance.minecraft_version);
                        game_matches
                            && version_compatible_with_installed_loader(version, &state.pack.loader)
                    });
                    if let Some(latest) = latest {
                        updates.push(ModpackUpdateInfo {
                            latest_version_id: Some(latest.id.clone()),
                            latest_version_number: Some(
                                if latest.version_number.trim().is_empty() {
                                    latest.name.clone()
                                } else {
                                    latest.version_number.clone()
                                },
                            ),
                            latest_version_type: Some(latest.version_type.clone()),
                            update_available: state.pack.version_id.as_deref()
                                != Some(latest.id.as_str()),
                            game_versions: latest.game_versions,
                            loaders: latest.loaders,
                            date_published: Some(latest.date_published),
                            ..base
                        });
                    } else {
                        updates.push(base);
                    }
                }
                Err(error) => {
                    updates.push(ModpackUpdateInfo {
                        error: Some(error),
                        ..base
                    });
                }
            }
        }
        Ok(updates)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiskFileState {
    Missing,
    Unmodified,
    Modified,
}

#[derive(Debug, Clone)]
enum UpdateActionKind {
    Apply { source: PathBuf },
    Remove,
    Preserve,
}

#[derive(Debug, Clone)]
struct UpdateAction {
    path: String,
    kind: UpdateActionKind,
    backup: bool,
}

#[derive(Debug, Clone)]
struct UpdatePlan {
    actions: Vec<UpdateAction>,
    final_records: BTreeMap<String, ManagedFileRecord>,
    added: usize,
    updated: usize,
    removed: usize,
    preserved: usize,
    warnings: Vec<String>,
}

#[derive(Debug)]
struct AppliedFileChange {
    destination: PathBuf,
    backup: Option<PathBuf>,
    original_existed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct UpdateJournalTarget {
    manifest_version_id: String,
    pack_version_id: String,
    pack_version_number: String,
    pack_updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct UpdateJournalChange {
    path: String,
    original_existed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct UpdateJournal {
    schema_version: u32,
    instance_id: String,
    target: UpdateJournalTarget,
    changes: Vec<UpdateJournalChange>,
}

fn records_match(left: &ManagedFileRecord, right: &ManagedFileRecord) -> bool {
    left.size == right.size
        && left.sha1.eq_ignore_ascii_case(&right.sha1)
        && left.sha512.eq_ignore_ascii_case(&right.sha512)
}

fn disk_file_state(path: &Path, expected: &ManagedFileRecord) -> Result<DiskFileState, String> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(DiskFileState::Missing),
        Err(error) => return Err(format!("读取文件状态 {} 失败：{error}", path.display())),
    };
    if !metadata.file_type().is_file() {
        return Ok(DiskFileState::Modified);
    }
    let (sha1, sha512, size) = file_hashes(path)?;
    if size == expected.size
        && sha1.eq_ignore_ascii_case(&expected.sha1)
        && sha512.eq_ignore_ascii_case(&expected.sha512)
    {
        Ok(DiskFileState::Unmodified)
    } else {
        Ok(DiskFileState::Modified)
    }
}

fn build_update_plan(
    game_root_canonical: &Path,
    staged_game: &Path,
    old_records: &BTreeMap<String, ManagedFileRecord>,
    target_records: &BTreeMap<String, ManagedFileRecord>,
    mod_manager_protected_paths: &HashSet<String>,
) -> Result<UpdatePlan, String> {
    let old_by_lower = old_records
        .iter()
        .map(|(path, record)| (path.to_ascii_lowercase(), record))
        .collect::<HashMap<_, _>>();
    let target_by_lower = target_records
        .iter()
        .map(|(path, record)| (path.to_ascii_lowercase(), record))
        .collect::<HashMap<_, _>>();
    let mut plan = UpdatePlan {
        actions: Vec::new(),
        final_records: BTreeMap::new(),
        added: 0,
        updated: 0,
        removed: 0,
        preserved: 0,
        warnings: Vec::new(),
    };

    for (path, target) in target_records {
        let destination = safe_destination(game_root_canonical, path)?;
        let lower = path.to_ascii_lowercase();
        let source = join_relative(staged_game, path);
        let protected = is_protected_update_path(path);
        if mod_manager_protected_paths.contains(&lower) {
            plan.actions.push(UpdateAction {
                path: path.clone(),
                kind: UpdateActionKind::Preserve,
                backup: true,
            });
            plan.preserved += 1;
            plan.warnings.push(format!(
                "路径由 Modrinth 模组管理跟踪，更新已保留原状：{path}"
            ));
            if let Some(old) = old_by_lower.get(&lower).copied() {
                plan.final_records.insert(old.path.clone(), old.clone());
            }
            continue;
        }
        match old_by_lower.get(&lower).copied() {
            Some(old) => match disk_file_state(&destination, old)? {
                DiskFileState::Missing => {
                    plan.actions.push(UpdateAction {
                        path: path.clone(),
                        kind: UpdateActionKind::Apply { source },
                        backup: false,
                    });
                    plan.updated += 1;
                    plan.final_records.insert(path.clone(), target.clone());
                }
                DiskFileState::Modified => {
                    plan.actions.push(UpdateAction {
                        path: path.clone(),
                        kind: UpdateActionKind::Preserve,
                        backup: true,
                    });
                    plan.preserved += 1;
                    plan.warnings
                        .push(format!("已保留用户修改的文件，未覆盖更新：{path}"));
                    plan.final_records.insert(old.path.clone(), old.clone());
                }
                DiskFileState::Unmodified => {
                    if records_match(old, target) {
                        plan.final_records.insert(path.clone(), target.clone());
                    } else if protected {
                        plan.actions.push(UpdateAction {
                            path: path.clone(),
                            kind: UpdateActionKind::Preserve,
                            backup: true,
                        });
                        plan.preserved += 1;
                        plan.warnings
                            .push(format!("已保护用户配置文件，未覆盖更新：{path}"));
                        plan.final_records.insert(old.path.clone(), old.clone());
                    } else {
                        plan.actions.push(UpdateAction {
                            path: path.clone(),
                            kind: UpdateActionKind::Apply { source },
                            backup: true,
                        });
                        plan.updated += 1;
                        plan.final_records.insert(path.clone(), target.clone());
                    }
                }
            },
            None => match disk_file_state(&destination, target)? {
                DiskFileState::Missing => {
                    if protected {
                        plan.actions.push(UpdateAction {
                            path: path.clone(),
                            kind: UpdateActionKind::Preserve,
                            backup: false,
                        });
                        plan.preserved += 1;
                        plan.warnings
                            .push(format!("已保护用户目录，未创建更新文件：{path}"));
                    } else {
                        plan.actions.push(UpdateAction {
                            path: path.clone(),
                            kind: UpdateActionKind::Apply { source },
                            backup: false,
                        });
                        plan.added += 1;
                        plan.final_records.insert(path.clone(), target.clone());
                    }
                }
                DiskFileState::Unmodified if !protected => {
                    plan.added += 1;
                    plan.final_records.insert(path.clone(), target.clone());
                }
                DiskFileState::Unmodified | DiskFileState::Modified => {
                    plan.actions.push(UpdateAction {
                        path: path.clone(),
                        kind: UpdateActionKind::Preserve,
                        backup: true,
                    });
                    plan.preserved += 1;
                    plan.warnings.push(if protected {
                        format!("已保护用户配置文件，未覆盖更新：{path}")
                    } else {
                        format!("已保留与更新冲突的自定义文件：{path}")
                    });
                }
            },
        }
    }

    for (lower, old) in &old_by_lower {
        if target_by_lower.contains_key(lower) {
            continue;
        }
        if mod_manager_protected_paths.contains(lower) {
            plan.actions.push(UpdateAction {
                path: old.path.clone(),
                kind: UpdateActionKind::Preserve,
                backup: true,
            });
            plan.preserved += 1;
            plan.final_records.insert(old.path.clone(), (*old).clone());
            plan.warnings.push(format!(
                "路径由 Modrinth 模组管理跟踪，未移除旧版本文件：{}",
                old.path
            ));
            continue;
        }
        let destination = safe_destination(game_root_canonical, &old.path)?;
        match disk_file_state(&destination, old)? {
            DiskFileState::Missing => {
                plan.removed += 1;
            }
            DiskFileState::Unmodified if !is_protected_update_path(&old.path) => {
                plan.actions.push(UpdateAction {
                    path: old.path.clone(),
                    kind: UpdateActionKind::Remove,
                    backup: true,
                });
                plan.removed += 1;
            }
            DiskFileState::Unmodified | DiskFileState::Modified => {
                plan.actions.push(UpdateAction {
                    path: old.path.clone(),
                    kind: UpdateActionKind::Preserve,
                    backup: true,
                });
                plan.preserved += 1;
                plan.final_records.insert(old.path.clone(), (*old).clone());
                plan.warnings.push(if is_protected_update_path(&old.path) {
                    format!("已保护用户配置文件，未移除旧版本文件：{}", old.path)
                } else {
                    format!("已保留用户修改的旧版本文件：{}", old.path)
                });
            }
        }
    }

    Ok(plan)
}

fn create_update_backup_dir(instance: &ManagedInstance) -> Result<PathBuf, String> {
    let backups_root = PathBuf::from(&instance.instance_directory).join("backups");
    fs::create_dir_all(&backups_root).map_err(|error| format!("创建更新备份目录失败：{error}"))?;
    let stamp = now_millis();
    for attempt in 0..1000_u32 {
        let name = if attempt == 0 {
            format!("modpack-{stamp}")
        } else {
            format!("modpack-{stamp}-{}", attempt + 1)
        };
        let candidate = backups_root.join(name);
        if !candidate.exists() {
            fs::create_dir_all(&candidate)
                .map_err(|error| format!("创建更新备份目录失败：{error}"))?;
            return Ok(candidate);
        }
    }
    Err("无法生成唯一的更新备份目录".to_string())
}

fn copy_file_for_backup(source: &Path, destination: &Path) -> Result<(), String> {
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| format!("创建备份目录失败：{error}"))?;
    }
    fs::copy(source, destination).map(|_| ()).map_err(|error| {
        format!(
            "备份文件 {} 到 {} 失败：{error}",
            source.display(),
            destination.display()
        )
    })
}

fn copy_file_for_backup_with_cancel(
    source: &Path,
    destination: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<(), String> {
    let Some(cancel) = cancel else {
        return copy_file_for_backup(source, destination);
    };
    copy_file_atomic_cancellable_sync(source, destination, cancel).map_err(|error| {
        if cancel.load(Ordering::SeqCst) {
            "整合包操作已取消".to_string()
        } else {
            format!(
                "备份文件 {} 到 {} 失败：{error}",
                source.display(),
                destination.display()
            )
        }
    })
}

fn prepare_update_backup(
    instance: &ManagedInstance,
    old_state: &PersistedModpackState,
    plan: &UpdatePlan,
    backup_dir: &Path,
    game_root_canonical: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<(), String> {
    let game_root = PathBuf::from(&instance.instance_directory).join("game");
    copy_tree_with_cancel(&game_root.join("saves"), &backup_dir.join("saves"), cancel)?;
    let options = game_root.join("options.txt");
    if options.is_file() {
        copy_file_for_backup_with_cancel(&options, &backup_dir.join("options.txt"), cancel)?;
    }
    let state_file = state_path(instance);
    if !state_file.is_file() {
        return Err(format!("无法备份整合包状态文件：{}", state_file.display()));
    }
    copy_file_for_backup_with_cancel(&state_file, &backup_dir.join("state.json"), cancel)?;
    let instance_config = PathBuf::from(&instance.instance_directory).join("instance.json");
    if !instance_config.is_file() {
        return Err(format!("无法备份实例配置：{}", instance_config.display()));
    }
    copy_file_for_backup_with_cancel(&instance_config, &backup_dir.join("instance.json"), cancel)?;
    if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
        return Err("整合包操作已取消".to_string());
    }
    write_atomic_json(
        &backup_dir.join("backup.json"),
        &json!({
            "createdAt": now_millis(),
            "instanceId": instance.id,
            "packTitle": old_state.pack.title,
            "fromVersion": old_state.pack.version_number
        }),
    )?;

    let mut backed_up = HashSet::new();
    for action in &plan.actions {
        if !action.backup {
            continue;
        }
        let lower = action.path.to_ascii_lowercase();
        if !backed_up.insert(lower) {
            continue;
        }
        let source = safe_destination(game_root_canonical, &action.path)?;
        let metadata = match fs::symlink_metadata(&source) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("读取待备份文件 {} 失败：{error}", source.display())),
        };
        if !metadata.file_type().is_file() {
            continue;
        }
        let destination = join_relative(&backup_dir.join("files"), &action.path);
        copy_file_for_backup_with_cancel(&source, &destination, cancel)?;
    }
    Ok(())
}

fn update_journal_path(backup_dir: &Path) -> PathBuf {
    backup_dir.join(UPDATE_JOURNAL_FILE)
}

fn validate_update_journal_text(value: &str, label: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.chars().count() > 128 || value.chars().any(char::is_control)
    {
        return Err(format!("{label}无效"));
    }
    Ok(())
}

fn validate_update_journal(journal: &UpdateJournal, instance_id: &str) -> Result<(), String> {
    if journal.schema_version != UPDATE_JOURNAL_SCHEMA_VERSION {
        return Err(format!(
            "更新恢复日志版本不受支持：{}",
            journal.schema_version
        ));
    }
    if journal.instance_id != instance_id {
        return Err("更新恢复日志所属实例与当前目录不一致".to_string());
    }
    validate_update_journal_text(
        &journal.target.manifest_version_id,
        "更新恢复日志的 manifest versionId ",
    )?;
    validate_update_journal_text(
        &journal.target.pack_version_id,
        "更新恢复日志的目标版本 ID ",
    )?;
    validate_update_journal_text(
        &journal.target.pack_version_number,
        "更新恢复日志的目标版本号 ",
    )?;
    if journal.target.pack_updated_at == 0 {
        return Err("更新恢复日志缺少目标更新时间".to_string());
    }
    let mut seen = HashSet::new();
    for change in &journal.changes {
        validate_relative_path(&change.path, "更新恢复日志路径")?;
        if !seen.insert(change.path.to_ascii_lowercase()) {
            return Err(format!("更新恢复日志包含重复路径：{}", change.path));
        }
    }
    Ok(())
}

fn validate_recovery_backup_file(
    backup_dir: &Path,
    backup_path: &Path,
    label: &str,
) -> Result<PathBuf, String> {
    let metadata = fs::symlink_metadata(backup_path)
        .map_err(|error| format!("读取{label} {} 失败：{error}", backup_path.display()))?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(format!("{label}不是普通文件：{}", backup_path.display()));
    }
    let backup_root = backup_dir
        .canonicalize()
        .map_err(|error| format!("解析更新备份目录 {} 失败：{error}", backup_dir.display()))?;
    let canonical = backup_path
        .canonicalize()
        .map_err(|error| format!("解析{label} {} 失败：{error}", backup_path.display()))?;
    if !canonical.starts_with(&backup_root) {
        return Err(format!(
            "{label}越出更新备份目录：{}",
            backup_path.display()
        ));
    }
    Ok(canonical)
}

fn write_update_journal(
    instance: &ManagedInstance,
    plan: &UpdatePlan,
    backup_dir: &Path,
    game_root_canonical: &Path,
    target: UpdateJournalTarget,
) -> Result<PathBuf, String> {
    let mut changes = Vec::new();
    let mut seen = HashSet::new();
    for action in &plan.actions {
        if matches!(&action.kind, UpdateActionKind::Preserve) {
            continue;
        }
        let destination = safe_destination(game_root_canonical, &action.path)?;
        if !seen.insert(action.path.to_ascii_lowercase()) {
            return Err(format!("更新计划包含重复变更路径：{}", action.path));
        }
        let original_existed = match fs::symlink_metadata(&destination) {
            Ok(metadata) if metadata.file_type().is_file() => true,
            Ok(_) => {
                return Err(format!("待更新路径不是普通文件：{}", destination.display()));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => {
                return Err(format!(
                    "读取待更新路径 {} 失败：{error}",
                    destination.display()
                ));
            }
        };
        if original_existed {
            if !action.backup {
                return Err(format!(
                    "缺少待覆盖文件的更新备份：{}",
                    destination.display()
                ));
            }
            let backup_file = join_relative(&backup_dir.join("files"), &action.path);
            validate_recovery_backup_file(backup_dir, &backup_file, "更新备份文件")?;
        }
        changes.push(UpdateJournalChange {
            path: action.path.clone(),
            original_existed,
        });
    }
    let journal = UpdateJournal {
        schema_version: UPDATE_JOURNAL_SCHEMA_VERSION,
        instance_id: instance.id.clone(),
        target,
        changes,
    };
    validate_update_journal(&journal, &instance.id)?;
    let path = update_journal_path(backup_dir);
    write_atomic_json(&path, &journal)?;
    Ok(path)
}

fn prepare_update_backup_and_journal(
    instance: &ManagedInstance,
    old_state: &PersistedModpackState,
    plan: &UpdatePlan,
    backup_dir: &Path,
    game_root_canonical: &Path,
    target: UpdateJournalTarget,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    prepare_update_backup(
        instance,
        old_state,
        plan,
        backup_dir,
        game_root_canonical,
        Some(cancel),
    )?;
    if cancel.load(Ordering::SeqCst) {
        return Err("整合包操作已取消".to_string());
    }
    write_update_journal(instance, plan, backup_dir, game_root_canonical, target)
}

fn read_update_journal(path: &Path) -> Result<UpdateJournal, String> {
    let bytes = fs::read(path)
        .map_err(|error| format!("读取更新恢复日志 {} 失败：{error}", path.display()))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("更新恢复日志损坏，已保留 {}：{error}", path.display()))
}

fn update_backup_dirs(instance: &ManagedInstance) -> Result<Vec<PathBuf>, String> {
    let backups_root = PathBuf::from(&instance.instance_directory).join("backups");
    let entries = match fs::read_dir(&backups_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(format!(
                "读取更新备份目录 {} 失败：{error}",
                backups_root.display()
            ));
        }
    };
    let mut directories = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("遍历更新备份目录失败：{error}"))?;
        if !entry.file_name().to_string_lossy().starts_with("modpack-") {
            continue;
        }
        let metadata = match fs::symlink_metadata(entry.path()) {
            Ok(metadata) => metadata,
            Err(error) => {
                return Err(format!(
                    "读取更新备份目录项 {} 失败：{error}",
                    entry.path().display()
                ));
            }
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            directories.push(entry.path());
        }
    }
    directories.sort();
    Ok(directories)
}

fn ensure_no_pending_update_journal(instance: &ManagedInstance) -> Result<(), String> {
    let pending = update_backup_dirs(instance)?
        .into_iter()
        .map(|directory| update_journal_path(&directory))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>();
    if pending.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "检测到尚未结算的整合包更新恢复日志，已停止新的更新以保护实例数据：{}",
            pending
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join("、")
        ))
    }
}

fn update_target_committed(instance: &ManagedInstance, target: &UpdateJournalTarget) -> bool {
    match load_persisted_state(instance) {
        Ok(Some(state)) => {
            state.manifest_version_id == target.manifest_version_id
                && state.pack.version_id.as_deref() == Some(target.pack_version_id.as_str())
                && state.pack.version_number == target.pack_version_number
                && state.pack.updated_at == target.pack_updated_at
        }
        Ok(None) | Err(_) => false,
    }
}

fn rollback_update_journal(
    instance: &ManagedInstance,
    backup_dir: &Path,
    journal: &UpdateJournal,
) -> Result<(), String> {
    let game_root_absolute = game_root(instance);
    fs::create_dir_all(&game_root_absolute).map_err(|error| {
        format!(
            "创建实例游戏目录 {} 失败：{error}",
            game_root_absolute.display()
        )
    })?;
    let game_root_canonical = game_root_absolute.canonicalize().map_err(|error| {
        format!(
            "解析实例游戏目录 {} 失败：{error}",
            game_root_absolute.display()
        )
    })?;
    for change in journal.changes.iter().rev() {
        let destination = safe_destination(&game_root_canonical, &change.path)?;
        if change.original_existed {
            let backup_file = join_relative(&backup_dir.join("files"), &change.path);
            let source = validate_recovery_backup_file(backup_dir, &backup_file, "更新回滚备份")?;
            copy_file_atomic_sync(&source, &destination)?;
        } else {
            match fs::symlink_metadata(&destination) {
                Ok(metadata)
                    if metadata.file_type().is_file() && !metadata.file_type().is_symlink() =>
                {
                    fs::remove_file(&destination).map_err(|error| {
                        format!("删除更新新增文件 {} 失败：{error}", destination.display())
                    })?;
                }
                Ok(_) => {
                    return Err(format!(
                        "更新新增路径已不是普通文件，拒绝自动清理：{}",
                        destination.display()
                    ));
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!(
                        "读取更新新增文件 {} 失败：{error}",
                        destination.display()
                    ));
                }
            }
        }
    }
    let backup_state = validate_recovery_backup_file(
        backup_dir,
        &backup_dir.join("state.json"),
        "整合包状态备份",
    )?;
    copy_file_atomic_sync(&backup_state, &game_root_canonical.join(STATE_FILE))?;
    let backup_instance = validate_recovery_backup_file(
        backup_dir,
        &backup_dir.join("instance.json"),
        "实例配置备份",
    )?;
    let instance_directory = PathBuf::from(&instance.instance_directory)
        .canonicalize()
        .map_err(|error| format!("解析实例目录 {} 失败：{error}", instance.instance_directory))?;
    copy_file_atomic_sync(&backup_instance, &instance_directory.join("instance.json"))?;
    Ok(())
}

fn remove_update_journal(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("删除更新恢复日志 {} 失败：{error}", path.display())),
    }
}

fn recover_update_journal(
    instance: &ManagedInstance,
    backup_dir: &Path,
    journal_path: &Path,
) -> Result<(), String> {
    let journal = read_update_journal(journal_path)?;
    validate_update_journal(&journal, &instance.id)?;
    if !update_target_committed(instance, &journal.target) {
        rollback_update_journal(instance, backup_dir, &journal)?;
    }
    remove_update_journal(journal_path)
}

fn recover_instance_update_journals(instance: &ManagedInstance) -> Result<usize, String> {
    let mut recovered = 0;
    let mut errors = Vec::new();
    for backup_dir in update_backup_dirs(instance)? {
        let journal_path = update_journal_path(&backup_dir);
        match fs::symlink_metadata(&journal_path) {
            Ok(metadata)
                if metadata.file_type().is_file() && !metadata.file_type().is_symlink() =>
            {
                match recover_update_journal(instance, &backup_dir, &journal_path) {
                    Ok(()) => recovered += 1,
                    Err(error) => {
                        errors.push(format!("{}：{error}", journal_path.display()));
                    }
                }
            }
            Ok(_) => errors.push(format!(
                "更新恢复日志路径不是普通文件，已保留：{}",
                journal_path.display()
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => errors.push(format!(
                "读取更新恢复日志 {} 状态失败：{error}",
                journal_path.display()
            )),
        }
    }
    if errors.is_empty() {
        Ok(recovered)
    } else {
        Err(errors.join("；"))
    }
}

pub fn recover_pending_update_journals(instances: &InstanceManager) -> Vec<String> {
    let state = match instances.launcher_state() {
        Ok(state) => state,
        Err(error) => return vec![format!("无法读取实例库以恢复整合包更新：{error}")],
    };
    let mut issues = Vec::new();
    for instance in state.instances {
        if let Err(error) = recover_instance_update_journals(&instance) {
            issues.push(format!(
                "实例「{}」({}) 的整合包更新恢复未完成：{error}",
                instance.name, instance.id
            ));
        }
    }
    issues
}

fn rollback_applied_changes(changes: &[AppliedFileChange]) -> Result<(), String> {
    let mut errors = Vec::new();
    for change in changes.iter().rev() {
        let result = if change.original_existed {
            match change.backup.as_deref() {
                Some(backup) if backup.is_file() => {
                    copy_file_atomic_sync(backup, &change.destination)
                }
                _ => Err(format!(
                    "缺少回滚备份文件：{}",
                    change.destination.display()
                )),
            }
        } else if change.destination.is_file() {
            fs::remove_file(&change.destination).map_err(|error| {
                format!(
                    "删除新写入文件 {} 失败：{error}",
                    change.destination.display()
                )
            })
        } else {
            Ok(())
        };
        if let Err(error) = result {
            errors.push(error);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("；"))
    }
}

async fn apply_update_plan(
    game_root_canonical: &Path,
    backup_dir: &Path,
    plan: &UpdatePlan,
    cancel: Arc<AtomicBool>,
) -> Result<Vec<AppliedFileChange>, String> {
    let mut applied = Vec::new();
    for action in &plan.actions {
        if cancel.load(Ordering::SeqCst) {
            let rollback = rollback_applied_changes(&applied).err();
            return Err(match rollback {
                Some(error) => format!("整合包操作已取消；回滚失败：{error}"),
                None => "整合包操作已取消".to_string(),
            });
        }
        let destination = safe_destination(game_root_canonical, &action.path)?;
        let backup_path = action
            .backup
            .then(|| join_relative(&backup_dir.join("files"), &action.path));
        match &action.kind {
            UpdateActionKind::Preserve => {}
            UpdateActionKind::Apply { source } => {
                let original_existed = fs::symlink_metadata(&destination).is_ok();
                if original_existed && backup_path.as_deref().is_none_or(|path| !path.is_file()) {
                    let rollback = rollback_applied_changes(&applied).err();
                    return Err(match rollback {
                        Some(error) => format!(
                            "准备更新备份失败：{}；回滚失败：{error}",
                            destination.display()
                        ),
                        None => format!("缺少待覆盖文件的更新备份：{}", destination.display()),
                    });
                }
                applied.push(AppliedFileChange {
                    destination: destination.clone(),
                    backup: backup_path,
                    original_existed,
                });
                if let Err(error) =
                    copy_file_atomic_cancellable(source.clone(), destination, cancel.clone()).await
                {
                    let error = if cancel.load(Ordering::SeqCst) {
                        "整合包操作已取消".to_string()
                    } else {
                        error
                    };
                    let rollback = rollback_applied_changes(&applied).err();
                    return Err(match rollback {
                        Some(rollback) => format!("{error}；回滚失败：{rollback}"),
                        None => format!("{error}（已回滚）"),
                    });
                }
            }
            UpdateActionKind::Remove => {
                if backup_path.as_deref().is_none_or(|path| !path.is_file()) {
                    let rollback = rollback_applied_changes(&applied).err();
                    return Err(match rollback {
                        Some(error) => format!(
                            "缺少待移除文件的更新备份：{}；回滚失败：{error}",
                            destination.display()
                        ),
                        None => format!("缺少待移除文件的更新备份：{}", destination.display()),
                    });
                }
                applied.push(AppliedFileChange {
                    destination: destination.clone(),
                    backup: backup_path,
                    original_existed: true,
                });
                if let Err(error) = fs::remove_file(&destination) {
                    let rollback = rollback_applied_changes(&applied).err();
                    return Err(match rollback {
                        Some(rollback) => format!(
                            "移除旧文件 {} 失败：{error}；回滚失败：{rollback}",
                            action.path
                        ),
                        None => format!("移除旧文件 {} 失败：{error}", action.path),
                    });
                }
            }
        }
    }
    Ok(applied)
}

impl ModpackManager {
    #[allow(clippy::too_many_arguments)]
    pub async fn update_modpack(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        loaders: &FabricManager,
        forge: &ForgeManager,
        java: &JavaManager,
        game: &GameManager,
        instance_id: &str,
        target_version_id: Option<&str>,
    ) -> Result<ModpackUpdateResult, String> {
        let _operation_lock = self.operation_lock.lock().await;
        let _game_operation = game.reserve_instance_operation(instance_id, "更新整合包")?;
        let instance = instances.resolve_instance(instance_id)?;
        let old_state = load_persisted_state(&instance)?
            .ok_or_else(|| "该实例不是由整合包管理的实例，无法更新".to_string())?;
        ensure_no_pending_update_journal(&instance)?;

        let operation = self.begin_operation()?;
        let mut reporter = ProgressReporter::new(
            Some(app),
            &operation.job_id,
            "update",
            &old_state.pack.title,
        );
        reporter.set_instance(instance_id, Some(&old_state.pack.title));
        let staging_dir = self.staging_root(&operation.job_id);
        let outcome: Result<ModpackUpdateResult, String> = async {
            let project_id = old_state
                .pack
                .project_id
                .clone()
                .ok_or_else(|| "本地导入的整合包没有 Modrinth 更新来源".to_string())?;
            let explicit_target = target_version_id
                .map(str::trim)
                .filter(|value| !value.is_empty());
            reporter.update(
                "metadata",
                "正在检查兼容的 Modrinth 版本…",
                0,
                1,
                2.0,
            );
            let version = match explicit_target {
                Some(version_id) => self.get_modpack_version(version_id).await?,
                None => {
                    let versions = self.modpack_versions(&project_id).await?;
                    let latest = versions.into_iter().find(|version| {
                        let game_matches = version.game_versions.is_empty()
                            || version
                                .game_versions
                                .iter()
                                .any(|value| value == &instance.minecraft_version);
                        game_matches
                            && version_compatible_with_installed_loader(
                                version,
                                &old_state.pack.loader,
                            )
                    });
                    let latest = latest
                        .ok_or_else(|| "没有找到兼容当前 Minecraft 与加载器的版本".to_string())?;
                    if old_state.pack.version_id.as_deref() == Some(latest.id.as_str()) {
                        return Err("当前整合包已是最新版本".to_string());
                    }
                    latest
                }
            };
            if version.project_id != project_id {
                return Err("目标版本不属于当前整合包项目".to_string());
            }
            if !version.game_versions.is_empty()
                && !version
                    .game_versions
                    .iter()
                    .any(|value| value == &instance.minecraft_version)
            {
                return Err(format!(
                    "目标版本不支持当前 Minecraft {}，请为新版本创建独立实例",
                    instance.minecraft_version
                ));
            }
            if !version_compatible_with_installed_loader(&version, &old_state.pack.loader) {
                return Err(format!(
                    "目标版本不支持当前 {} 加载器",
                    old_state.pack.loader
                ));
            }
            reporter.update(
                "archive",
                format!("正在下载并校验 {}…", version.name),
                0,
                1,
                6.0,
            );
            let archive = download_version_archive(
                self,
                &version,
                operation.cancel.clone(),
            )
            .await?;
            reporter.update(
                "parsing",
                "正在校验目标版本清单与运行环境…",
                0,
                1,
                11.0,
            );
            let parsed =
                parse_archive_path_async(&archive.path, operation.cancel.clone()).await?;
            let (target_mc, target_loader, target_loader_version) =
                index_runtime(&parsed.index)?;
            if target_mc != instance.minecraft_version
                || target_loader != old_state.pack.loader
            {
                return Err(format!(
                    "目标版本需要 Minecraft {} / {}，当前实例为 Minecraft {} / {}；请使用新实例安装该版本",
                    target_mc,
                    target_loader,
                    instance.minecraft_version,
                    old_state.pack.loader
                ));
            }

            let staged = stage_pack_contents(
                self,
                &archive.path,
                &parsed,
                &staging_dir,
                operation.cancel.clone(),
                &mut reporter,
            )
            .await?;
            if operation.cancel.load(Ordering::SeqCst) {
                return Err("整合包操作已取消".to_string());
            }
            let canonical_root = canonical_game_root(&instance)?;
            let mod_manager_paths = mod_state_protected_paths(&instance)?;
            let plan = build_update_plan(
                &canonical_root,
                &staging_dir.join("game"),
                &old_state.managed_files,
                &staged.records,
                &mod_manager_paths,
            )?;
            let target_version_number = if version.version_number.trim().is_empty() {
                parsed.index.version_id.clone()
            } else {
                version.version_number.clone()
            };
            let target_updated_at = now_millis();
            let journal_target = UpdateJournalTarget {
                manifest_version_id: parsed.index.version_id.clone(),
                pack_version_id: version.id.clone(),
                pack_version_number: target_version_number.clone(),
                pack_updated_at: target_updated_at,
            };
            reporter.update(
                "backup",
                "正在备份存档、配置与受保护文件…",
                0,
                1,
                84.0,
            );
            let backup_dir = create_update_backup_dir(&instance)?;
            let prepare_instance = instance.clone();
            let prepare_state = old_state.clone();
            let prepare_plan = plan.clone();
            let prepare_backup_dir = backup_dir.clone();
            let prepare_root = canonical_root.clone();
            let prepare_cancel = operation.cancel.clone();
            let prepared = tokio::task::spawn_blocking(move || {
                prepare_update_backup_and_journal(
                    &prepare_instance,
                    &prepare_state,
                    &prepare_plan,
                    &prepare_backup_dir,
                    &prepare_root,
                    journal_target,
                    prepare_cancel.as_ref(),
                )
            })
            .await;
            let journal_path = match prepared {
                Ok(Ok(path)) => path,
                Ok(Err(error)) => {
                    return Err(
                        discard_uncommitted_update_backup(backup_dir.clone(), error).await,
                    );
                }
                Err(join) => {
                    let error = format!("准备更新备份任务异常：{join}");
                    return Err(
                        discard_uncommitted_update_backup(backup_dir.clone(), error).await,
                    );
                }
            };
            reporter.update(
                "applying",
                format!(
                    "正在安全更新文件 · +{} ~{} -{} 保留 {}",
                    plan.added, plan.updated, plan.removed, plan.preserved
                ),
                0,
                plan.actions.len().max(1) as u64,
                88.0,
            );
            let applied = apply_update_plan(
                &canonical_root,
                &backup_dir,
                &plan,
                operation.cancel.clone(),
            )
            .await?;

            let loader_changed = target_loader != "vanilla"
                && instance.mod_loader_version != target_loader_version;
            if loader_changed {
                reporter.update(
                    "loader",
                    format!(
                        "正在安装 {} Loader {}…",
                        target_loader, target_loader_version
                    ),
                    0,
                    1,
                    94.0,
                );
                let loader_result = if target_loader == "forge" {
                    forge
                        .install_with_cancel(
                            app,
                            instances,
                            vanilla,
                            java,
                            instance_id,
                            Some(&target_loader_version),
                            operation.cancel.clone(),
                        )
                        .await
                } else {
                    loaders
                        .install_with_cancel(
                            app,
                            instances,
                            vanilla,
                            instance_id,
                            Some(&target_loader_version),
                            operation.cancel.clone(),
                        )
                        .await
                };
                if let Err(error) = loader_result {
                    let _ = instances.set_mod_loader_version(
                        instance_id,
                        &old_state.pack.loader,
                        &old_state.pack.loader_version,
                    );
                    let rollback = rollback_applied_changes(&applied).err();
                    return Err(match rollback {
                        Some(rollback) => format!(
                            "安装目标 Loader 失败：{error}；文件回滚失败：{rollback}（备份：{}）",
                            backup_dir.display()
                        ),
                        None => format!(
                            "安装目标 Loader 失败：{error}（文件已回滚，备份：{}）",
                            backup_dir.display()
                        ),
                    });
                }
            }

            let total_bytes = plan
                .final_records
                .values()
                .fold(0_u64, |total, record| total.saturating_add(record.size));
            let mut updated_pack = old_state.pack.clone();
            updated_pack.version_id = Some(version.id.clone());
            updated_pack.version_number = target_version_number;
            updated_pack.minecraft_version = target_mc;
            updated_pack.loader = target_loader.clone();
            updated_pack.loader_version = target_loader_version.clone();
            updated_pack.updated_at = target_updated_at;
            updated_pack.file_count = plan.final_records.len();
            updated_pack.total_bytes = total_bytes;
            let new_state = PersistedModpackState {
                schema_version: STATE_SCHEMA_VERSION,
                pack: updated_pack.clone(),
                manifest_version_id: parsed.index.version_id.clone(),
                manifest_name: parsed.index.name.clone(),
                manifest_summary: parsed.index.summary.clone(),
                dependencies: parsed.index.dependencies.clone(),
                managed_files: plan.final_records.clone(),
            };
            reporter.update(
                "finalizing",
                "正在保存更新后的整合包状态…",
                0,
                1,
                98.0,
            );
            if let Err(error) = write_persisted_state(&instance, &new_state) {
                let mut rollback_errors = Vec::new();
                if let Err(rollback) = rollback_applied_changes(&applied) {
                    rollback_errors.push(rollback);
                }
                if loader_changed {
                    if let Err(rollback) = instances.set_mod_loader_version(
                        instance_id,
                        &old_state.pack.loader,
                        &old_state.pack.loader_version,
                    ) {
                        rollback_errors.push(rollback);
                    }
                }
                let backup_state = backup_dir.join("state.json");
                if let Err(restore) =
                    copy_file_atomic_sync(&backup_state, &state_path(&instance))
                {
                    rollback_errors.push(restore);
                }
                let rollback_suffix = if rollback_errors.is_empty() {
                    String::new()
                } else {
                    format!("；回滚异常：{}", rollback_errors.join("；"))
                };
                return Err(format!(
                    "保存整合包更新状态失败：{error}{rollback_suffix}（备份：{}）",
                    backup_dir.display()
                ));
            }

            let journal_cleanup_error = remove_update_journal(&journal_path).err();
            let mut warnings = staged.warnings;
            warnings.extend(plan.warnings);
            if let Some(error) = journal_cleanup_error {
                warnings.push(format!(
                    "更新已完成，但恢复日志未能立即清理，将在下次启动时自动结算：{error}"
                ));
            }
            warnings.sort();
            warnings.dedup();
            Ok(ModpackUpdateResult {
                pack: updated_pack,
                backup_path: backup_dir.display().to_string(),
                added_files: plan.added,
                updated_files: plan.updated,
                removed_files: plan.removed,
                preserved_files: plan.preserved,
                warnings,
            })
        }
        .await;
        let _ = fs::remove_dir_all(&staging_dir);
        match outcome {
            Ok(result) => {
                reporter.complete(format!(
                    "整合包「{}」已更新至 {}",
                    result.pack.title, result.pack.version_number
                ));
                self.finish_operation(&operation.job_id);
                Ok(result)
            }
            Err(error) => {
                let error = match recover_instance_update_journals(&instance) {
                    Ok(_) => error,
                    Err(recovery_error) => {
                        format!("{error}；更新恢复尚未结算，恢复日志已保留：{recovery_error}")
                    }
                };
                reporter.fail(&error);
                self.finish_operation(&operation.job_id);
                Err(error)
            }
        }
    }
}

fn normalize_export_destination(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("导出路径不能为空".to_string());
    }
    let mut path = PathBuf::from(trimmed);
    if !path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mrpack"))
    {
        let file_name = path
            .file_name()
            .and_then(|value| value.to_str())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "导出文件名无效".to_string())?;
        path.set_file_name(format!("{file_name}.mrpack"));
    }
    if path.file_name().and_then(|value| value.to_str()).is_none() {
        return Err("导出文件名无效".to_string());
    }
    if path.exists() && path.is_dir() {
        return Err("导出路径指向目录，请选择 .mrpack 文件路径".to_string());
    }
    Ok(path)
}

fn write_export_file(
    writer: &mut ZipWriter<File>,
    zip_name: &str,
    source: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    writer
        .start_file(zip_name, options)
        .map_err(|error| format!("创建导出条目 {zip_name} 失败：{error}"))?;
    let mut input = File::open(source)
        .map_err(|error| format!("读取导出文件 {} 失败：{error}", source.display()))?;
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err("整合包操作已取消".to_string());
        }
        let read = input
            .read(&mut buffer)
            .map_err(|error| format!("读取导出文件 {} 失败：{error}", source.display()))?;
        if read == 0 {
            break;
        }
        writer
            .write_all(&buffer[..read])
            .map_err(|error| format!("写入导出条目 {zip_name} 失败：{error}"))?;
    }
    Ok(())
}

#[derive(Debug)]
struct ExportOverrideFile {
    path: String,
    root: &'static str,
    source: PathBuf,
}

struct SyntheticExportState {
    state: PersistedModpackState,
    warnings: Vec<String>,
}

const EXPORT_EXCLUDED_ROOTS: &[&str] = &[
    "saves",
    "logs",
    "versions",
    "modloaders",
    "libraries",
    "crash-reports",
    "backups",
    "assets",
    "natives",
    "runtime",
    "jre",
    "java",
    "temp",
    "tmp",
];

fn detect_installed_loader_version(instance: &ManagedInstance) -> Option<String> {
    if instance.mod_loader == "vanilla" {
        return None;
    }
    let configured = instance.mod_loader_version.trim();
    if !configured.is_empty() {
        return Some(configured.to_string());
    }
    let loader_root = game_root(instance)
        .join("modloaders")
        .join(&instance.mod_loader);
    let mut candidates = fs::read_dir(&loader_root)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.path().join("launch.json").is_file()
                && entry.path().join("profile.json").is_file()
        })
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| validate_loader_version(name).is_ok())
        .collect::<Vec<_>>();
    candidates.sort();
    candidates.pop()
}

fn synthesize_export_state(instance: &ManagedInstance) -> SyntheticExportState {
    let mut dependencies = BTreeMap::new();
    dependencies.insert("minecraft".to_string(), instance.minecraft_version.clone());
    let mut warnings = Vec::new();
    let mut effective_loader = instance.mod_loader.clone();
    let mut effective_loader_version = String::new();
    if instance.mod_loader != "vanilla" {
        match detect_installed_loader_version(instance) {
            Some(version) => {
                effective_loader_version = version.clone();
                let dependency_key = if instance.mod_loader == "forge" {
                    "forge".to_string()
                } else {
                    format!("{}-loader", instance.mod_loader)
                };
                dependencies.insert(dependency_key, version);
            }
            None => {
                effective_loader = "vanilla".to_string();
                warnings.push(format!(
                    "实例配置为 {}，但未检测到已安装的 Loader 版本；导出清单将按 Vanilla 创建",
                    instance.mod_loader
                ));
            }
        }
    }
    let now = now_millis();
    let version_id = format!("lumen-export-{now}-{}", std::process::id());
    SyntheticExportState {
        state: PersistedModpackState {
            schema_version: STATE_SCHEMA_VERSION,
            pack: InstalledModpack {
                instance_id: instance.id.clone(),
                instance_name: instance.name.clone(),
                project_id: None,
                version_id: None,
                slug: None,
                title: instance.name.clone(),
                version_number: version_id.clone(),
                minecraft_version: instance.minecraft_version.clone(),
                loader: effective_loader,
                loader_version: effective_loader_version,
                icon_url: None,
                source: "export".to_string(),
                installed_at: instance.created_at,
                updated_at: now,
                file_count: 0,
                total_bytes: 0,
            },
            manifest_version_id: version_id,
            manifest_name: instance.name.clone(),
            manifest_summary: Some(format!("由 LUMEN Launcher 从实例「{}」导出", instance.name)),
            dependencies,
            managed_files: BTreeMap::new(),
        },
        warnings,
    }
}

fn push_export_warning(warnings: &mut Vec<String>, warning: String) {
    if !warnings.contains(&warning) {
        warnings.push(warning);
    }
}

fn add_export_override(
    override_files: &mut Vec<ExportOverrideFile>,
    total_bytes: &mut u64,
    path: String,
    root: &'static str,
    source: PathBuf,
    size: u64,
) -> Result<(), String> {
    *total_bytes = total_bytes.saturating_add(size);
    if *total_bytes > MAX_EXPORT_BYTES {
        return Err("导出整合包总体积超过安全上限".to_string());
    }
    override_files.push(ExportOverrideFile { path, root, source });
    Ok(())
}

fn add_export_manifest(
    manifest_files: &mut Vec<ManagedFileRecord>,
    total_bytes: &mut u64,
    record: ManagedFileRecord,
) -> Result<(), String> {
    *total_bytes = total_bytes.saturating_add(record.size);
    if *total_bytes > MAX_EXPORT_BYTES {
        return Err("导出整合包总体积超过安全上限".to_string());
    }
    manifest_files.push(record);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn scan_export_directory(
    root: &Path,
    directory: &Path,
    relative_dir: &str,
    handled_paths: &mut HashSet<String>,
    override_files: &mut Vec<ExportOverrideFile>,
    warnings: &mut Vec<String>,
    total_bytes: &mut u64,
    cancel: &AtomicBool,
) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("整合包操作已取消".to_string());
    }
    let mut entries = fs::read_dir(directory)
        .map_err(|error| format!("读取导出目录 {} 失败：{error}", directory.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("遍历导出目录 {} 失败：{error}", directory.display()))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if cancel.load(Ordering::SeqCst) {
            return Err("整合包操作已取消".to_string());
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let lower_name = name.to_ascii_lowercase();
        let relative = if relative_dir.is_empty() {
            name.clone()
        } else {
            format!("{relative_dir}/{name}")
        };
        let path = entry.path();
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) => {
                push_export_warning(warnings, format!("无法读取 {relative}，已跳过：{error}"));
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            push_export_warning(warnings, format!("符号链接已跳过：{relative}"));
            continue;
        }
        if metadata.is_dir() {
            if relative_dir.is_empty() && EXPORT_EXCLUDED_ROOTS.contains(&lower_name.as_str()) {
                push_export_warning(warnings, format!("已排除目录：{relative}"));
                continue;
            }
            if lower_name.starts_with(".lumen-") {
                continue;
            }
            scan_export_directory(
                root,
                &path,
                &relative,
                handled_paths,
                override_files,
                warnings,
                total_bytes,
                cancel,
            )?;
            continue;
        }
        if !metadata.is_file() {
            continue;
        }
        let lower = relative.to_ascii_lowercase();
        if handled_paths.contains(&lower) {
            continue;
        }
        if is_reserved_export_path(&relative) {
            push_export_warning(warnings, format!("已跳过启动器内部或排除路径：{relative}"));
            continue;
        }
        if lower.starts_with("mods/") && lower.ends_with(".disabled") {
            push_export_warning(warnings, format!("已跳过禁用的 Mod 文件：{relative}"));
            continue;
        }
        if let Err(error) = validate_relative_path(&relative, "导出扫描路径") {
            push_export_warning(
                warnings,
                format!("文件路径无法写入 .mrpack，已跳过：{error}"),
            );
            continue;
        }
        let size = metadata.len();
        if size > MAX_FILE_BYTES {
            push_export_warning(
                warnings,
                format!("文件超过单个文件大小上限，已跳过：{relative}"),
            );
            continue;
        }
        if !path.starts_with(root) {
            continue;
        }
        handled_paths.insert(lower);
        add_export_override(
            override_files,
            total_bytes,
            relative,
            "overrides",
            path,
            size,
        )?;
    }
    Ok(())
}

fn export_pack_core_blocking(
    instance: &ManagedInstance,
    state: Option<&PersistedModpackState>,
    destination_path: &str,
    cancel: Arc<AtomicBool>,
    mut reporter: Option<&mut ProgressReporter>,
) -> Result<ModpackExportResult, String> {
    let destination = normalize_export_destination(destination_path)?;
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("创建导出目录 {} 失败：{error}", parent.display()))?;
    let canonical_instance = Path::new(&instance.instance_directory)
        .canonicalize()
        .map_err(|error| format!("解析实例目录失败：{error}"))?;
    let canonical_parent = parent
        .canonicalize()
        .map_err(|error| format!("解析导出目录失败：{error}"))?;
    if canonical_parent.starts_with(&canonical_instance) {
        return Err("请选择实例目录之外的 .mrpack 保存位置".to_string());
    }

    let game_root = canonical_game_root(instance)?;
    let synthetic = state.is_none().then(|| synthesize_export_state(instance));
    let effective_state = state
        .or_else(|| synthetic.as_ref().map(|item| &item.state))
        .ok_or_else(|| "无法生成导出清单状态".to_string())?;
    let mut warnings = synthetic
        .as_ref()
        .map(|item| item.warnings.clone())
        .unwrap_or_default();
    let mut manifest_files: Vec<ManagedFileRecord> = Vec::new();
    let mut override_files: Vec<ExportOverrideFile> = Vec::new();
    let mut handled_paths = HashSet::new();
    let mut total_bytes = 0_u64;

    if let Some(state) = state {
        let total_records = state.managed_files.len().max(1) as u64;
        for (index, (path, record)) in state.managed_files.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                return Err("整合包操作已取消".to_string());
            }
            handled_paths.insert(path.to_ascii_lowercase());
            if let Some(progress) = reporter.as_deref_mut() {
                progress.update(
                    "collecting",
                    format!("正在检查整合包文件 · {}/{}", index + 1, total_records),
                    (index + 1) as u64,
                    total_records,
                    10.0 + ((index + 1) as f64 / total_records as f64) * 15.0,
                );
            }
            if is_reserved_export_path(path) {
                push_export_warning(&mut warnings, format!("已跳过启动器内部或排除路径：{path}"));
                continue;
            }
            let source = safe_destination(&game_root, path)?;
            let metadata = match fs::symlink_metadata(&source) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    push_export_warning(&mut warnings, format!("文件不存在，已跳过：{path}"));
                    continue;
                }
                Err(error) => {
                    return Err(format!(
                        "读取导出文件状态 {} 失败：{error}",
                        source.display()
                    ))
                }
            };
            if !metadata.file_type().is_file() {
                push_export_warning(&mut warnings, format!("非普通文件已跳过：{path}"));
                continue;
            }
            let (sha1, sha512, size) = file_hashes_cancellable(&source, Some(cancel.as_ref()))?;
            if size > MAX_FILE_BYTES {
                push_export_warning(&mut warnings, format!("文件过大，已跳过：{path}"));
                continue;
            }
            let unchanged = size == record.size
                && sha1.eq_ignore_ascii_case(&record.sha1)
                && sha512.eq_ignore_ascii_case(&record.sha512);
            if record.origin == ManagedOrigin::Download && unchanged {
                let mut manifest_record = record.clone();
                manifest_record.sha1 = sha1;
                manifest_record.sha512 = sha512;
                manifest_record.size = size;
                add_export_manifest(&mut manifest_files, &mut total_bytes, manifest_record)?;
            } else {
                if record.origin == ManagedOrigin::Download {
                    push_export_warning(
                        &mut warnings,
                        format!("已修改的清单文件将写入 overrides：{path}"),
                    );
                }
                let root = if record.origin == ManagedOrigin::ClientOverride && unchanged {
                    "client-overrides"
                } else {
                    "overrides"
                };
                add_export_override(
                    &mut override_files,
                    &mut total_bytes,
                    path.clone(),
                    root,
                    source,
                    size,
                )?;
            }
        }
    }

    let mod_state = match load_mod_state_for_pack(instance) {
        Ok(state) => state,
        Err(error) => {
            push_export_warning(
                &mut warnings,
                format!("无法读取 Modrinth 模组状态，Mod 将作为普通 overrides 导出：{error}"),
            );
            None
        }
    };
    if let Some(mod_state) = mod_state {
        for installed in mod_state.mods.values() {
            if cancel.load(Ordering::SeqCst) {
                return Err("整合包操作已取消".to_string());
            }
            let relative = format!("mods/{}", installed.filename);
            validate_relative_path(&relative, "Modrinth 模组文件路径")?;
            let lower = relative.to_ascii_lowercase();
            if handled_paths.contains(&lower) {
                continue;
            }
            handled_paths.insert(lower);
            if !installed.enabled {
                push_export_warning(&mut warnings, format!("Mod 已禁用，已跳过：{relative}"));
                continue;
            }
            let source = game_root.join("mods").join(&installed.filename);
            let metadata = match fs::symlink_metadata(&source) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    push_export_warning(
                        &mut warnings,
                        format!("已启用的 Mod 文件不存在，已跳过：{relative}"),
                    );
                    continue;
                }
                Err(error) => {
                    return Err(format!(
                        "读取 Mod 文件状态 {} 失败：{error}",
                        source.display()
                    ))
                }
            };
            if !metadata.file_type().is_file() {
                push_export_warning(
                    &mut warnings,
                    format!("Mod 路径不是普通文件，已跳过：{relative}"),
                );
                continue;
            }
            let (sha1, sha512, size) = file_hashes_cancellable(&source, Some(cancel.as_ref()))?;
            if size > MAX_FILE_BYTES {
                push_export_warning(&mut warnings, format!("Mod 文件过大，已跳过：{relative}"));
                continue;
            }
            let hashes_match = size == installed.size
                && sha1.eq_ignore_ascii_case(&installed.sha1)
                && sha512.eq_ignore_ascii_case(&installed.sha512);
            let canonical_url = if hashes_match && relative.to_ascii_lowercase().ends_with(".jar") {
                canonical_modrinth_file_url(
                    &installed.project_id,
                    &installed.version_id,
                    &installed.filename,
                )
                .ok()
            } else {
                None
            };
            if let Some(url) = canonical_url {
                add_export_manifest(
                    &mut manifest_files,
                    &mut total_bytes,
                    ManagedFileRecord {
                        path: relative,
                        origin: ManagedOrigin::Download,
                        sha1,
                        sha512,
                        size,
                        downloads: vec![url],
                        env: Some(MrpackEnv {
                            client: "required".to_string(),
                            server: "required".to_string(),
                        }),
                    },
                )?;
            } else {
                push_export_warning(
                    &mut warnings,
                    format!("Modrinth 模组已修改或来源不完整，将写入 overrides：{relative}"),
                );
                add_export_override(
                    &mut override_files,
                    &mut total_bytes,
                    relative,
                    "overrides",
                    source,
                    size,
                )?;
            }
        }
    }

    if let Some(progress) = reporter.as_deref_mut() {
        progress.update("collecting", "正在扫描自定义配置与未跟踪文件…", 0, 1, 30.0);
    }
    scan_export_directory(
        &game_root,
        &game_root,
        "",
        &mut handled_paths,
        &mut override_files,
        &mut warnings,
        &mut total_bytes,
        cancel.as_ref(),
    )?;
    manifest_files.sort_by(|left, right| left.path.cmp(&right.path));
    override_files.sort_by(|left, right| left.path.cmp(&right.path));
    warnings.sort();
    warnings.dedup();

    let manifest_count = manifest_files.len();
    let override_count = override_files.len();
    let index = MrpackIndex {
        format_version: 1,
        game: "minecraft".to_string(),
        version_id: effective_state.manifest_version_id.clone(),
        name: effective_state.manifest_name.clone(),
        summary: effective_state.manifest_summary.clone(),
        files: manifest_files
            .iter()
            .map(|record| MrpackFile {
                path: record.path.clone(),
                hashes: BTreeMap::from([
                    ("sha1".to_string(), record.sha1.clone()),
                    ("sha512".to_string(), record.sha512.clone()),
                ]),
                env: record.env.clone().or_else(|| {
                    Some(MrpackEnv {
                        client: "required".to_string(),
                        server: "required".to_string(),
                    })
                }),
                downloads: record.downloads.clone(),
                file_size: record.size,
            })
            .collect(),
        dependencies: effective_state.dependencies.clone(),
    };
    validate_index(&index)?;

    if let Some(progress) = reporter.as_deref_mut() {
        progress.update(
            "packing",
            format!(
                "正在写入 .mrpack · {} 个清单文件 / {} 个 overrides",
                manifest_count, override_count
            ),
            0,
            (manifest_count + override_count).max(1) as u64,
            40.0,
        );
    }

    let file_name = destination
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "导出文件名无效".to_string())?
        .to_string();
    let temp_path = parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        now_millis()
    ));
    let result: Result<(), String> = (|| {
        let file =
            File::create(&temp_path).map_err(|error| format!("创建临时导出文件失败：{error}"))?;
        let mut writer = ZipWriter::new(file);
        let index_options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o644);
        writer
            .start_file("modrinth.index.json", index_options)
            .map_err(|error| format!("创建 modrinth.index.json 条目失败：{error}"))?;
        let mut index_bytes = serde_json::to_vec_pretty(&index)
            .map_err(|error| format!("序列化整合包清单失败：{error}"))?;
        index_bytes.push(b'\n');
        writer
            .write_all(&index_bytes)
            .map_err(|error| format!("写入 modrinth.index.json 失败：{error}"))?;

        let total_entries = override_files.len().max(1) as u64;
        for (index, entry) in override_files.iter().enumerate() {
            if cancel.load(Ordering::SeqCst) {
                return Err("整合包操作已取消".to_string());
            }
            write_export_file(
                &mut writer,
                &format!("{}/{}", entry.root, entry.path),
                &entry.source,
                cancel.as_ref(),
            )?;
            if let Some(progress) = reporter.as_deref_mut() {
                progress.update(
                    "packing",
                    format!("正在打包 overrides · {}/{}", index + 1, total_entries),
                    (index + 1) as u64,
                    total_entries,
                    45.0 + ((index + 1) as f64 / total_entries as f64) * 50.0,
                );
            }
        }
        let file = writer
            .finish()
            .map_err(|error| format!("完成 .mrpack 写入失败：{error}"))?;
        file.sync_all()
            .map_err(|error| format!("同步 .mrpack 文件失败：{error}"))?;
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(error);
    }
    if cancel.load(Ordering::SeqCst) {
        let _ = fs::remove_file(&temp_path);
        return Err("整合包操作已取消".to_string());
    }
    let backup_path = parent.join(format!(
        ".{file_name}.{}.{}.bak",
        std::process::id(),
        now_millis()
    ));
    let had_existing = destination.exists();
    if had_existing {
        fs::rename(&destination, &backup_path)
            .map_err(|error| format!("替换导出文件前备份旧文件失败：{error}"))?;
    }
    if let Err(error) = fs::rename(&temp_path, &destination) {
        if had_existing {
            let _ = fs::rename(&backup_path, &destination);
        }
        let _ = fs::remove_file(&temp_path);
        return Err(format!("保存 .mrpack 文件失败：{error}"));
    }
    if had_existing {
        let _ = fs::remove_file(&backup_path);
    }
    Ok(ModpackExportResult {
        path: destination.display().to_string(),
        file_name,
        files: manifest_count + override_count,
        total_bytes,
        manifest_files: manifest_count,
        override_files: override_count,
        warnings,
    })
}

impl ModpackManager {
    pub async fn export_modpack(
        &self,
        app: Option<&AppHandle>,
        instances: &InstanceManager,
        game: &GameManager,
        instance_id: &str,
        destination_path: &str,
    ) -> Result<ModpackExportResult, String> {
        let _operation_lock = self.operation_lock.lock().await;
        let _game_operation = game.reserve_instance_operation(instance_id, "导出整合包")?;
        let instance = instances.resolve_instance(instance_id)?;
        let state = load_persisted_state(&instance)?;
        let title = state
            .as_ref()
            .map(|item| item.pack.title.clone())
            .unwrap_or_else(|| instance.name.clone());
        let operation = self.begin_operation()?;
        let mut reporter = ProgressReporter::new(app, &operation.job_id, "export", &title);
        reporter.set_instance(instance_id, Some(&title));
        reporter.update(
            "preparing",
            "正在准备导出整合包清单与 overrides…",
            0,
            1,
            2.0,
        );
        let export_instance = instance.clone();
        let export_state = state.clone();
        let export_destination = destination_path.to_string();
        let export_cancel = operation.cancel.clone();
        let mut export_reporter = reporter.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            export_pack_core_blocking(
                &export_instance,
                export_state.as_ref(),
                &export_destination,
                export_cancel,
                Some(&mut export_reporter),
            )
        })
        .await
        .unwrap_or_else(|error| Err(format!("导出整合包任务异常：{error}")));
        match outcome {
            Ok(result) => {
                reporter.complete_with_total(
                    format!(
                        "整合包已导出为 {} · {} 个文件",
                        result.file_name, result.files
                    ),
                    result.files as u64,
                );
                self.finish_operation(&operation.job_id);
                Ok(result)
            }
            Err(error) => {
                reporter.fail(&error);
                self.finish_operation(&operation.job_id);
                Err(error)
            }
        }
    }
}
