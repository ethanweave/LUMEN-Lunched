use crate::instances::ManagedInstance;
use crate::vanilla::download::{
    download_task, fetch_bytes_with_retry, normalize_sha1, safe_relative_path, write_atomic_json,
    DownloadControl, DownloadError, FileKind, FileTask,
};
use futures_util::stream::{self, StreamExt};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;
use zip::ZipArchive;

pub const JAVA_INSTALL_PROGRESS_EVENT: &str = "java-install-progress";
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const DOWNLOAD_ATTEMPTS: usize = 3;
const RUNTIME_DOWNLOAD_CONCURRENCY: usize = 8;
const MAX_RUNTIME_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 50_000;
const MOJANG_RUNTIME_INDEX_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const RUNTIME_METADATA_FILE: &str = "lumen-runtime.json";
const LOCAL_RUNTIME_REGISTRY_FILE: &str = "runtimes.json";
const LOCAL_RUNTIME_SCHEMA_VERSION: u32 = 1;
const MANAGED_RUNTIME_SCHEMA_VERSION: u32 = 1;
const MAX_RUNTIME_MANIFEST_BYTES: u64 = 8 * 1024 * 1024;
const MAX_RUNTIME_INDEX_BYTES: usize = 4 * 1024 * 1024;

static NEXT_JAVA_JOB_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManagedJava {
    pub executable: PathBuf,
    pub version: String,
    pub major_version: u32,
    pub architecture: String,
    pub vendor: String,
    pub managed: bool,
    pub source: String,
    pub provider: String,
    pub component: String,
    pub available: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct JavaProgress {
    #[allow(dead_code)]
    pub major_version: u32,
    #[allow(dead_code)]
    pub stage: String,
    pub message: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
}

pub type JavaProgressCallback = Arc<dyn Fn(JavaProgress) + Send + Sync>;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaInstallJob {
    pub job_id: String,
    pub major_version: u32,
    pub component: Option<String>,
    pub stage: String,
    pub message: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub error: Option<String>,
    pub updated_at: u64,
}

struct JavaOperationState {
    running: bool,
    cancel: Option<Arc<AtomicBool>>,
    job: Option<JavaInstallJob>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedRuntimeMetadata {
    schema_version: u32,
    provider: String,
    component: String,
    version: String,
    major_version: u32,
    architecture: String,
    manifest_sha1: String,
    installed_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalRuntimeRecord {
    executable: String,
    added_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalRuntimeRegistry {
    schema_version: u32,
    runtimes: Vec<LocalRuntimeRecord>,
}

#[derive(Debug, Deserialize)]
struct MojangRuntimeIndex {
    #[serde(rename = "windows-x64")]
    windows_x64: HashMap<String, Vec<MojangRuntimeIndexEntry>>,
}

#[derive(Debug, Deserialize)]
struct MojangRuntimeIndexEntry {
    manifest: Option<MojangDownloadFile>,
    availability: Option<MojangAvailability>,
    version: Option<MojangRuntimeVersion>,
}

#[derive(Debug, Deserialize)]
struct MojangAvailability {
    progress: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct MojangRuntimeVersion {
    name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct MojangDownloadFile {
    sha1: String,
    size: u64,
    url: String,
}

#[derive(Debug, Deserialize)]
struct MojangComponentManifest {
    files: HashMap<String, MojangManifestEntry>,
}

#[derive(Debug, Deserialize)]
struct MojangManifestEntry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    executable: bool,
    downloads: Option<MojangManifestDownloads>,
}

#[derive(Debug, Deserialize)]
struct MojangManifestDownloads {
    raw: Option<MojangDownloadFile>,
}

#[derive(Clone)]
pub struct JavaManager {
    managed_root: PathBuf,
    client: Client,
    operation_lock: Arc<tokio::sync::Mutex<()>>,
    operation: Arc<Mutex<JavaOperationState>>,
}

impl JavaManager {
    pub fn new(app_data_root: PathBuf) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(45))
            .timeout(Duration::from_secs(600))
            .redirect(reqwest::redirect::Policy::limited(10))
            .user_agent(format!("LUMEN-Launcher/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| Client::new());
        let manager = Self {
            managed_root: app_data_root.join("shared").join("java"),
            client,
            operation_lock: Arc::new(tokio::sync::Mutex::new(())),
            operation: Arc::new(Mutex::new(JavaOperationState {
                running: false,
                cancel: None,
                job: None,
            })),
        };
        manager.cleanup_stale_staging();
        manager
    }

    #[allow(dead_code)]
    pub fn managed_root(&self) -> &Path {
        &self.managed_root
    }

    pub fn required_major(version_json: &Value, version_id: &str) -> u32 {
        version_json
            .pointer("/javaVersion/majorVersion")
            .and_then(Value::as_u64)
            .and_then(|major| u32::try_from(major).ok())
            .filter(|major| (1..=99).contains(major))
            .or_else(|| {
                version_json
                    .get("releaseTime")
                    .and_then(Value::as_str)
                    .and_then(required_major_from_release_time)
            })
            .unwrap_or_else(|| required_major_from_version_id(version_id))
    }

    pub fn required_component(version_json: &Value) -> Option<String> {
        let raw = version_json
            .pointer("/javaVersion/component")
            .and_then(Value::as_str)?
            .trim();
        if raw.is_empty()
            || raw.len() > 128
            || !raw
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        {
            return None;
        }
        Some(raw.to_string())
    }

    pub fn inspect_executable(path: &Path) -> Result<ManagedJava, String> {
        let executable = resolve_java_executable(path)?;
        inspect_resolved_executable(&executable, false, "custom")
    }

    pub fn detect_matching(
        &self,
        major_version: u32,
        component: Option<&str>,
    ) -> Result<Option<ManagedJava>, String> {
        if major_version == 0 {
            return Err("Java 主版本要求无效".to_string());
        }
        for candidate in self.managed_runtime_directories()? {
            if let Ok(executable) = find_java_executable(&candidate) {
                if let Ok(mut runtime) = inspect_resolved_executable(&executable, true, "managed") {
                    if runtime.major_version == major_version {
                        self.enrich_managed_runtime(&mut runtime);
                        return Ok(Some(runtime));
                    }
                }
            }
        }
        for record in self.load_local_runtime_records()? {
            if let Ok(mut runtime) = Self::inspect_executable(Path::new(&record.executable)) {
                if runtime.major_version == major_version {
                    runtime.managed = false;
                    runtime.source = "local".to_string();
                    runtime.provider = "local".to_string();
                    runtime.component = component
                        .map(str::to_string)
                        .or_else(|| official_component_for_major(major_version).map(str::to_string))
                        .unwrap_or_default();
                    return Ok(Some(runtime));
                }
            }
        }
        for candidate in system_java_candidates() {
            if let Ok(mut runtime) = inspect_resolved_executable(&candidate, false, "system") {
                if runtime.major_version == major_version {
                    runtime.source = "system".to_string();
                    runtime.provider = "system".to_string();
                    runtime.component = component
                        .map(str::to_string)
                        .or_else(|| official_component_for_major(major_version).map(str::to_string))
                        .unwrap_or_default();
                    return Ok(Some(runtime));
                }
            }
        }
        Ok(None)
    }

    pub fn list_runtimes(&self) -> Result<Vec<ManagedJava>, String> {
        let mut result = Vec::new();
        let mut seen = HashSet::new();

        for directory in self.managed_runtime_directories()? {
            let metadata = read_runtime_metadata(&directory).ok();
            match find_java_executable(&directory)
                .and_then(|executable| inspect_resolved_executable(&executable, true, "managed"))
            {
                Ok(mut runtime) => {
                    self.enrich_managed_runtime(&mut runtime);
                    if seen.insert(normalized_path_key(&runtime.executable)) {
                        result.push(runtime);
                    }
                }
                Err(error) => {
                    let expected = directory.join("bin").join(java_executable_name());
                    if seen.insert(normalized_path_key(&expected)) {
                        result.push(unavailable_managed_runtime(
                            &directory,
                            metadata.as_ref(),
                            error,
                        ));
                    }
                }
            }
        }

        for record in self.load_local_runtime_records()? {
            let path = PathBuf::from(&record.executable);
            match Self::inspect_executable(&path) {
                Ok(mut runtime) => {
                    let key = normalized_path_key(&runtime.executable);
                    if seen.insert(key) {
                        runtime.managed = false;
                        runtime.source = "local".to_string();
                        runtime.provider = "local".to_string();
                        runtime.component = official_component_for_major(runtime.major_version)
                            .unwrap_or_default()
                            .to_string();
                        result.push(runtime);
                    }
                }
                Err(error) => {
                    let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                    if seen.insert(normalized_path_key(&canonical)) {
                        result.push(unavailable_local_runtime(&canonical, error));
                    }
                }
            }
        }

        for candidate in system_java_candidates() {
            if let Ok(mut runtime) = inspect_resolved_executable(&candidate, false, "system") {
                if seen.insert(normalized_path_key(&runtime.executable)) {
                    runtime.source = "system".to_string();
                    runtime.provider = "system".to_string();
                    runtime.component = official_component_for_major(runtime.major_version)
                        .unwrap_or_default()
                        .to_string();
                    result.push(runtime);
                }
            }
        }
        result.sort_by(|left, right| {
            right
                .available
                .cmp(&left.available)
                .then_with(|| right.managed.cmp(&left.managed))
                .then_with(|| right.major_version.cmp(&left.major_version))
                .then_with(|| left.executable.cmp(&right.executable))
        });
        Ok(result)
    }

    pub async fn ensure_runtime(
        &self,
        version_json: &Value,
        version_id: &str,
        custom_path: &str,
        progress: JavaProgressCallback,
    ) -> Result<ManagedJava, String> {
        self.ensure_runtime_cancellable(
            version_json,
            version_id,
            custom_path,
            Arc::new(AtomicBool::new(false)),
            progress,
        )
        .await
    }

    async fn ensure_runtime_cancellable(
        &self,
        version_json: &Value,
        version_id: &str,
        custom_path: &str,
        cancel: Arc<AtomicBool>,
        progress: JavaProgressCallback,
    ) -> Result<ManagedJava, String> {
        let _operation = self.operation_lock.lock().await;
        let required = Self::required_major(version_json, version_id);
        let component = Self::required_component(version_json)
            .or_else(|| official_component_for_major(required).map(str::to_string));
        progress(JavaProgress {
            major_version: required,
            stage: "resolving".to_string(),
            message: format!("正在检查 Minecraft {version_id} 所需的 Java {required} 运行环境…"),
            downloaded_bytes: 0,
            total_bytes: 0,
        });

        let custom = custom_path.trim();
        if !custom.is_empty() {
            let mut runtime = Self::inspect_executable(Path::new(custom))
                .map_err(|error| format!("自定义 Java 路径不可用：{error}"))?;
            if runtime.major_version != required {
                return Err(format!(
                    "自定义 Java 版本不符合要求：Minecraft {version_id} 需要 Java {required}，当前为 Java {}",
                    runtime.major_version
                ));
            }
            runtime.managed = false;
            runtime.source = "custom".to_string();
            progress(JavaProgress {
                major_version: required,
                stage: "ready".to_string(),
                message: format!(
                    "已使用自定义 Java {}（{}）",
                    runtime.version, runtime.architecture
                ),
                downloaded_bytes: 0,
                total_bytes: 0,
            });
            return Ok(runtime);
        }

        if let Some(runtime) = self.find_matching_managed(required)? {
            progress(JavaProgress {
                major_version: required,
                stage: "ready".to_string(),
                message: format!("已复用独立 Java {} 运行时", runtime.version),
                downloaded_bytes: 0,
                total_bytes: 0,
            });
            return Ok(runtime);
        }
        if let Some(runtime) = self.detect_matching(required, component.as_deref())? {
            progress(JavaProgress {
                major_version: required,
                stage: "ready".to_string(),
                message: format!(
                    "已检测到系统 Java {}（{}）",
                    runtime.version, runtime.source
                ),
                downloaded_bytes: 0,
                total_bytes: 0,
            });
            return Ok(runtime);
        }

        self.install_managed_runtime(required, component, cancel, progress)
            .await
    }

    fn find_matching_managed(&self, major_version: u32) -> Result<Option<ManagedJava>, String> {
        for directory in self.managed_runtime_directories()? {
            if let Ok(executable) = find_java_executable(&directory) {
                if let Ok(mut runtime) = inspect_resolved_executable(&executable, true, "managed") {
                    if runtime.major_version == major_version {
                        self.enrich_managed_runtime(&mut runtime);
                        return Ok(Some(runtime));
                    }
                }
            }
        }
        Ok(None)
    }

    async fn install_managed_runtime(
        &self,
        major_version: u32,
        component: Option<String>,
        cancel: Arc<AtomicBool>,
        progress: JavaProgressCallback,
    ) -> Result<ManagedJava, String> {
        let component =
            component.or_else(|| official_component_for_major(major_version).map(str::to_string));
        if let Some(component) = component {
            return self
                .install_mojang_runtime(major_version, &component, cancel, progress)
                .await;
        }
        self.install_adoptium_runtime(major_version, cancel, progress)
            .await
    }

    async fn install_mojang_runtime(
        &self,
        major_version: u32,
        component: &str,
        cancel: Arc<AtomicBool>,
        progress: JavaProgressCallback,
    ) -> Result<ManagedJava, String> {
        validate_runtime_component(component)?;
        fs::create_dir_all(&self.managed_root)
            .map_err(|error| format!("创建 Java 管理目录失败：{error}"))?;

        let target = self
            .managed_root
            .join(format!("mojang-{component}-win-x64"));
        if target.exists() && !target.is_dir() {
            return Err("Java Runtime 目标路径被非目录文件占用".to_string());
        }
        if let Ok(metadata) = read_runtime_metadata(&target) {
            if metadata.provider == "mojang"
                && metadata.component == component
                && metadata.major_version == major_version
            {
                if let Ok(mut runtime) = inspect_resolved_executable(
                    &target.join("bin").join(java_executable_name()),
                    true,
                    "managed",
                ) {
                    if runtime.major_version == major_version {
                        runtime.provider = "mojang".to_string();
                        runtime.component = component.to_string();
                        progress(JavaProgress {
                            major_version,
                            stage: "ready".to_string(),
                            message: format!(
                                "已复用完整的 Minecraft Java {} Runtime（{}）",
                                major_version, runtime.version
                            ),
                            downloaded_bytes: 0,
                            total_bytes: 0,
                        });
                        return Ok(runtime);
                    }
                }
            }
        }

        progress(JavaProgress {
            major_version,
            stage: "metadata".to_string(),
            message: format!("正在查询 Mojang 官方 Java {major_version} Runtime 清单…"),
            downloaded_bytes: 0,
            total_bytes: 0,
        });
        let index_bytes =
            fetch_bytes_with_retry(&self.client, MOJANG_RUNTIME_INDEX_URL, None, &cancel)
                .await
                .map_err(|error| map_download_error("获取 Mojang Java Runtime 索引失败", error))?;
        if index_bytes.len() > MAX_RUNTIME_INDEX_BYTES {
            return Err("Mojang Java Runtime 索引超过安全大小限制".to_string());
        }
        let index: MojangRuntimeIndex = serde_json::from_slice(&index_bytes)
            .map_err(|_| "Mojang Java Runtime 索引格式无效".to_string())?;
        let selected = index
            .windows_x64
            .get(component)
            .and_then(|entries| {
                entries.iter().find(|entry| {
                    entry
                        .availability
                        .as_ref()
                        .and_then(|availability| availability.progress)
                        .is_none_or(|value| value == 100)
                        && entry.manifest.is_some()
                })
            })
            .ok_or_else(|| {
                format!("Mojang 官方清单中没有适用于 Windows x64 的 {component} Runtime")
            })?;
        let manifest_download = selected
            .manifest
            .as_ref()
            .ok_or_else(|| "Mojang Runtime 索引缺少组件清单".to_string())?;
        validate_mojang_url(
            &manifest_download.url,
            "piston-meta.mojang.com",
            "/v1/packages/",
        )?;
        if manifest_download.size == 0 || manifest_download.size > MAX_RUNTIME_MANIFEST_BYTES {
            return Err("Mojang Runtime 组件清单大小超出安全范围".to_string());
        }
        let manifest_sha1 = normalize_sha1(&manifest_download.sha1)?;
        progress(JavaProgress {
            major_version,
            stage: "manifest".to_string(),
            message: format!("正在校验 Mojang Java {major_version} Runtime 组件清单…"),
            downloaded_bytes: 0,
            total_bytes: manifest_download.size,
        });
        let manifest_bytes = fetch_bytes_with_retry(
            &self.client,
            &manifest_download.url,
            Some(&manifest_sha1),
            &cancel,
        )
        .await
        .map_err(|error| map_download_error("下载 Mojang Java Runtime 组件清单失败", error))?;
        if manifest_bytes.len() as u64 != manifest_download.size {
            return Err(format!(
                "Mojang Java Runtime 组件清单大小不匹配：期望 {} 字节，实际 {} 字节",
                manifest_download.size,
                manifest_bytes.len()
            ));
        }
        let manifest: MojangComponentManifest = serde_json::from_slice(&manifest_bytes)
            .map_err(|_| "Mojang Java Runtime 组件清单格式无效".to_string())?;

        let stage_id = NEXT_JAVA_JOB_ID.fetch_add(1, Ordering::Relaxed);
        let staging = self.managed_root.join(format!(
            ".java-install-{component}-{}-{}-{stage_id}",
            std::process::id(),
            now_millis()
        ));
        if staging.exists() {
            remove_managed_directory(&self.managed_root, &staging)?;
        }
        fs::create_dir_all(&staging)
            .map_err(|error| format!("创建 Java Runtime 临时目录失败：{error}"))?;

        let result = self
            .download_and_commit_mojang_runtime(
                major_version,
                component,
                &manifest_sha1,
                matching_release_name(selected),
                &manifest,
                &staging,
                &target,
                &cancel,
                &progress,
            )
            .await;
        let _ = remove_managed_directory(&self.managed_root, &staging);
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn download_and_commit_mojang_runtime(
        &self,
        major_version: u32,
        component: &str,
        manifest_sha1: &str,
        release_name: String,
        manifest: &MojangComponentManifest,
        staging: &Path,
        target: &Path,
        cancel: &Arc<AtomicBool>,
        progress: &JavaProgressCallback,
    ) -> Result<ManagedJava, String> {
        let prepared = prepare_mojang_runtime_files(manifest, staging)?;
        for directory in &prepared.directories {
            fs::create_dir_all(directory)
                .map_err(|error| format!("创建 Java Runtime 子目录失败：{error}"))?;
        }

        progress(JavaProgress {
            major_version,
            stage: "downloading".to_string(),
            message: format!(
                "正在并发下载 Mojang Java {major_version} Runtime（{} 个文件，{:.1} MB）…",
                prepared.tasks.len(),
                prepared.total_bytes as f64 / 1_048_576.0
            ),
            downloaded_bytes: 0,
            total_bytes: prepared.total_bytes,
        });

        let control = DownloadControl::new(cancel.clone());
        let client = self.client.clone();
        let mut downloads = stream::iter(prepared.tasks)
            .map(move |task| {
                let client = client.clone();
                let control = control.clone();
                async move {
                    let size = task.size;
                    let result = download_task(&client, &task, &control).await;
                    (size, result)
                }
            })
            .buffer_unordered(RUNTIME_DOWNLOAD_CONCURRENCY);

        let mut downloaded = 0_u64;
        let mut last_report = Instant::now();
        while let Some((declared_size, outcome)) = downloads.next().await {
            let bytes = outcome
                .map_err(|error| map_download_error("下载 Mojang Java Runtime 文件失败", error))?
                .bytes();
            downloaded = downloaded.saturating_add(bytes.min(declared_size));
            if cancel.load(Ordering::SeqCst) {
                return Err("Java Runtime 下载已取消".to_string());
            }
            if last_report.elapsed() >= Duration::from_millis(180)
                || downloaded == prepared.total_bytes
            {
                progress(JavaProgress {
                    major_version,
                    stage: "downloading".to_string(),
                    message: format!(
                        "正在下载 Mojang Java {major_version} Runtime（{:.1} / {:.1} MB）…",
                        downloaded as f64 / 1_048_576.0,
                        prepared.total_bytes as f64 / 1_048_576.0
                    ),
                    downloaded_bytes: downloaded,
                    total_bytes: prepared.total_bytes,
                });
                last_report = Instant::now();
            }
        }
        if downloaded != prepared.total_bytes {
            return Err(format!(
                "Mojang Java Runtime 下载不完整：期望 {} 字节，实际 {} 字节",
                prepared.total_bytes, downloaded
            ));
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("Java Runtime 下载已取消".to_string());
        }

        progress(JavaProgress {
            major_version,
            stage: "verifying".to_string(),
            message: format!("正在验证 Mojang Java {major_version} Runtime 可执行文件…"),
            downloaded_bytes: prepared.total_bytes,
            total_bytes: prepared.total_bytes,
        });
        let staging_executable = staging.join("bin").join(java_executable_name());
        let canonical_staging = fs::canonicalize(staging)
            .map_err(|error| format!("校验 Java Runtime 临时目录失败：{error}"))?;
        let canonical_executable = fs::canonicalize(&staging_executable)
            .map_err(|error| format!("找不到下载后的 Java 可执行文件：{error}"))?;
        if !canonical_executable.starts_with(&canonical_staging) {
            return Err("Java Runtime 可执行文件超出临时安装目录".to_string());
        }
        let runtime = inspect_resolved_executable(&staging_executable, true, "managed")?;
        if runtime.major_version != major_version {
            return Err(format!(
                "Mojang Java Runtime 主版本不匹配：需要 {major_version}，实际 {}",
                runtime.major_version
            ));
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("Java Runtime 安装已取消".to_string());
        }

        let metadata = ManagedRuntimeMetadata {
            schema_version: MANAGED_RUNTIME_SCHEMA_VERSION,
            provider: "mojang".to_string(),
            component: component.to_string(),
            version: runtime.version.clone(),
            major_version: runtime.major_version,
            architecture: runtime.architecture.clone(),
            manifest_sha1: manifest_sha1.to_string(),
            installed_at: now_millis() as u64,
        };
        write_runtime_metadata(staging, &metadata)?;
        if cancel.load(Ordering::SeqCst) {
            return Err("Java Runtime 安装已取消".to_string());
        }
        let mut installed =
            commit_staged_runtime(&self.managed_root, staging, target, major_version)?;
        installed.provider = "mojang".to_string();
        installed.component = component.to_string();
        progress(JavaProgress {
            major_version,
            stage: "ready".to_string(),
            message: format!(
                "Mojang Java {} Runtime 已安装并通过验证（{}）",
                installed.major_version, release_name
            ),
            downloaded_bytes: prepared.total_bytes,
            total_bytes: prepared.total_bytes,
        });
        Ok(installed)
    }

    async fn install_adoptium_runtime(
        &self,
        major_version: u32,
        cancel: Arc<AtomicBool>,
        progress: JavaProgressCallback,
    ) -> Result<ManagedJava, String> {
        fs::create_dir_all(&self.managed_root)
            .map_err(|error| format!("创建 Java 管理目录失败：{error}"))?;
        let target = self
            .managed_root
            .join(format!("temurin-{major_version}-win-x64"));
        if let Ok(runtime) = inspect_resolved_executable(
            &target.join("bin").join(java_executable_name()),
            true,
            "managed",
        ) {
            if runtime.major_version == major_version {
                let mut runtime = runtime;
                self.enrich_managed_runtime(&mut runtime);
                return Ok(runtime);
            }
        }

        progress(JavaProgress {
            major_version,
            stage: "metadata".to_string(),
            message: format!("正在查询 Eclipse Adoptium 的 Java {major_version} JRE…"),
            downloaded_bytes: 0,
            total_bytes: 0,
        });
        let package = self.fetch_adoptium_package(major_version, &cancel).await?;
        validate_download_link(&package.link)?;
        let checksum = normalize_sha256(&package.checksum)?;
        if package.size == 0 || package.size > MAX_RUNTIME_ARCHIVE_BYTES {
            return Err("Adoptium 返回的 Java Runtime 大小异常".to_string());
        }

        let staging = self.managed_root.join(format!(
            ".java-install-{major_version}-{}-{}",
            std::process::id(),
            now_millis()
        ));
        if staging.exists() {
            remove_managed_directory(&self.managed_root, &staging)?;
        }
        fs::create_dir_all(&staging)
            .map_err(|error| format!("创建 Java 安装临时目录失败：{error}"))?;
        let archive_path = staging.join("runtime.zip");
        let result = self
            .stage_and_install_runtime(
                major_version,
                &package,
                &checksum,
                &staging,
                &archive_path,
                &target,
                &progress,
                &cancel,
            )
            .await;
        let _ = remove_managed_directory(&self.managed_root, &staging);
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn stage_and_install_runtime(
        &self,
        major_version: u32,
        package: &AdoptiumPackage,
        checksum: &str,
        staging: &Path,
        archive_path: &Path,
        target: &Path,
        progress: &JavaProgressCallback,
        cancel: &Arc<AtomicBool>,
    ) -> Result<ManagedJava, String> {
        self.download_package_with_retries(
            major_version,
            package,
            checksum,
            archive_path,
            progress,
            cancel,
        )
        .await?;
        if cancel.load(Ordering::SeqCst) {
            return Err("Java Runtime 下载已取消".to_string());
        }

        progress(JavaProgress {
            major_version,
            stage: "extracting".to_string(),
            message: format!("正在解压 Java {major_version} 独立运行时…"),
            downloaded_bytes: package.size,
            total_bytes: package.size,
        });
        let extracted = staging.join("extracted");
        let archive_for_extract = archive_path.to_path_buf();
        let extracted_for_task = extracted.clone();
        let cancel_for_extract = cancel.clone();
        tokio::task::spawn_blocking(move || {
            extract_zip_safely_with_cancel(
                &archive_for_extract,
                &extracted_for_task,
                Some(cancel_for_extract.as_ref()),
            )
        })
        .await
        .map_err(|error| format!("Java Runtime 解压任务失败：{error}"))??;
        if cancel.load(Ordering::SeqCst) {
            return Err("Java Runtime 安装已取消".to_string());
        }

        let extracted_java = find_java_executable(&extracted)?;
        let runtime_root = extracted_java
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| "解压后的 Java Runtime 目录结构异常".to_string())?
            .to_path_buf();
        let canonical_extracted = fs::canonicalize(&extracted)
            .map_err(|error| format!("校验 Java 临时目录失败：{error}"))?;
        let canonical_runtime_root = fs::canonicalize(&runtime_root)
            .map_err(|error| format!("校验 Java Runtime 根目录失败：{error}"))?;
        if !canonical_runtime_root.starts_with(&canonical_extracted) {
            return Err("Java Runtime 解压目录越界".to_string());
        }
        let extracted_probe = inspect_resolved_executable(
            &canonical_runtime_root
                .join("bin")
                .join(java_executable_name()),
            true,
            "downloaded",
        )?;
        if extracted_probe.major_version != major_version {
            return Err(format!(
                "下载的 Java Runtime 主版本不匹配：需要 {major_version}，实际 {}",
                extracted_probe.major_version
            ));
        }
        if cancel.load(Ordering::SeqCst) {
            return Err("Java Runtime 安装已取消".to_string());
        }

        let ready = staging.join("ready");
        fs::rename(&canonical_runtime_root, &ready)
            .map_err(|error| format!("准备 Adoptium Java Runtime 提交目录失败：{error}"))?;
        let metadata = ManagedRuntimeMetadata {
            schema_version: MANAGED_RUNTIME_SCHEMA_VERSION,
            provider: "adoptium".to_string(),
            component: String::new(),
            version: extracted_probe.version.clone(),
            major_version: extracted_probe.major_version,
            architecture: extracted_probe.architecture.clone(),
            manifest_sha1: String::new(),
            installed_at: now_millis() as u64,
        };
        write_runtime_metadata(&ready, &metadata)?;
        if cancel.load(Ordering::SeqCst) {
            return Err("Java Runtime 安装已取消".to_string());
        }
        let mut installed =
            commit_staged_runtime(&self.managed_root, &ready, target, major_version)?;
        installed.provider = "adoptium".to_string();
        installed.component.clear();

        progress(JavaProgress {
            major_version,
            stage: "ready".to_string(),
            message: format!(
                "Java {} 独立运行时已安装并验证（{}）",
                installed.version, package.release_name
            ),
            downloaded_bytes: package.size,
            total_bytes: package.size,
        });
        Ok(installed)
    }

    pub fn add_local_runtime(&self, raw_path: &str) -> Result<ManagedJava, String> {
        let raw = raw_path.trim();
        if raw.is_empty() {
            return Err("请选择 Java 可执行文件".to_string());
        }
        if raw.len() > 2048 {
            return Err("Java 路径过长".to_string());
        }
        let mut runtime = Self::inspect_executable(Path::new(raw))
            .map_err(|error| format!("本地 Java 不可用：{error}"))?;
        if let Ok(managed_root) = fs::canonicalize(&self.managed_root) {
            if runtime.executable.starts_with(managed_root) {
                return Err("该 Java Runtime 已由 LUMEN 管理，无需重复添加".to_string());
            }
        }
        let mut records = self.load_local_runtime_records()?;
        let key = normalized_path_key(&runtime.executable);
        if !records
            .iter()
            .any(|record| normalized_path_key(Path::new(&record.executable)) == key)
        {
            records.push(LocalRuntimeRecord {
                executable: runtime.executable.to_string_lossy().to_string(),
                added_at: now_millis() as u64,
            });
            self.save_local_runtime_records(&records)?;
        }
        runtime.managed = false;
        runtime.source = "local".to_string();
        runtime.provider = "local".to_string();
        runtime.component = official_component_for_major(runtime.major_version)
            .unwrap_or_default()
            .to_string();
        Ok(runtime)
    }

    pub fn remove_runtime(
        &self,
        instances: &[ManagedInstance],
        executable: &Path,
    ) -> Result<Vec<ManagedJava>, String> {
        if self
            .operation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .running
        {
            return Err("Java Runtime 安装任务正在进行，请等待完成或取消后再删除".to_string());
        }
        let runtimes = self.list_runtimes()?;
        let key = normalized_path_key(executable);
        let target = runtimes
            .iter()
            .find(|runtime| normalized_path_key(&runtime.executable) == key)
            .cloned()
            .ok_or_else(|| "未找到要删除的 Java Runtime".to_string())?;

        if !target.managed {
            if target.source != "local" {
                return Err("系统检测到的 Java 不属于 LUMEN，不能在此删除".to_string());
            }
            let runtime_root = runtime_root_for_executable(&target.executable);
            let references = instances
                .iter()
                .filter(|instance| {
                    instance_uses_runtime(instance, &runtime_root, &target.executable)
                })
                .map(|instance| instance.name.clone())
                .collect::<Vec<_>>();
            if !references.is_empty() {
                return Err(format!(
                    "该本地 Java 正被实例使用：{}。请先为这些实例切换 Runtime",
                    references.join("、")
                ));
            }
            self.remove_local_registration(&target.executable)?;
            return self.list_runtimes();
        }

        let runtime_dir = self
            .managed_runtime_directories()?
            .into_iter()
            .find(|directory| {
                path_key_within(
                    &normalized_path_key(&target.executable),
                    &normalized_path_key(directory),
                )
            })
            .ok_or_else(|| "Java Runtime 目录不在 LUMEN 管理范围内".to_string())?;
        let references = instances
            .iter()
            .filter(|instance| instance_uses_runtime(instance, &runtime_dir, &target.executable))
            .map(|instance| instance.name.clone())
            .collect::<Vec<_>>();
        if !references.is_empty() {
            return Err(format!(
                "该 Java Runtime 正被实例使用：{}。请先为这些实例切换 Runtime",
                references.join("、")
            ));
        }
        remove_managed_directory(&self.managed_root, &runtime_dir)?;
        let _ = self.remove_local_registration(&target.executable);
        self.list_runtimes()
    }

    pub fn current_install_job(&self) -> Option<JavaInstallJob> {
        self.operation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .job
            .clone()
    }

    pub fn start_install(
        &self,
        app: Option<AppHandle>,
        major_version: u32,
    ) -> Result<JavaInstallJob, String> {
        if !(8..=99).contains(&major_version) {
            return Err("Java 主版本不受支持，请选择 8 到 99 之间的版本".to_string());
        }
        let job_id = format!(
            "java-{}-{}-{}",
            major_version,
            now_millis(),
            NEXT_JAVA_JOB_ID.fetch_add(1, Ordering::Relaxed)
        );
        let component = official_component_for_major(major_version).map(str::to_string);
        let initial = JavaInstallJob {
            job_id: job_id.clone(),
            major_version,
            component: component.clone(),
            stage: "resolving".to_string(),
            message: format!("正在准备 Java {major_version} Runtime…"),
            downloaded_bytes: 0,
            total_bytes: 0,
            percent: 0.0,
            error: None,
            updated_at: now_millis() as u64,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut operation = self
                .operation
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if operation.running {
                return Err("已有 Java Runtime 安装任务正在进行，请等待完成或先取消".to_string());
            }
            operation.running = true;
            operation.cancel = Some(cancel.clone());
            operation.job = Some(initial.clone());
        }

        let manager = self.clone();
        let app_for_task = app.clone();
        let job_for_task = initial.clone();
        tauri::async_runtime::spawn(async move {
            let progress_manager = manager.clone();
            let progress_app = app_for_task.clone();
            let progress_job = job_for_task.clone();
            let progress: JavaProgressCallback = Arc::new(move |progress| {
                let mut operation = progress_manager
                    .operation
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let Some(job) = operation.job.as_mut() else {
                    return;
                };
                if job.job_id != progress_job.job_id {
                    return;
                }
                if job.stage == "cancelling" {
                    return;
                }
                job.stage = progress.stage;
                job.message = progress.message;
                job.downloaded_bytes = progress.downloaded_bytes;
                job.total_bytes = progress.total_bytes;
                job.percent = if progress.total_bytes > 0 {
                    (progress.downloaded_bytes as f64 / progress.total_bytes as f64 * 100.0)
                        .clamp(0.0, 100.0)
                } else {
                    job.percent
                };
                job.updated_at = now_millis() as u64;
                let snapshot = job.clone();
                drop(operation);
                if let Some(app) = progress_app.as_ref() {
                    let _ = app.emit(JAVA_INSTALL_PROGRESS_EVENT, snapshot);
                }
            });

            let _operation = manager.operation_lock.lock().await;
            let result = manager
                .install_managed_runtime(major_version, component, cancel.clone(), progress)
                .await;
            drop(_operation);
            let cancelled = cancel.load(Ordering::SeqCst);
            let mut operation = manager
                .operation
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            operation.running = false;
            operation.cancel = None;
            if let Some(job) = operation.job.as_mut() {
                if job.job_id == job_for_task.job_id {
                    match result {
                        Ok(runtime) => {
                            job.stage = "completed".to_string();
                            job.message =
                                format!("Java {} Runtime 已安装并通过验证", runtime.major_version);
                            job.error = None;
                            job.downloaded_bytes = job.total_bytes;
                            job.percent = 100.0;
                        }
                        Err(_error) if cancelled => {
                            job.stage = "cancelled".to_string();
                            job.message = "Java Runtime 安装已取消，临时文件已清理".to_string();
                            job.error = None;
                        }
                        Err(error) => {
                            job.stage = "failed".to_string();
                            job.message = "Java Runtime 安装失败".to_string();
                            job.error = Some(error);
                        }
                    }
                    job.updated_at = now_millis() as u64;
                }
            }
            let snapshot = operation.job.clone();
            drop(operation);
            if let (Some(app), Some(snapshot)) = (app_for_task.as_ref(), snapshot) {
                let _ = app.emit(JAVA_INSTALL_PROGRESS_EVENT, snapshot);
            }
        });
        Ok(initial)
    }

    pub fn cancel_install(
        &self,
        app: Option<&AppHandle>,
        job_id: &str,
    ) -> Result<JavaInstallJob, String> {
        let snapshot = {
            let mut operation = self
                .operation
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if operation
                .job
                .as_ref()
                .is_none_or(|job| job.job_id != job_id)
            {
                return Err("Java Runtime 安装任务不存在或已经结束".to_string());
            }
            if !operation.running {
                return Err("Java Runtime 安装任务已经结束".to_string());
            }
            if operation
                .job
                .as_ref()
                .is_some_and(|job| job.stage == "cancelling")
            {
                return Err("Java Runtime 安装任务正在取消".to_string());
            }
            if let Some(cancel) = operation.cancel.as_ref() {
                cancel.store(true, Ordering::SeqCst);
            }
            let job = operation
                .job
                .as_mut()
                .ok_or_else(|| "当前没有正在进行的 Java Runtime 安装任务".to_string())?;
            job.stage = "cancelling".to_string();
            job.message = "正在取消 Java Runtime 安装并清理临时文件…".to_string();
            job.updated_at = now_millis() as u64;
            job.clone()
        };
        if let Some(app) = app {
            let _ = app.emit(JAVA_INSTALL_PROGRESS_EVENT, snapshot.clone());
        }
        Ok(snapshot)
    }

    fn managed_runtime_directories(&self) -> Result<Vec<PathBuf>, String> {
        if !self.managed_root.is_dir() {
            return Ok(Vec::new());
        }
        let mut directories = Vec::new();
        for entry in fs::read_dir(&self.managed_root)
            .map_err(|error| format!("读取 Java 管理目录失败：{error}"))?
        {
            let entry = entry.map_err(|error| format!("读取 Java Runtime 条目失败：{error}"))?;
            let file_type = entry
                .file_type()
                .map_err(|error| format!("读取 Java Runtime 文件类型失败：{error}"))?;
            if !file_type.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with('.') {
                directories.push(entry.path());
            }
        }
        directories.sort();
        Ok(directories)
    }

    fn cleanup_stale_staging(&self) {
        let Ok(entries) = fs::read_dir(&self.managed_root) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(".java-install-")
                && entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false)
            {
                let _ = remove_managed_directory(&self.managed_root, &entry.path());
                continue;
            }
            if let Some(remainder) = name.strip_prefix(".java-replace-") {
                if !entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
                    continue;
                }
                let Some((target_name, _)) = remainder.rsplit_once("--") else {
                    continue;
                };
                let valid_target = target_name.ends_with("-win-x64")
                    && (target_name.starts_with("mojang-") || target_name.starts_with("temurin-"))
                    && !target_name.contains(['/', '\\']);
                if !valid_target {
                    continue;
                }
                let target = self.managed_root.join(target_name);
                if target.exists() {
                    let _ = remove_managed_directory(&self.managed_root, &entry.path());
                } else {
                    let _ = fs::rename(entry.path(), target);
                }
            }
        }
    }

    fn enrich_managed_runtime(&self, runtime: &mut ManagedJava) {
        let root = runtime.executable.parent().and_then(Path::parent);
        let folder_name = root
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let metadata = root.and_then(|directory| read_runtime_metadata(directory).ok());
        runtime.provider = metadata
            .as_ref()
            .map(|metadata| metadata.provider.clone())
            .filter(|provider| !provider.is_empty())
            .unwrap_or_else(|| {
                if folder_name.starts_with("mojang-") {
                    "mojang".to_string()
                } else if folder_name.starts_with("temurin-") {
                    "adoptium".to_string()
                } else {
                    "unknown".to_string()
                }
            });
        runtime.component = metadata
            .map(|metadata| metadata.component)
            .filter(|component| !component.is_empty())
            .unwrap_or_else(|| {
                official_component_for_major(runtime.major_version)
                    .unwrap_or_default()
                    .to_string()
            });
    }

    fn local_registry_path(&self) -> PathBuf {
        self.managed_root.join(LOCAL_RUNTIME_REGISTRY_FILE)
    }

    fn load_local_runtime_records(&self) -> Result<Vec<LocalRuntimeRecord>, String> {
        let path = self.local_registry_path();
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let bytes = fs::read(&path).map_err(|error| format!("读取本地 Java 记录失败：{error}"))?;
        let registry: LocalRuntimeRegistry =
            serde_json::from_slice(&bytes).map_err(|_| "本地 Java 记录文件损坏".to_string())?;
        if registry.schema_version != LOCAL_RUNTIME_SCHEMA_VERSION {
            return Err("本地 Java 记录版本不受支持".to_string());
        }
        if registry.runtimes.len() > 256 {
            return Err("本地 Java 记录数量异常".to_string());
        }
        for record in &registry.runtimes {
            if record.executable.is_empty()
                || record.executable.len() > 2048
                || record.executable.chars().any(char::is_control)
                || record.added_at == 0
            {
                return Err("本地 Java 记录包含无效字段".to_string());
            }
        }
        Ok(registry.runtimes)
    }

    fn save_local_runtime_records(&self, records: &[LocalRuntimeRecord]) -> Result<(), String> {
        fs::create_dir_all(&self.managed_root)
            .map_err(|error| format!("创建 Java 管理目录失败：{error}"))?;
        let registry = LocalRuntimeRegistry {
            schema_version: LOCAL_RUNTIME_SCHEMA_VERSION,
            runtimes: records.to_vec(),
        };
        write_atomic_json(&self.local_registry_path(), &registry)
    }

    fn remove_local_registration(&self, executable: &Path) -> Result<(), String> {
        let key = normalized_path_key(executable);
        let mut records = self.load_local_runtime_records()?;
        let before = records.len();
        records.retain(|record| normalized_path_key(Path::new(&record.executable)) != key);
        if records.len() != before {
            self.save_local_runtime_records(&records)?;
        }
        Ok(())
    }

    async fn fetch_adoptium_package(
        &self,
        major_version: u32,
        cancel: &Arc<AtomicBool>,
    ) -> Result<AdoptiumPackage, String> {
        let url = format!(
            "https://api.adoptium.net/v3/assets/latest/{major_version}/hotspot?architecture=x64&image_type=jre&os=windows&vendor=eclipse"
        );
        let mut last_error = String::new();
        for attempt in 0..DOWNLOAD_ATTEMPTS {
            if cancel.load(Ordering::SeqCst) {
                return Err("Java Runtime 下载已取消".to_string());
            }
            let response = match self.client.get(&url).send().await {
                Ok(response) => response,
                Err(_) => {
                    last_error = "无法连接 Eclipse Adoptium 服务".to_string();
                    if attempt + 1 < DOWNLOAD_ATTEMPTS {
                        tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
                    }
                    continue;
                }
            };
            let status = response.status();
            if !status.is_success() {
                last_error = format!("Eclipse Adoptium 返回 HTTP {}", status.as_u16());
                if attempt + 1 < DOWNLOAD_ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
                }
                continue;
            }
            let assets = match response.json::<Vec<AdoptiumAsset>>().await {
                Ok(assets) => assets,
                Err(_) => {
                    last_error = "Eclipse Adoptium 返回的运行时元数据格式异常".to_string();
                    if attempt + 1 < DOWNLOAD_ATTEMPTS {
                        tokio::time::sleep(Duration::from_millis(500 * (attempt as u64 + 1))).await;
                    }
                    continue;
                }
            };
            let package = assets.into_iter().find_map(|asset| {
                let package = asset.binary?.package?;
                (!package.link.is_empty() && package.size > 0).then_some(AdoptiumPackage {
                    link: package.link,
                    checksum: package.checksum,
                    size: package.size,
                    release_name: asset
                        .release_name
                        .unwrap_or_else(|| format!("Temurin {major_version}")),
                })
            });
            if let Some(package) = package {
                return Ok(package);
            }
            last_error = format!("没有找到适用于 Windows x64 的 Java {major_version} JRE");
        }
        Err(last_error)
    }

    async fn download_package_with_retries(
        &self,
        major_version: u32,
        package: &AdoptiumPackage,
        checksum: &str,
        destination: &Path,
        progress: &JavaProgressCallback,
        cancel: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        let mut last_error = String::new();
        for attempt in 0..DOWNLOAD_ATTEMPTS {
            if cancel.load(Ordering::SeqCst) {
                let _ = tokio::fs::remove_file(destination).await;
                return Err("Java Runtime 下载已取消".to_string());
            }
            let _ = tokio::fs::remove_file(destination).await;
            match self
                .download_package_once(
                    major_version,
                    package,
                    checksum,
                    destination,
                    progress,
                    cancel,
                )
                .await
            {
                Ok(()) => return Ok(()),
                Err(error) => {
                    let _ = tokio::fs::remove_file(destination).await;
                    if cancel.load(Ordering::SeqCst) {
                        return Err("Java Runtime 下载已取消".to_string());
                    }
                    last_error = error;
                    if attempt + 1 < DOWNLOAD_ATTEMPTS {
                        tokio::time::sleep(Duration::from_millis(600 * (attempt as u64 + 1))).await;
                    }
                }
            }
        }
        Err(format!(
            "下载 Java {major_version} Runtime 失败：{last_error}"
        ))
    }

    async fn download_package_once(
        &self,
        major_version: u32,
        package: &AdoptiumPackage,
        checksum: &str,
        destination: &Path,
        progress: &JavaProgressCallback,
        cancel: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        if cancel.load(Ordering::SeqCst) {
            return Err("Java Runtime 下载已取消".to_string());
        }
        let response = self
            .client
            .get(&package.link)
            .send()
            .await
            .map_err(|_| "无法连接 Java Runtime 下载服务器".to_string())?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("Java Runtime 下载返回 HTTP {}", status.as_u16()));
        }
        let mut file = tokio::fs::File::create(destination)
            .await
            .map_err(|error| format!("创建 Java 下载文件失败：{error}"))?;
        let mut stream = response.bytes_stream();
        let mut hasher = Sha256::new();
        let mut downloaded = 0_u64;
        let mut last_report = Instant::now();
        let mut last_bytes = 0_u64;

        progress(JavaProgress {
            major_version,
            stage: "downloading".to_string(),
            message: format!(
                "正在下载 Java {major_version} Runtime（{:.1} MB）…",
                package.size as f64 / 1_048_576.0
            ),
            downloaded_bytes: 0,
            total_bytes: package.size,
        });

        while let Some(chunk) = stream.next().await {
            if cancel.load(Ordering::SeqCst) {
                drop(file);
                return Err("Java Runtime 下载已取消".to_string());
            }
            let chunk = chunk.map_err(|_| "Java Runtime 下载连接中断".to_string())?;
            downloaded = downloaded
                .checked_add(chunk.len() as u64)
                .ok_or_else(|| "Java Runtime 下载大小溢出".to_string())?;
            if downloaded > package.size {
                return Err("Java Runtime 下载内容超过官方元数据声明大小".to_string());
            }
            file.write_all(&chunk)
                .await
                .map_err(|error| format!("写入 Java Runtime 下载失败：{error}"))?;
            hasher.update(&chunk);
            if last_report.elapsed() >= Duration::from_millis(220)
                || downloaded.saturating_sub(last_bytes) >= 4 * 1024 * 1024
                || downloaded == package.size
            {
                progress(JavaProgress {
                    major_version,
                    stage: "downloading".to_string(),
                    message: format!(
                        "正在下载 Java {major_version} Runtime（{:.1} / {:.1} MB）…",
                        downloaded as f64 / 1_048_576.0,
                        package.size as f64 / 1_048_576.0
                    ),
                    downloaded_bytes: downloaded,
                    total_bytes: package.size,
                });
                last_report = Instant::now();
                last_bytes = downloaded;
            }
        }
        file.flush()
            .await
            .map_err(|error| format!("刷新 Java Runtime 下载文件失败：{error}"))?;
        file.sync_all()
            .await
            .map_err(|error| format!("同步 Java Runtime 下载文件失败：{error}"))?;
        drop(file);

        if downloaded != package.size {
            return Err(format!(
                "Java Runtime 下载不完整：期望 {} 字节，实际 {} 字节",
                package.size, downloaded
            ));
        }
        let actual = format!("{:x}", hasher.finalize());
        if actual != checksum {
            return Err("Java Runtime 压缩包 SHA-256 校验失败".to_string());
        }
        progress(JavaProgress {
            major_version,
            stage: "verifying".to_string(),
            message: format!("Java {major_version} Runtime SHA-256 校验通过…"),
            downloaded_bytes: downloaded,
            total_bytes: package.size,
        });
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
struct AdoptiumAsset {
    binary: Option<AdoptiumBinary>,
    release_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct AdoptiumBinary {
    package: Option<AdoptiumPackageMetadata>,
}

#[derive(Debug, Deserialize)]
struct AdoptiumPackageMetadata {
    link: String,
    checksum: String,
    size: u64,
}

#[derive(Debug)]
struct AdoptiumPackage {
    link: String,
    checksum: String,
    size: u64,
    release_name: String,
}

#[derive(Debug)]
struct PreparedMojangRuntime {
    directories: Vec<PathBuf>,
    tasks: Vec<FileTask>,
    total_bytes: u64,
}

fn official_component_for_major(major_version: u32) -> Option<&'static str> {
    match major_version {
        8 => Some("jre-legacy"),
        16 => Some("java-runtime-alpha"),
        17 => Some("java-runtime-gamma"),
        21 => Some("java-runtime-delta"),
        25 => Some("java-runtime-epsilon"),
        _ => None,
    }
}

fn validate_runtime_component(component: &str) -> Result<(), String> {
    let valid = !component.is_empty()
        && component.len() <= 128
        && !component.starts_with('.')
        && !component.ends_with('.')
        && component
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    if valid {
        Ok(())
    } else {
        Err("Mojang Java Runtime 组件名称无效".to_string())
    }
}

fn matching_release_name(entry: &MojangRuntimeIndexEntry) -> String {
    entry
        .version
        .as_ref()
        .and_then(|version| version.name.as_deref())
        .map(str::trim)
        .filter(|name| !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control))
        .unwrap_or("官方 Java Runtime")
        .to_string()
}

fn map_download_error(context: &str, error: DownloadError) -> String {
    match error {
        DownloadError::Cancelled => "Java Runtime 下载已取消".to_string(),
        DownloadError::Stopped => "Java Runtime 下载已停止".to_string(),
        DownloadError::TimedOut(message) => format!("{context} 超时：{message}"),
        DownloadError::Failed(message) => format!("{context}：{message}"),
    }
}

fn validate_mojang_url(
    url: &str,
    expected_host: &str,
    expected_prefix: &str,
) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed != url
        || trimmed.is_empty()
        || trimmed.len() > 2048
        || trimmed
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err("Mojang Java Runtime 下载地址格式无效".to_string());
    }
    let parsed =
        reqwest::Url::parse(trimmed).map_err(|_| "Mojang Java Runtime 下载地址无效".to_string())?;
    if parsed.scheme() != "https"
        || parsed
            .host_str()
            .is_none_or(|host| !host.eq_ignore_ascii_case(expected_host))
        || parsed.port().is_some_and(|port| port != 443)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !parsed.path().starts_with(expected_prefix)
    {
        return Err("Java Runtime 下载地址不属于受信任的 Mojang 官方域名".to_string());
    }
    Ok(())
}

fn prepare_mojang_runtime_files(
    manifest: &MojangComponentManifest,
    staging: &Path,
) -> Result<PreparedMojangRuntime, String> {
    if manifest.files.is_empty() || manifest.files.len() > MAX_ARCHIVE_ENTRIES {
        return Err("Mojang Java Runtime 清单文件数量异常".to_string());
    }

    let mut entries = HashMap::<String, String>::new();
    let mut prepared = PreparedMojangRuntime {
        directories: Vec::new(),
        tasks: Vec::new(),
        total_bytes: 0,
    };

    for (raw_path, entry) in &manifest.files {
        let relative = safe_runtime_relative_path(raw_path)?;
        if relative.components().count() > 32 {
            return Err("Mojang Java Runtime 清单路径层级过深".to_string());
        }
        let key = runtime_relative_key(&relative)?;
        if entries.insert(key.clone(), entry.kind.clone()).is_some() {
            return Err(format!(
                "Mojang Java Runtime 清单包含仅大小写不同的重复路径：{raw_path}"
            ));
        }
        match entry.kind.as_str() {
            "directory" => {
                prepared.directories.push(staging.join(relative));
            }
            "file" => {
                let raw = entry
                    .downloads
                    .as_ref()
                    .and_then(|downloads| downloads.raw.as_ref())
                    .ok_or_else(|| {
                        format!("Mojang Java Runtime 清单文件缺少原始下载信息：{raw_path}")
                    })?;
                validate_mojang_url(&raw.url, "piston-data.mojang.com", "/v1/objects/")?;
                let sha1 = normalize_sha1(&raw.sha1)?;
                if raw.size > MAX_RUNTIME_ARCHIVE_BYTES {
                    return Err("Mojang Java Runtime 单个文件大小超出安全限制".to_string());
                }
                prepared.total_bytes = prepared
                    .total_bytes
                    .checked_add(raw.size)
                    .filter(|total| *total <= MAX_RUNTIME_ARCHIVE_BYTES)
                    .ok_or_else(|| "Mojang Java Runtime 总下载大小超出安全限制".to_string())?;
                if key == "bin/java.exe" && !entry.executable {
                    return Err("Mojang Java Runtime 清单将 java.exe 标记为不可执行".to_string());
                }
                prepared.tasks.push(FileTask {
                    kind: FileKind::Library,
                    label: format!("Java Runtime 文件 {raw_path}"),
                    url: raw.url.clone(),
                    sha1,
                    size: raw.size,
                    destination: staging.join(relative),
                });
            }
            other => {
                return Err(format!(
                    "Mojang Java Runtime 清单包含不支持的文件类型：{other}"
                ));
            }
        }
    }

    for key in entries.keys() {
        let mut ancestor = key.as_str();
        while let Some((parent, _)) = ancestor.rsplit_once('/') {
            if entries
                .get(parent)
                .is_some_and(|kind| kind.as_str() != "directory")
            {
                return Err(format!(
                    "Mojang Java Runtime 清单存在文件与目录冲突：{parent}"
                ));
            }
            ancestor = parent;
        }
    }
    if entries
        .get("bin/java.exe")
        .is_none_or(|kind| kind.as_str() != "file")
    {
        return Err("Mojang Java Runtime 清单缺少 Windows java.exe".to_string());
    }
    Ok(prepared)
}

fn runtime_relative_key(relative: &Path) -> Result<String, String> {
    let mut components = Vec::new();
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return Err("Mojang Java Runtime 清单路径无效".to_string());
        };
        let part = part
            .to_str()
            .ok_or_else(|| "Mojang Java Runtime 清单路径包含无效编码".to_string())?;
        components.push(part.to_lowercase());
    }
    if components.is_empty() {
        return Err("Mojang Java Runtime 清单包含空路径".to_string());
    }
    Ok(components.join("/"))
}

fn safe_runtime_relative_path(raw: &str) -> Result<PathBuf, String> {
    if raw.trim() != raw {
        return Err("Mojang Java Runtime 清单路径包含首尾空白".to_string());
    }
    let relative = safe_relative_path(raw)?;
    for component in relative.components() {
        let Component::Normal(part) = component else {
            return Err("Mojang Java Runtime 清单路径无效".to_string());
        };
        let name = part
            .to_str()
            .ok_or_else(|| "Mojang Java Runtime 清单路径编码无效".to_string())?;
        if name.ends_with('.') || name.ends_with(' ') {
            return Err("Mojang Java Runtime 清单路径包含 Windows 非法结尾".to_string());
        }
        let stem = name
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches(' ')
            .to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || stem
                .strip_prefix("COM")
                .or_else(|| stem.strip_prefix("LPT"))
                .is_some_and(|suffix| {
                    suffix.len() == 1 && matches!(suffix.as_bytes().first(), Some(b'1'..=b'9'))
                });
        if reserved {
            return Err("Mojang Java Runtime 清单路径使用 Windows 保留设备名".to_string());
        }
    }
    Ok(relative)
}

fn runtime_metadata_path(runtime_root: &Path) -> PathBuf {
    runtime_root.join(RUNTIME_METADATA_FILE)
}

fn read_runtime_metadata(runtime_root: &Path) -> Result<ManagedRuntimeMetadata, String> {
    let path = runtime_metadata_path(runtime_root);
    let metadata =
        fs::metadata(&path).map_err(|error| format!("读取 Java Runtime 元数据失败：{error}"))?;
    if metadata.len() == 0 || metadata.len() > 64 * 1024 {
        return Err("Java Runtime 元数据大小异常".to_string());
    }
    let bytes =
        fs::read(&path).map_err(|error| format!("读取 Java Runtime 元数据失败：{error}"))?;
    let value: ManagedRuntimeMetadata =
        serde_json::from_slice(&bytes).map_err(|_| "Java Runtime 元数据格式损坏".to_string())?;
    if value.schema_version != MANAGED_RUNTIME_SCHEMA_VERSION {
        return Err("Java Runtime 元数据版本不受支持".to_string());
    }
    if !matches!(value.provider.as_str(), "mojang" | "adoptium")
        || !(8..=99).contains(&value.major_version)
        || value.version.is_empty()
        || value.version.len() > 128
        || value.version.chars().any(char::is_control)
        || value.architecture != "x64"
        || value.installed_at == 0
    {
        return Err("Java Runtime 元数据字段无效".to_string());
    }
    if value.provider == "mojang" {
        validate_runtime_component(&value.component)?;
        normalize_sha1(&value.manifest_sha1)?;
    }
    Ok(value)
}

fn write_runtime_metadata(
    runtime_root: &Path,
    metadata: &ManagedRuntimeMetadata,
) -> Result<(), String> {
    write_atomic_json(&runtime_metadata_path(runtime_root), metadata)
}

fn unavailable_managed_runtime(
    directory: &Path,
    metadata: Option<&ManagedRuntimeMetadata>,
    error: String,
) -> ManagedJava {
    let folder_name = directory
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let provider = metadata
        .map(|value| value.provider.clone())
        .or_else(|| {
            folder_name
                .starts_with("mojang-")
                .then(|| "mojang".to_string())
        })
        .or_else(|| {
            folder_name
                .starts_with("temurin-")
                .then(|| "adoptium".to_string())
        })
        .unwrap_or_else(|| "unknown".to_string());
    let major_version = metadata
        .map(|value| value.major_version)
        .unwrap_or_default();
    ManagedJava {
        executable: directory.join("bin").join(java_executable_name()),
        version: metadata
            .map(|value| value.version.clone())
            .unwrap_or_else(|| "不可用".to_string()),
        major_version,
        architecture: metadata
            .map(|value| value.architecture.clone())
            .unwrap_or_else(|| "x64".to_string()),
        vendor: "LUMEN".to_string(),
        managed: true,
        source: "managed".to_string(),
        component: metadata
            .map(|value| value.component.clone())
            .filter(|component| !component.is_empty())
            .unwrap_or_else(|| {
                official_component_for_major(major_version)
                    .unwrap_or_default()
                    .to_string()
            }),
        provider,
        available: false,
        error: Some(error),
    }
}

fn unavailable_local_runtime(executable: &Path, error: String) -> ManagedJava {
    ManagedJava {
        executable: executable.to_path_buf(),
        version: "不可用".to_string(),
        major_version: 0,
        architecture: "x64".to_string(),
        vendor: "本地 Java".to_string(),
        managed: false,
        source: "local".to_string(),
        provider: "local".to_string(),
        component: String::new(),
        available: false,
        error: Some(error),
    }
}

fn commit_staged_runtime(
    managed_root: &Path,
    staging: &Path,
    target: &Path,
    major_version: u32,
) -> Result<ManagedJava, String> {
    let canonical_root = fs::canonicalize(managed_root)
        .map_err(|error| format!("校验 Java 管理目录失败：{error}"))?;
    let canonical_staging = fs::canonicalize(staging)
        .map_err(|error| format!("校验 Java 临时安装目录失败：{error}"))?;
    if !canonical_staging.starts_with(&canonical_root) {
        return Err("Java Runtime 临时目录超出 LUMEN 管理范围".to_string());
    }
    let target_name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "Java Runtime 目标目录名称无效".to_string())?;
    if target.parent() != Some(managed_root)
        || !target_name.ends_with("-win-x64")
        || !(target_name.starts_with("mojang-") || target_name.starts_with("temurin-"))
        || target_name.contains(['/', '\\'])
    {
        return Err("Java Runtime 目标目录超出 LUMEN 管理范围".to_string());
    }
    if target.exists() && !target.is_dir() {
        return Err("Java Runtime 目标路径被非目录文件占用".to_string());
    }

    let backup = managed_root.join(format!(
        ".java-replace-{target_name}--{}-{}",
        std::process::id(),
        now_millis()
    ));
    if backup.exists() {
        remove_managed_directory(managed_root, &backup)?;
    }
    let had_target = target.exists();
    if had_target {
        fs::rename(target, &backup)
            .map_err(|error| format!("备份旧 Java Runtime 失败：{error}"))?;
    }
    if let Err(error) = fs::rename(staging, target) {
        if had_target {
            let _ = fs::rename(&backup, target);
        }
        return Err(format!("提交新 Java Runtime 失败：{error}"));
    }

    let executable = target.join("bin").join(java_executable_name());
    let installed = match inspect_resolved_executable(&executable, true, "managed") {
        Ok(runtime) if runtime.major_version == major_version => Ok(runtime),
        Ok(runtime) => Err(format!(
            "提交后的 Java Runtime 主版本不匹配：需要 {major_version}，实际 {}",
            runtime.major_version
        )),
        Err(error) => Err(format!("提交后的 Java Runtime 无法运行：{error}")),
    };
    match installed {
        Ok(runtime) => {
            if had_target {
                let _ = remove_managed_directory(managed_root, &backup);
            }
            Ok(runtime)
        }
        Err(error) => {
            let _ = remove_managed_directory(managed_root, target);
            if had_target {
                let _ = fs::rename(&backup, target);
            }
            Err(error)
        }
    }
}

fn instance_uses_runtime(
    instance: &ManagedInstance,
    runtime_root: &Path,
    executable: &Path,
) -> bool {
    let configured = instance.java_path.trim();
    if configured.is_empty() {
        return false;
    }
    let configured_key = normalized_path_key(Path::new(configured));
    let executable_key = normalized_path_key(executable);
    let root_key = normalized_path_key(runtime_root);
    configured_key == executable_key || path_key_within(&configured_key, &root_key)
}

fn path_key_within(path_key: &str, root_key: &str) -> bool {
    path_key == root_key
        || path_key
            .strip_prefix(root_key)
            .is_some_and(|suffix| suffix.starts_with('\\') || suffix.starts_with('/'))
}

fn runtime_root_for_executable(executable: &Path) -> PathBuf {
    let Some(bin_directory) = executable.parent() else {
        return executable.to_path_buf();
    };
    if bin_directory
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("bin"))
    {
        bin_directory
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| bin_directory.to_path_buf())
    } else {
        bin_directory.to_path_buf()
    }
}

#[derive(Debug)]
struct ProbeOutput {
    success: bool,
    stdout: String,
    stderr: String,
}

#[derive(Debug)]
struct ProbeInfo {
    version: String,
    major_version: u32,
    architecture: String,
    vendor: String,
}

fn inspect_resolved_executable(
    executable: &Path,
    managed: bool,
    source: &str,
) -> Result<ManagedJava, String> {
    let output = run_java_probe(executable)?;
    let combined = format!("{}\n{}", output.stdout, output.stderr);
    if !output.success {
        return Err("Java 版本检测命令返回失败状态".to_string());
    }
    let info = parse_java_probe_output(&combined)?;
    let provider = match source {
        "system" => "system",
        "local" => "local",
        "custom" => "custom",
        _ => "unknown",
    };
    Ok(ManagedJava {
        executable: executable.to_path_buf(),
        version: info.version,
        major_version: info.major_version,
        architecture: info.architecture,
        vendor: info.vendor,
        managed,
        source: source.to_string(),
        provider: provider.to_string(),
        component: String::new(),
        available: true,
        error: None,
    })
}

fn run_java_probe(executable: &Path) -> Result<ProbeOutput, String> {
    let mut command = Command::new(executable);
    command
        .arg("-XshowSettings:properties")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法执行 {}：{error}", executable.display()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法读取 Java 标准输出".to_string())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "无法读取 Java 标准错误".to_string())?;
    let stdout_reader = thread::spawn(move || read_all(stdout));
    let stderr_reader = thread::spawn(move || read_all(stderr));
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() <= PROBE_TIMEOUT => {
                thread::sleep(Duration::from_millis(20));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err("Java 版本检测超时".to_string());
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_reader.join();
                let _ = stderr_reader.join();
                return Err(format!("等待 Java 版本检测失败：{error}"));
            }
        }
    };
    let stdout = stdout_reader
        .join()
        .map_err(|_| "读取 Java 标准输出线程异常".to_string())??;
    let stderr = stderr_reader
        .join()
        .map_err(|_| "读取 Java 标准错误线程异常".to_string())??;
    Ok(ProbeOutput {
        success: status.success(),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

fn read_all<R: Read>(mut reader: R) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| format!("读取 Java 输出失败：{error}"))?;
    Ok(bytes)
}

fn parse_java_probe_output(output: &str) -> Result<ProbeInfo, String> {
    let mut properties = std::collections::HashMap::new();
    for line in output.lines() {
        let trimmed = line.trim();
        let Some((key, value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !key.contains('.') {
            continue;
        }
        properties
            .entry(key.to_string())
            .or_insert_with(|| value.trim().to_string());
    }

    let specification = properties
        .get("java.specification.version")
        .map(String::as_str);
    let version = properties
        .get("java.version")
        .or_else(|| properties.get("java.runtime.version"))
        .or_else(|| properties.get("java.specification.version"))
        .cloned()
        .ok_or_else(|| "Java 输出中缺少版本信息".to_string())?;
    let major_version = specification
        .and_then(parse_java_major)
        .or_else(|| parse_java_major(&version))
        .ok_or_else(|| "无法解析 Java 主版本".to_string())?;
    let raw_arch = properties
        .get("os.arch")
        .map(String::as_str)
        .ok_or_else(|| "Java 输出中缺少系统架构信息".to_string())?;
    let architecture = normalize_architecture(raw_arch)?;
    if let Some(model) = properties.get("sun.arch.data.model") {
        if model.trim() != "64" {
            return Err(format!(
                "仅支持 64 位 Java Runtime，当前数据模型为 {}",
                model.trim()
            ));
        }
    }
    if architecture != "x64" {
        return Err(format!(
            "仅支持 Windows x64 Java Runtime，当前架构为 {architecture}"
        ));
    }
    let vendor = properties
        .get("java.vendor")
        .or_else(|| properties.get("java.vendor.version"))
        .cloned()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Unknown".to_string());
    Ok(ProbeInfo {
        version,
        major_version,
        architecture,
        vendor,
    })
}

fn parse_java_major(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let modern = trimmed.strip_prefix("1.").unwrap_or(trimmed);
    let digits: String = modern
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    if digits.is_empty() {
        return None;
    }
    digits.parse::<u32>().ok().filter(|major| *major > 0)
}

fn normalize_architecture(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "amd64" | "x86_64" | "x64" => Ok("x64".to_string()),
        "aarch64" | "arm64" => Ok("arm64".to_string()),
        "x86" | "i386" | "i486" | "i586" | "i686" => Ok("x86".to_string()),
        "" => Err("Java Runtime 架构信息为空".to_string()),
        other => Err(format!("不支持的 Java Runtime 架构：{other}")),
    }
}

fn required_major_from_release_time(release_time: &str) -> Option<u32> {
    let trimmed = release_time.trim();
    if trimmed.len() < 10 {
        return None;
    }
    let date = &trimmed[..10];
    if !date.as_bytes()[0..4].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let major = if date >= "2026-01-01" {
        25
    } else if date >= "2024-04-23" {
        21
    } else if date >= "2021-11-30" {
        17
    } else if date >= "2021-06-08" {
        16
    } else {
        8
    };
    Some(major)
}

fn required_major_from_version_id(version_id: &str) -> u32 {
    let lower = version_id.trim().to_ascii_lowercase();
    if lower.starts_with('a') || lower.starts_with('b') {
        return 8;
    }
    if let Some(rest) = lower.strip_prefix("1.") {
        let mut parts = rest.split(|character: char| !character.is_ascii_digit());
        let minor = parts.next().and_then(|value| value.parse::<u32>().ok());
        let patch = parts
            .next()
            .and_then(|value| (!value.is_empty()).then(|| value.parse::<u32>().ok()))
            .flatten()
            .unwrap_or(0);
        if let Some(minor) = minor {
            return match minor {
                0..=16 => 8,
                17 => 16,
                18..=19 => 17,
                20 if patch < 5 => 17,
                20 => 21,
                _ => 21,
            };
        }
    }
    let leading = lower
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect::<String>();
    if leading.parse::<u32>().is_ok_and(|major| major >= 26) {
        return 25;
    }
    21
}

fn resolve_java_executable(raw: &Path) -> Result<PathBuf, String> {
    if raw.as_os_str().is_empty() {
        return Err("Java 路径为空".to_string());
    }
    let mut candidates = Vec::new();
    if raw.is_dir() {
        candidates.push(raw.join("bin").join(java_executable_name()));
        candidates.push(raw.join(java_executable_name()));
        #[cfg(not(windows))]
        candidates.push(raw.join("bin").join("java"));
    } else {
        let raw_name = raw
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if raw_name.eq_ignore_ascii_case("javaw.exe") {
            if let Some(parent) = raw.parent() {
                candidates.push(parent.join("java.exe"));
            }
        }
        candidates.push(raw.to_path_buf());
    }

    for candidate in candidates {
        let metadata = match fs::metadata(&candidate) {
            Ok(metadata) if metadata.is_file() => metadata,
            _ => continue,
        };
        let _ = metadata;
        let name = candidate
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let recognized = if cfg!(windows) {
            name.eq_ignore_ascii_case("java.exe")
        } else {
            name == "java"
        };
        if !recognized {
            return Err(format!(
                "Java 路径必须指向 {}（当前为 {}）",
                java_executable_name(),
                candidate.display()
            ));
        }
        return fs::canonicalize(&candidate)
            .map_err(|error| format!("无法解析 Java 路径 {}：{error}", candidate.display()));
    }
    Err(format!("找不到有效的 Java 可执行文件：{}", raw.display()))
}

fn java_executable_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

fn system_java_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |path: PathBuf| {
        if path.is_file() && seen.insert(normalized_path_key(&path)) {
            candidates.push(path);
        }
    };

    if let Some(java_home) = std::env::var_os("JAVA_HOME") {
        let root = PathBuf::from(java_home);
        push(root.join("bin").join(java_executable_name()));
        push(root.join(java_executable_name()));
    }
    if let Some(path) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&path) {
            push(directory.join(java_executable_name()));
            push(directory.join("bin").join(java_executable_name()));
        }
    }

    if cfg!(windows) {
        let mut roots = Vec::new();
        if let Some(program_files) = std::env::var_os("ProgramFiles") {
            let base = PathBuf::from(program_files);
            for vendor in [
                "Java",
                "Eclipse Adoptium",
                "AdoptOpenJDK",
                "Microsoft",
                "Zulu",
                "BellSoft",
                "Amazon Corretto",
                r"Android\Android Studio\jbr",
            ] {
                roots.push(base.join(vendor));
            }
        }
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
            roots.push(
                PathBuf::from(local_app_data)
                    .join("Programs")
                    .join("Eclipse Adoptium"),
            );
        }
        for root in roots {
            if !root.is_dir() {
                continue;
            }
            for executable in collect_java_executables(&root, 5) {
                push(executable);
            }
        }
    }
    candidates
}

fn collect_java_executables(root: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0_usize)];
    let mut visited = 0_usize;
    while let Some((directory, depth)) = stack.pop() {
        if depth > max_depth || visited > 2_000 {
            continue;
        }
        visited += 1;
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        let mut children = Vec::new();
        for entry in entries.flatten() {
            children.push(entry);
        }
        children.sort_by_key(|entry| entry.path());
        for entry in children.into_iter().rev() {
            let path = entry.path();
            let file_type = match entry.file_type() {
                Ok(file_type) => file_type,
                Err(_) => continue,
            };
            if file_type.is_dir() {
                if path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with(".java-install-"))
                {
                    continue;
                }
                stack.push((path, depth + 1));
            } else if file_type.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case(java_executable_name()))
            {
                found.push(path);
            }
        }
    }
    found.sort_by_key(|path| {
        (
            path.components().count(),
            path.to_string_lossy().to_ascii_lowercase(),
        )
    });
    found
}

fn normalized_path_key(path: &Path) -> String {
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| {
        path.parent()
            .filter(|parent| parent.exists())
            .and_then(|parent| fs::canonicalize(parent).ok())
            .and_then(|parent| path.file_name().map(|name| parent.join(name)))
            .unwrap_or_else(|| path.to_path_buf())
    });
    let raw = resolved.to_string_lossy();
    let without_verbatim = if let Some(rest) = raw.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = raw.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    if cfg!(windows) {
        without_verbatim.to_ascii_lowercase()
    } else {
        without_verbatim
    }
}

fn validate_download_link(link: &str) -> Result<(), String> {
    let url = reqwest::Url::parse(link)
        .map_err(|_| "Adoptium 返回的 Java Runtime 下载地址无效".to_string())?;
    if url.scheme() != "https" {
        return Err("拒绝通过非 HTTPS 地址下载 Java Runtime".to_string());
    }
    let host = url
        .host_str()
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| "Java Runtime 下载地址缺少主机名".to_string())?;
    let allowed = host == "github.com"
        || host.ends_with(".github.com")
        || host == "api.adoptium.net"
        || host.ends_with(".adoptium.net");
    if !allowed {
        return Err("Java Runtime 下载地址不属于受信任的 Adoptium 分发域名".to_string());
    }
    Ok(())
}

fn normalize_sha256(raw: &str) -> Result<String, String> {
    let value = raw.trim().to_ascii_lowercase();
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Adoptium 返回的 SHA-256 校验值无效".to_string());
    }
    Ok(value)
}

#[cfg(test)]
fn extract_zip_safely(archive_path: &Path, target_dir: &Path) -> Result<(), String> {
    extract_zip_safely_controlled(archive_path, target_dir, || false)
}

fn extract_zip_safely_with_cancel(
    archive_path: &Path,
    target_dir: &Path,
    cancelled: Option<&AtomicBool>,
) -> Result<(), String> {
    extract_zip_safely_controlled(archive_path, target_dir, || {
        cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed))
    })
}

fn extract_zip_safely_controlled<F>(
    archive_path: &Path,
    target_dir: &Path,
    mut is_cancelled: F,
) -> Result<(), String>
where
    F: FnMut() -> bool,
{
    if is_cancelled() {
        return Err("Java Runtime 解压已取消".to_string());
    }
    fs::create_dir_all(target_dir)
        .map_err(|error| format!("创建 Java Runtime 解压目录失败：{error}"))?;
    let file = File::open(archive_path)
        .map_err(|error| format!("打开 Java Runtime 压缩包失败：{error}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("解析 Java Runtime ZIP 失败：{error}"))?;
    archive
        .validate_header_consistency()
        .map_err(|error| format!("Java Runtime ZIP 头信息不一致：{error}"))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err("Java Runtime 压缩包条目数量异常".to_string());
    }
    let mut total_extracted = 0_u64;

    for index in 0..archive.len() {
        if is_cancelled() {
            return Err("Java Runtime 解压已取消".to_string());
        }
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取 Java Runtime 压缩条目失败：{error}"))?;
        let raw_name = entry
            .name()
            .map_err(|error| format!("读取 Java Runtime 压缩条目名称失败：{error}"))?
            .to_string();
        if raw_name.is_empty() {
            continue;
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170_000 == 0o120_000)
        {
            return Err("Java Runtime 压缩包包含不允许的符号链接".to_string());
        }
        let normalized_name = raw_name.replace('\\', "/");
        if normalized_name.ends_with('/') {
            continue;
        }
        let relative = safe_zip_path(&normalized_name)?;
        let declared_size = entry.size();
        total_extracted = total_extracted
            .checked_add(declared_size)
            .filter(|total| *total <= MAX_EXTRACTED_BYTES)
            .ok_or_else(|| "Java Runtime 解压后大小超出限制".to_string())?;
        let destination = target_dir.join(relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("创建 Java Runtime 子目录失败：{error}"))?;
        }
        let mut output = File::create(&destination)
            .map_err(|error| format!("创建 Java Runtime 文件失败：{error}"))?;
        let mut written = 0_u64;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            if is_cancelled() {
                drop(output);
                let _ = fs::remove_file(&destination);
                return Err("Java Runtime 解压已取消".to_string());
            }
            let read = entry
                .read(&mut buffer)
                .map_err(|error| format!("读取 Java Runtime 压缩条目失败：{error}"))?;
            if read == 0 {
                break;
            }
            written = written.saturating_add(read as u64);
            if written > declared_size {
                return Err("Java Runtime 压缩条目实际大小超过声明值".to_string());
            }
            output
                .write_all(&buffer[..read])
                .map_err(|error| format!("写入 Java Runtime 文件失败：{error}"))?;
        }
        if written != declared_size {
            return Err("Java Runtime 压缩条目解压不完整".to_string());
        }
        output
            .flush()
            .map_err(|error| format!("刷新 Java Runtime 文件失败：{error}"))?;
    }
    Ok(())
}

fn safe_zip_path(raw_name: &str) -> Result<PathBuf, String> {
    if raw_name.starts_with('/') || raw_name.contains('\0') {
        return Err("Java Runtime 压缩包包含非法绝对路径".to_string());
    }
    let path = Path::new(raw_name);
    let mut safe = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => safe.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err("Java Runtime 压缩包包含目录穿越路径".to_string());
            }
        }
    }
    if safe.as_os_str().is_empty() {
        return Err("Java Runtime 压缩包包含空路径".to_string());
    }
    Ok(safe)
}

fn find_java_executable(root: &Path) -> Result<PathBuf, String> {
    let candidates = collect_java_executables(root, 6);
    candidates
        .into_iter()
        .next()
        .ok_or_else(|| "解压后的 Java Runtime 中找不到 java 可执行文件".to_string())
}

fn remove_managed_directory(managed_root: &Path, target: &Path) -> Result<(), String> {
    if !target.exists() {
        return Ok(());
    }
    fs::create_dir_all(managed_root).map_err(|error| format!("创建 Java 管理目录失败：{error}"))?;
    let canonical_root = fs::canonicalize(managed_root)
        .map_err(|error| format!("校验 Java 管理目录失败：{error}"))?;
    let canonical_target =
        fs::canonicalize(target).map_err(|error| format!("校验 Java Runtime 目录失败：{error}"))?;
    if canonical_target == canonical_root || !canonical_target.starts_with(&canonical_root) {
        return Err("拒绝清理 Java 管理目录之外的路径".to_string());
    }
    fs::remove_dir_all(&canonical_target)
        .map_err(|error| format!("清理旧 Java Runtime 失败：{error}"))
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "lumen-java-tests-{label}-{}-{}",
                std::process::id(),
                now_millis()
            ));
            fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn probe_fixture(
        specification: &str,
        version: &str,
        vendor: &str,
        architecture: &str,
    ) -> String {
        format!(
            "Property settings:\n    java.home = C:\\Program Files\\Java\n    java.specification.version = {specification}\n    java.vendor = {vendor}\n    java.version = {version}\n    os.arch = {architecture}\n    sun.arch.data.model = 64\n"
        )
    }

    #[test]
    fn parses_java_8_17_21_and_25_probe_output() {
        let java_8 = parse_java_probe_output(&probe_fixture(
            "1.8",
            "1.8.0_514",
            "Eclipse Adoptium",
            "amd64",
        ))
        .unwrap();
        assert_eq!(java_8.major_version, 8);
        assert_eq!(java_8.version, "1.8.0_514");
        assert_eq!(java_8.architecture, "x64");
        assert_eq!(java_8.vendor, "Eclipse Adoptium");

        for (spec, version, expected) in [
            ("17", "17.0.12", 17_u32),
            ("21", "21.0.13.1", 21_u32),
            ("25", "25-ea", 25_u32),
        ] {
            let parsed =
                parse_java_probe_output(&probe_fixture(spec, version, "Eclipse Adoptium", "amd64"))
                    .unwrap();
            assert_eq!(parsed.major_version, expected);
            assert_eq!(parsed.version, version);
        }
    }

    #[test]
    fn rejects_32_bit_and_unrecognized_java_output() {
        let x86 = probe_fixture("1.8", "1.8.0_402", "Oracle", "x86")
            .replace("sun.arch.data.model = 64", "sun.arch.data.model = 32");
        assert!(parse_java_probe_output(&x86).unwrap_err().contains("64 位"));

        let arm = probe_fixture("21", "21.0.1", "Adoptium", "aarch64");
        assert!(parse_java_probe_output(&arm)
            .unwrap_err()
            .contains("Windows x64"));

        assert!(parse_java_probe_output("not a java runtime").is_err());
    }

    #[test]
    fn parses_major_versions_from_common_formats() {
        assert_eq!(parse_java_major("1.8.0_514"), Some(8));
        assert_eq!(parse_java_major("1.8"), Some(8));
        assert_eq!(parse_java_major("17.0.12"), Some(17));
        assert_eq!(parse_java_major("21.0.13.1+2-LTS"), Some(21));
        assert_eq!(parse_java_major("25-ea"), Some(25));
        assert_eq!(parse_java_major("unknown"), None);
    }

    #[test]
    fn required_major_uses_manifest_then_release_time_and_version_fallback() {
        assert_eq!(
            JavaManager::required_major(&json!({"javaVersion": {"majorVersion": 21}}), "ignored"),
            21
        );
        assert_eq!(
            JavaManager::required_major(
                &json!({"releaseTime": "2013-04-25T23:45:00+08:00"}),
                "custom"
            ),
            8
        );
        assert_eq!(
            JavaManager::required_major(&json!({"releaseTime": "2021-07-06T12:00:00Z"}), "custom"),
            16
        );
        assert_eq!(
            JavaManager::required_major(&json!({"releaseTime": "2022-01-01T00:00:00Z"}), "custom"),
            17
        );
        assert_eq!(
            JavaManager::required_major(&json!({"releaseTime": "2024-05-01T00:00:00Z"}), "custom"),
            21
        );
        assert_eq!(
            JavaManager::required_major(&json!({"releaseTime": "2026-04-01T00:00:00Z"}), "custom"),
            25
        );
        assert_eq!(required_major_from_version_id("1.5.2"), 8);
        assert_eq!(required_major_from_version_id("1.17.1"), 16);
        assert_eq!(required_major_from_version_id("1.20.4"), 17);
        assert_eq!(required_major_from_version_id("1.20.5"), 21);
        assert_eq!(required_major_from_version_id("1.21.1"), 21);
        assert_eq!(required_major_from_version_id("26.4.1"), 25);
        assert_eq!(required_major_from_version_id("b1.7.3"), 8);
    }

    #[test]
    fn resolves_custom_java_home_and_rejects_unrelated_files() {
        let root = TempDir::new("custom-path");
        let java_home = root.path.join("jdk-21");
        let executable = java_home.join("bin").join(java_executable_name());
        fs::create_dir_all(executable.parent().unwrap()).unwrap();
        fs::write(&executable, b"placeholder").unwrap();

        assert_eq!(
            resolve_java_executable(&java_home).unwrap(),
            fs::canonicalize(&executable).unwrap()
        );
        assert_eq!(
            resolve_java_executable(&executable).unwrap(),
            fs::canonicalize(&executable).unwrap()
        );

        let unrelated = root.path.join("not-java.exe");
        fs::write(&unrelated, b"placeholder").unwrap();
        assert!(resolve_java_executable(&unrelated).is_err());
        assert!(resolve_java_executable(&root.path.join("missing")).is_err());
        assert!(JavaManager::inspect_executable(&root.path.join("missing"))
            .unwrap_err()
            .contains("找不到"));
    }

    #[test]
    fn safe_zip_extraction_accepts_runtime_layout_and_blocks_traversal() {
        let root = TempDir::new("zip");
        let archive_path = root.path.join("runtime.zip");
        let file = File::create(&archive_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer
            .start_file("jdk-21-jre/bin/java.exe", options)
            .unwrap();
        writer.write_all(b"runtime").unwrap();
        writer.finish().unwrap();

        let output = root.path.join("extracted");
        extract_zip_safely(&archive_path, &output).unwrap();
        assert_eq!(
            fs::read(output.join("jdk-21-jre/bin/java.exe")).unwrap(),
            b"runtime"
        );
        assert!(find_java_executable(&output).is_ok());

        let malicious_path = root.path.join("malicious.zip");
        let file = File::create(&malicious_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer.start_file("../escape.txt", options).unwrap();
        writer.write_all(b"unsafe").unwrap();
        writer.finish().unwrap();
        let malicious_output = root.path.join("malicious-out");
        assert!(extract_zip_safely(&malicious_path, &malicious_output)
            .unwrap_err()
            .contains("目录穿越"));
        assert!(!root.path.join("escape.txt").exists());

        let link_path = root.path.join("symlink.zip");
        let file = File::create(&link_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        writer
            .add_symlink("bin/link", "../outside", options)
            .unwrap();
        writer.finish().unwrap();
        let link_output = root.path.join("symlink-out");
        assert!(extract_zip_safely(&link_path, &link_output)
            .unwrap_err()
            .contains("符号链接"));
    }

    #[test]
    fn cancelled_zip_extraction_stops_mid_entry_and_cleans_install_staging() {
        let root = TempDir::new("zip-cancel");
        let archive_path = root.path.join("runtime.zip");
        let file = File::create(&archive_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer
            .start_file("jdk-21-jre/bin/java.exe", options)
            .unwrap();
        writer.write_all(&vec![b'a'; 1024 * 1024]).unwrap();
        writer.finish().unwrap();

        let staging = root.path.join(".java-install-test");
        let extracted = staging.join("extracted");
        let checks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let checks_for_extract = checks.clone();
        let error = extract_zip_safely_controlled(&archive_path, &extracted, move || {
            checks_for_extract.fetch_add(1, Ordering::SeqCst) + 1 >= 4
        })
        .expect_err("Java extraction should stop after the first copied chunk");
        assert!(error.contains("解压已取消"));
        assert!(checks.load(Ordering::SeqCst) >= 4);
        assert!(!extracted.join("jdk-21-jre/bin/java.exe").exists());

        remove_managed_directory(&root.path, &staging).unwrap();
        assert!(!staging.exists());
    }

    #[test]
    fn validates_download_urls_and_sha256() {
        assert!(validate_download_link(
            "https://github.com/adoptium/temurin21-binaries/releases/download/file.zip"
        )
        .is_ok());
        assert!(validate_download_link(
            "https://api.adoptium.net/v3/binary/latest/21/ga/windows/x64/jre/hotspot/normal/eclipse"
        )
        .is_ok());
        assert!(validate_download_link("http://github.com/file.zip").is_err());
        assert!(validate_download_link("https://example.com/file.zip").is_err());
        assert!(normalize_sha256(
            "E15EE1E54A5A3B38027A09CEDFA87BC3348D7DD3CE50866DD3D9671D7FFFC6C1"
        )
        .is_ok());
        assert!(normalize_sha256("not-a-checksum").is_err());
    }

    #[test]
    fn managed_root_is_scoped_under_app_data() {
        let root = TempDir::new("manager");
        let manager = JavaManager::new(root.path.clone());
        assert_eq!(
            manager.managed_root(),
            root.path.join("shared").join("java")
        );
    }

    fn runtime_file(size: u64, url: &str) -> Value {
        json!({
            "type": "file",
            "executable": true,
            "downloads": {
                "raw": {
                    "sha1": "a".repeat(40),
                    "size": size,
                    "url": url
                }
            }
        })
    }

    fn valid_runtime_manifest() -> Value {
        json!({
            "files": {
                "bin": { "type": "directory" },
                "bin/java.exe": runtime_file(
                    12,
                    "https://piston-data.mojang.com/v1/objects/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/java.exe"
                ),
                "release": {
                    "type": "file",
                    "executable": false,
                    "downloads": {
                        "raw": {
                            "sha1": "b".repeat(40),
                            "size": 5,
                            "url": "https://piston-data.mojang.com/v1/objects/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/release"
                        }
                    }
                }
            }
        })
    }

    fn test_instance(name: &str, java_path: &str, root: &Path) -> ManagedInstance {
        ManagedInstance {
            id: "test-instance".to_string(),
            name: name.to_string(),
            minecraft_version: "1.21.1".to_string(),
            memory_mb: 4096,
            java_path: java_path.to_string(),
            mod_loader: "vanilla".to_string(),
            mod_loader_version: String::new(),
            game_directory: root.join("game").to_string_lossy().to_string(),
            instance_directory: root.to_string_lossy().to_string(),
            config_path: root.join("instance.json").to_string_lossy().to_string(),
            created_at: 1,
            updated_at: 1,
        }
    }

    #[test]
    fn maps_official_components_and_validates_mojang_urls() {
        assert_eq!(official_component_for_major(8), Some("jre-legacy"));
        assert_eq!(official_component_for_major(17), Some("java-runtime-gamma"));
        assert_eq!(official_component_for_major(21), Some("java-runtime-delta"));
        assert_eq!(
            official_component_for_major(25),
            Some("java-runtime-epsilon")
        );
        assert_eq!(official_component_for_major(19), None);

        validate_mojang_url(
            "https://piston-meta.mojang.com/v1/packages/abc/manifest.json",
            "piston-meta.mojang.com",
            "/v1/packages/",
        )
        .unwrap();
        for invalid in [
            "http://piston-meta.mojang.com/v1/packages/abc/manifest.json",
            "https://piston-meta.mojang.com.evil.test/v1/packages/abc/manifest.json",
            "https://user:pw@piston-meta.mojang.com/v1/packages/abc/manifest.json",
            "https://piston-meta.mojang.com:444/v1/packages/abc/manifest.json",
            "https://piston-meta.mojang.com/v1/packages/abc/manifest.json?redirect=1",
            "https://piston-meta.mojang.com/v1/other/abc/manifest.json",
        ] {
            assert!(
                validate_mojang_url(invalid, "piston-meta.mojang.com", "/v1/packages/").is_err()
            );
        }
    }

    #[test]
    fn prepares_official_runtime_manifest_and_rejects_unsafe_entries() {
        let root = TempDir::new("runtime-manifest");
        let staging = root.path.join("staging");
        fs::create_dir_all(&staging).unwrap();
        let manifest: MojangComponentManifest =
            serde_json::from_value(valid_runtime_manifest()).unwrap();
        let prepared = prepare_mojang_runtime_files(&manifest, &staging).unwrap();
        assert_eq!(prepared.directories, vec![staging.join("bin")]);
        assert_eq!(prepared.tasks.len(), 2);
        assert_eq!(prepared.total_bytes, 17);
        assert!(prepared.tasks.iter().any(|task| {
            task.destination == staging.join("bin").join(java_executable_name()) && task.size == 12
        }));

        let mut duplicate = valid_runtime_manifest();
        duplicate["files"]["bin/Java.exe"] = duplicate["files"]["bin/java.exe"].clone();
        let duplicate: MojangComponentManifest = serde_json::from_value(duplicate).unwrap();
        assert!(prepare_mojang_runtime_files(&duplicate, &staging)
            .unwrap_err()
            .contains("重复路径"));

        for invalid_path in ["../escape.exe", "CON", "bin/name.", "bin/name "] {
            let mut manifest = valid_runtime_manifest();
            manifest["files"][invalid_path] = runtime_file(
                1,
                "https://piston-data.mojang.com/v1/objects/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/x",
            );
            let manifest: MojangComponentManifest = serde_json::from_value(manifest).unwrap();
            assert!(
                prepare_mojang_runtime_files(&manifest, &staging).is_err(),
                "{invalid_path} should be rejected"
            );
        }

        let mut unknown_type = valid_runtime_manifest();
        unknown_type["files"]["link"] = json!({ "type": "symlink" });
        let unknown_type: MojangComponentManifest = serde_json::from_value(unknown_type).unwrap();
        assert!(prepare_mojang_runtime_files(&unknown_type, &staging).is_err());

        let mut missing_raw = valid_runtime_manifest();
        missing_raw["files"]["release"]["downloads"] = json!({});
        let missing_raw: MojangComponentManifest = serde_json::from_value(missing_raw).unwrap();
        assert!(prepare_mojang_runtime_files(&missing_raw, &staging).is_err());

        let mut foreign_url = valid_runtime_manifest();
        foreign_url["files"]["release"]["downloads"]["raw"]["url"] =
            json!("https://example.test/v1/objects/x/release");
        let foreign_url: MojangComponentManifest = serde_json::from_value(foreign_url).unwrap();
        assert!(prepare_mojang_runtime_files(&foreign_url, &staging).is_err());

        let mut conflict = valid_runtime_manifest();
        conflict["files"]["bin/java.exe/child"] = runtime_file(
            1,
            "https://piston-data.mojang.com/v1/objects/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/x",
        );
        let conflict: MojangComponentManifest = serde_json::from_value(conflict).unwrap();
        assert!(prepare_mojang_runtime_files(&conflict, &staging).is_err());

        let mut no_java = valid_runtime_manifest();
        no_java["files"]
            .as_object_mut()
            .unwrap()
            .remove("bin/java.exe");
        let no_java: MojangComponentManifest = serde_json::from_value(no_java).unwrap();
        assert!(prepare_mojang_runtime_files(&no_java, &staging)
            .unwrap_err()
            .contains("java.exe"));
    }

    #[test]
    fn persists_local_runtime_registry_without_touching_java_file() {
        let root = TempDir::new("local-registry");
        let manager = JavaManager::new(root.path.clone());
        let local_java = root.path.join("custom-jdk").join("bin").join("java.exe");
        fs::create_dir_all(local_java.parent().unwrap()).unwrap();
        fs::write(&local_java, b"placeholder").unwrap();
        manager
            .save_local_runtime_records(&[LocalRuntimeRecord {
                executable: local_java.to_string_lossy().to_string(),
                added_at: 123,
            }])
            .unwrap();

        let reloaded = JavaManager::new(root.path.clone());
        let records = reloaded.load_local_runtime_records().unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].executable, local_java.to_string_lossy());
        reloaded.remove_local_registration(&local_java).unwrap();
        assert!(reloaded.load_local_runtime_records().unwrap().is_empty());
        assert!(local_java.is_file());

        fs::write(reloaded.local_registry_path(), b"{broken").unwrap();
        assert!(reloaded.load_local_runtime_records().is_err());
    }

    #[test]
    fn reads_managed_runtime_metadata_and_marks_corrupt_runtime_unavailable() {
        let root = TempDir::new("metadata");
        let manager = JavaManager::new(root.path.clone());
        let runtime = manager
            .managed_root()
            .join("mojang-java-runtime-delta-win-x64");
        fs::create_dir_all(runtime.join("bin")).unwrap();
        let metadata = ManagedRuntimeMetadata {
            schema_version: MANAGED_RUNTIME_SCHEMA_VERSION,
            provider: "mojang".to_string(),
            component: "java-runtime-delta".to_string(),
            version: "21.0.13.1".to_string(),
            major_version: 21,
            architecture: "x64".to_string(),
            manifest_sha1: "a".repeat(40),
            installed_at: 123,
        };
        write_runtime_metadata(&runtime, &metadata).unwrap();
        assert_eq!(read_runtime_metadata(&runtime).unwrap().major_version, 21);

        let runtimes = manager.list_runtimes().unwrap();
        let broken = runtimes
            .iter()
            .find(|candidate| candidate.executable.starts_with(&runtime))
            .expect("corrupt managed runtime should remain visible");
        assert!(!broken.available);
        assert_eq!(broken.provider, "mojang");
        assert_eq!(broken.component, "java-runtime-delta");
        assert_eq!(broken.major_version, 21);
        assert!(broken.error.is_some());
    }

    #[test]
    fn matches_instance_runtime_by_path_components_and_protects_references() {
        let root = TempDir::new("runtime-ref");
        let runtime = root.path.join("runtime-win-x64");
        let similar = root.path.join("runtime-win-x64-old");
        fs::create_dir_all(runtime.join("bin")).unwrap();
        fs::create_dir_all(similar.join("bin")).unwrap();
        let executable = runtime.join("bin").join(java_executable_name());
        let similar_executable = similar.join("bin").join(java_executable_name());
        fs::write(&executable, b"placeholder").unwrap();
        fs::write(&similar_executable, b"placeholder").unwrap();
        let exact = test_instance("精确路径", &executable.to_string_lossy(), &root.path);
        let root_path = test_instance("根目录", &runtime.to_string_lossy(), &root.path);
        let similar_instance = test_instance(
            "相似前缀",
            &similar_executable.to_string_lossy(),
            &root.path,
        );
        assert!(instance_uses_runtime(&exact, &runtime, &executable));
        assert!(instance_uses_runtime(&root_path, &runtime, &executable));
        assert!(!instance_uses_runtime(
            &similar_instance,
            &runtime,
            &executable
        ));

        let manager = JavaManager::new(root.path.clone());
        let managed_runtime = manager
            .managed_root()
            .join("mojang-java-runtime-delta-win-x64");
        fs::create_dir_all(managed_runtime.join("bin")).unwrap();
        let metadata = ManagedRuntimeMetadata {
            schema_version: MANAGED_RUNTIME_SCHEMA_VERSION,
            provider: "mojang".to_string(),
            component: "java-runtime-delta".to_string(),
            version: "21.0.13.1".to_string(),
            major_version: 21,
            architecture: "x64".to_string(),
            manifest_sha1: "a".repeat(40),
            installed_at: 123,
        };
        write_runtime_metadata(&managed_runtime, &metadata).unwrap();
        let managed_executable = managed_runtime.join("bin").join(java_executable_name());
        let using = vec![test_instance(
            "受保护实例",
            &managed_executable.to_string_lossy(),
            &root.path,
        )];
        let error = manager
            .remove_runtime(&using, &managed_executable)
            .unwrap_err();
        assert!(error.contains("受保护实例"));
        assert!(managed_runtime.is_dir());

        let local_java = root.path.join("local-jdk").join("bin").join("java.exe");
        fs::create_dir_all(local_java.parent().unwrap()).unwrap();
        fs::write(&local_java, b"placeholder").unwrap();
        manager
            .save_local_runtime_records(&[LocalRuntimeRecord {
                executable: local_java.to_string_lossy().to_string(),
                added_at: 123,
            }])
            .unwrap();
        let using_local = vec![test_instance(
            "本地受保护实例",
            &local_java.to_string_lossy(),
            &root.path,
        )];
        let local_error = manager
            .remove_runtime(&using_local, &local_java)
            .unwrap_err();
        assert!(local_error.contains("本地受保护实例"));
        assert_eq!(manager.load_local_runtime_records().unwrap().len(), 1);
    }
}
