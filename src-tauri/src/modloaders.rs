use crate::instances::{InstanceManager, ManagedInstance};
use crate::vanilla::download::{
    download_task, fetch_bytes_with_retry, make_client, normalize_sha1, now_millis,
    safe_relative_path, storage_segment, validate_version_id, write_atomic_json, DownloadControl,
    DownloadError, FileKind, FileTask, TaskOutcome,
};
use crate::vanilla::metadata::merge_library_arrays;
use crate::vanilla::VanillaManager;
use futures_util::{stream, StreamExt};
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

pub const FABRIC_PROGRESS_EVENT: &str = "fabric-install-progress";
const FABRIC_META_BASE: &str = "https://meta.fabricmc.net/";
const QUILT_META_BASE: &str = "https://meta.quiltmc.org/";
const DEFAULT_FABRIC_MAVEN: &str = "https://maven.fabricmc.net/";
const DEFAULT_QUILT_MAVEN: &str = "https://maven.quiltmc.org/repository/release/";
const FABRIC_DOWNLOAD_CONCURRENCY: usize = 6;
const ALLOWED_FABRIC_MAVEN_HOSTS: &[&str] = &[
    "maven.fabricmc.net",
    "maven.quiltmc.org",
    "repo.maven.apache.org",
    "repo1.maven.org",
];

#[derive(Debug, Clone, Copy)]
struct LoaderFlavor {
    id: &'static str,
    display_name: &'static str,
    meta_base: &'static str,
    api_version: &'static str,
    default_maven: &'static str,
}

const FABRIC_FLAVOR: LoaderFlavor = LoaderFlavor {
    id: "fabric",
    display_name: "Fabric",
    meta_base: FABRIC_META_BASE,
    api_version: "v2",
    default_maven: DEFAULT_FABRIC_MAVEN,
};

const QUILT_FLAVOR: LoaderFlavor = LoaderFlavor {
    id: "quilt",
    display_name: "Quilt",
    meta_base: QUILT_META_BASE,
    api_version: "v3",
    default_maven: DEFAULT_QUILT_MAVEN,
};

fn loader_flavor(id: &str) -> Result<LoaderFlavor, String> {
    match id.trim() {
        "fabric" => Ok(FABRIC_FLAVOR),
        "quilt" => Ok(QUILT_FLAVOR),
        other => Err(format!(
            "实例配置了不受支持的模组加载器「{other}」；当前仅支持 Fabric 与 Quilt"
        )),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FabricLoaderSummary {
    pub version: String,
    pub stable: bool,
    pub minecraft_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FabricInstallResult {
    pub instance_id: String,
    pub minecraft_version: String,
    pub loader_version: String,
    pub profile_id: String,
    pub main_class: String,
    pub libraries: usize,
    pub launch_json_path: String,
    pub installed_at: u64,
    pub verified_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FabricInstallSnapshot {
    pub instance_id: String,
    pub minecraft_version: String,
    pub loader_version: String,
    pub stage: String,
    pub message: String,
    pub progress: f64,
    pub error: Option<String>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModLoaderState {
    pub loader: String,
    pub requested_version: String,
    pub installed_version: Option<String>,
    pub installed: bool,
    pub launch_json_path: Option<String>,
}

pub struct FabricManager {
    shared_root: PathBuf,
    client: Client,
    operation_lock: tokio::sync::Mutex<()>,
}

struct SelectedCatalogEntry {
    summary: FabricLoaderSummary,
    launcher_meta: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MavenCoordinate {
    group: String,
    artifact: String,
    version: String,
    classifier: Option<String>,
}

impl MavenCoordinate {
    fn parse(raw: &str) -> Result<Self, String> {
        let parts = raw.trim().split(':').collect::<Vec<_>>();
        if !(3..=4).contains(&parts.len()) {
            return Err(format!("无效的 Fabric 库 Maven 坐标：{raw}"));
        }
        let group = parts[0];
        let artifact = parts[1];
        let version = parts[2];
        let classifier = parts.get(3).map(|value| (*value).to_string());
        validate_coordinate_part(group, "group")?;
        validate_coordinate_part(artifact, "artifact")?;
        validate_coordinate_part(version, "version")?;
        if let Some(value) = classifier.as_deref() {
            validate_coordinate_part(value, "classifier")?;
        }
        Ok(Self {
            group: group.to_string(),
            artifact: artifact.to_string(),
            version: version.to_string(),
            classifier,
        })
    }

    fn relative_path(&self) -> String {
        let group_path = self.group.replace('.', "/");
        let suffix = self
            .classifier
            .as_deref()
            .map(|value| format!("-{value}"))
            .unwrap_or_default();
        format!(
            "{group_path}/{}/{}/{}-{}{suffix}.jar",
            self.artifact, self.version, self.artifact, self.version
        )
    }

    fn artifact_url(&self, base: &str) -> Result<String, String> {
        let base = normalize_maven_base(base)?;
        let url = Url::parse(&format!("{base}{}", self.relative_path()))
            .map_err(|error| format!("构造 Fabric 库地址失败：{error}"))?;
        if url.scheme() != "https" {
            return Err("Fabric 库下载地址必须使用 HTTPS".to_string());
        }
        Ok(url.to_string())
    }
}

#[derive(Debug, Clone)]
struct LibraryMetadata {
    sha1: String,
    size: u64,
    url: Option<String>,
}

#[derive(Debug)]
struct PreparedLibrary {
    task: FileTask,
    enriched: Value,
}

impl FabricManager {
    pub fn new(app_data_root: PathBuf) -> Self {
        let client = make_client().unwrap_or_else(|_| Client::new());
        Self {
            shared_root: app_data_root.join("shared").join("vanilla"),
            client,
            operation_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub async fn list_loaders(
        &self,
        minecraft_version: &str,
    ) -> Result<Vec<FabricLoaderSummary>, String> {
        self.list_loaders_for(FABRIC_FLAVOR, minecraft_version)
            .await
    }

    pub async fn list_quilt_loaders(
        &self,
        minecraft_version: &str,
    ) -> Result<Vec<FabricLoaderSummary>, String> {
        self.list_loaders_for(QUILT_FLAVOR, minecraft_version).await
    }

    async fn list_loaders_for(
        &self,
        flavor: LoaderFlavor,
        minecraft_version: &str,
    ) -> Result<Vec<FabricLoaderSummary>, String> {
        let minecraft_version = validate_version_id(minecraft_version)?;
        let cancel = AtomicBool::new(false);
        let catalog = self
            .fetch_catalog(flavor, &minecraft_version, &cancel)
            .await?;
        parse_catalog_summaries(&catalog, flavor, &minecraft_version)
    }

    pub fn loader_state(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
    ) -> Result<ModLoaderState, String> {
        let instance = instances.resolve_instance(instance_id)?;
        if instance.mod_loader == "vanilla" {
            return Ok(ModLoaderState {
                loader: "vanilla".to_string(),
                requested_version: String::new(),
                installed_version: None,
                installed: true,
                launch_json_path: None,
            });
        }
        let flavor = loader_flavor(&instance.mod_loader)?;
        let requested_version = instance.mod_loader_version.trim().to_string();
        let loader_root = Path::new(&instance.game_directory)
            .join("modloaders")
            .join(flavor.id);

        let requested_path = (!requested_version.is_empty())
            .then(|| loader_root.join(storage_segment(&requested_version)));
        let candidate = match requested_path {
            Some(path) => path.exists().then_some(path),
            None => find_installed_loader_directory(&loader_root),
        };

        let Some(directory) = candidate else {
            return Ok(ModLoaderState {
                loader: flavor.id.to_string(),
                requested_version,
                installed_version: None,
                installed: false,
                launch_json_path: None,
            });
        };
        let launch_json_path = directory.join("launch.json");
        let profile_path = directory.join("profile.json");
        let valid = fs::read(&profile_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|profile| {
                validate_profile(&profile, flavor, &instance.minecraft_version).ok()
            })
            .is_some()
            && fs::read(&launch_json_path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .and_then(|launch| {
                    launch
                        .get("mainClass")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .is_some();
        if !valid {
            return Ok(ModLoaderState {
                loader: flavor.id.to_string(),
                requested_version,
                installed_version: None,
                installed: false,
                launch_json_path: None,
            });
        }
        let installed_version = directory
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string);
        Ok(ModLoaderState {
            loader: flavor.id.to_string(),
            requested_version,
            installed_version,
            installed: true,
            launch_json_path: Some(launch_json_path.display().to_string()),
        })
    }

    pub async fn install(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        instance_id: &str,
        loader_version: Option<&str>,
    ) -> Result<FabricInstallResult, String> {
        self.install_internal(
            Some(app),
            instances,
            vanilla,
            instance_id,
            loader_version,
            Arc::new(AtomicBool::new(false)),
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn install_with_cancel(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        instance_id: &str,
        loader_version: Option<&str>,
        cancel: Arc<AtomicBool>,
    ) -> Result<FabricInstallResult, String> {
        self.install_internal(
            Some(app),
            instances,
            vanilla,
            instance_id,
            loader_version,
            cancel,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn install_internal(
        &self,
        app: Option<&AppHandle>,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        instance_id: &str,
        loader_version: Option<&str>,
        cancel: Arc<AtomicBool>,
    ) -> Result<FabricInstallResult, String> {
        let _operation = self.operation_lock.lock().await;
        let instance = instances.resolve_instance(instance_id)?;
        let flavor = loader_flavor(&instance.mod_loader)?;
        let minecraft_version = validate_version_id(&instance.minecraft_version)?;
        let requested = loader_version
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let mut selected_loader = requested.unwrap_or("").to_string();
        emit_progress(
            app,
            &instance,
            &minecraft_version,
            &selected_loader,
            "resolving",
            &format!("正在连接 {} Meta…", flavor.display_name),
            2.0,
            None,
        );

        let outcome = self
            .run_install(
                app,
                instances,
                vanilla,
                &instance,
                flavor,
                &minecraft_version,
                requested,
                &mut selected_loader,
                cancel,
            )
            .await;
        match outcome {
            Ok(result) => {
                emit_progress(
                    app,
                    &instance,
                    &minecraft_version,
                    &result.loader_version,
                    "completed",
                    &format!(
                        "{} Loader {} 已安装并完成 SHA-1 校验",
                        flavor.display_name, result.loader_version
                    ),
                    100.0,
                    None,
                );
                Ok(result)
            }
            Err(error) => {
                emit_progress(
                    app,
                    &instance,
                    &minecraft_version,
                    &selected_loader,
                    "failed",
                    &format!("{} Loader 安装失败", flavor.display_name),
                    0.0,
                    Some(error.clone()),
                );
                Err(error)
            }
        }
    }

    #[cfg(test)]
    pub(crate) async fn install_without_events(
        &self,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        instance_id: &str,
        loader_version: Option<&str>,
    ) -> Result<FabricInstallResult, String> {
        self.install_internal(
            None,
            instances,
            vanilla,
            instance_id,
            loader_version,
            Arc::new(AtomicBool::new(false)),
        )
        .await
    }

    #[cfg(test)]
    pub(crate) async fn install_without_events_and_cancel(
        &self,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        instance_id: &str,
        loader_version: Option<&str>,
        cancel: Arc<AtomicBool>,
    ) -> Result<FabricInstallResult, String> {
        self.install_internal(
            None,
            instances,
            vanilla,
            instance_id,
            loader_version,
            cancel,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_install(
        &self,
        app: Option<&AppHandle>,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        instance: &ManagedInstance,
        flavor: LoaderFlavor,
        minecraft_version: &str,
        requested_loader: Option<&str>,
        selected_loader: &mut String,
        cancel: Arc<AtomicBool>,
    ) -> Result<FabricInstallResult, String> {
        ensure_loader_not_cancelled(&cancel, flavor)?;
        let existing_record = vanilla
            .instance_state(instance)?
            .installed_versions
            .into_iter()
            .find(|version| version.version_id == minecraft_version);
        let vanilla_record = if let Some(record) = existing_record {
            record
        } else {
            emit_progress(
                app,
                instance,
                minecraft_version,
                selected_loader,
                "vanilla",
                &format!("Minecraft {minecraft_version} 尚未安装，正在调用 Vanilla 下载引擎…"),
                6.0,
                None,
            );
            match app {
                Some(app_handle) => {
                    vanilla
                        .install_with_cancel(
                            app_handle,
                            instances,
                            &instance.id,
                            minecraft_version,
                            cancel.clone(),
                        )
                        .await?
                        .installed
                }
                None => {
                    vanilla
                        .install_without_events_and_cancel(
                            instances,
                            &instance.id,
                            minecraft_version,
                            cancel.clone(),
                        )
                        .await?
                        .installed
                }
            }
        };
        ensure_loader_not_cancelled(&cancel, flavor)?;
        let vanilla_root = Path::new(&instance.instance_directory)
            .canonicalize()
            .map_err(|error| format!("无法解析实例目录：{error}"))?;
        let vanilla_json_path = PathBuf::from(&vanilla_record.version_json)
            .canonicalize()
            .map_err(|error| format!("无法读取 Vanilla 版本 JSON：{error}"))?;
        if !vanilla_json_path.starts_with(&vanilla_root) {
            return Err("Vanilla 版本 JSON 路径越出实例目录".to_string());
        }

        emit_progress(
            app,
            instance,
            minecraft_version,
            selected_loader,
            "catalog",
            &format!("正在读取 {} Loader 版本列表…", flavor.display_name),
            18.0,
            None,
        );
        let catalog = self
            .fetch_catalog(flavor, minecraft_version, &cancel)
            .await?;
        ensure_loader_not_cancelled(&cancel, flavor)?;
        let selected = select_catalog_entry(&catalog, flavor, minecraft_version, requested_loader)?;
        *selected_loader = selected.summary.version.clone();
        let loader_version = selected.summary.version.clone();
        emit_progress(
            app,
            instance,
            minecraft_version,
            &loader_version,
            "profile",
            &format!(
                "正在获取 {} Loader {loader_version} 配置…",
                flavor.display_name
            ),
            24.0,
            None,
        );

        let profile_url = meta_url(
            flavor.meta_base,
            &[
                flavor.api_version,
                "versions",
                "loader",
                minecraft_version,
                &loader_version,
                "profile",
                "json",
            ],
        )?;
        let profile = self
            .fetch_json(
                &profile_url,
                &format!("{} Loader profile", flavor.display_name),
                &cancel,
            )
            .await?;
        ensure_loader_not_cancelled(&cancel, flavor)?;
        let profile_id = validate_profile(&profile, flavor, minecraft_version)?;
        let main_class = profile
            .get("mainClass")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{} profile 缺少 mainClass", flavor.display_name))?
            .to_string();
        let profile_libraries = profile
            .get("libraries")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{} profile 缺少 libraries 数组", flavor.display_name))?;
        if profile_libraries.is_empty() {
            return Err(format!(
                "{} profile 的 libraries 为空，拒绝安装",
                flavor.display_name
            ));
        }

        let metadata = catalog_library_metadata(&selected.launcher_meta);
        let mut prepared = Vec::with_capacity(profile_libraries.len());
        for library in profile_libraries {
            ensure_loader_not_cancelled(&cancel, flavor)?;
            prepared.push(
                self.prepare_library(library, &metadata, flavor, &cancel)
                    .await?,
            );
        }
        let tasks = prepared
            .iter()
            .map(|library| library.task.clone())
            .collect::<Vec<_>>();
        let total = tasks.len().max(1);
        let control = DownloadControl::new(cancel.clone());
        let mut pending = stream::iter(tasks)
            .map(|task| {
                let client = self.client.clone();
                let control = control.clone();
                async move { download_task(&client, &task, &control).await }
            })
            .buffer_unordered(FABRIC_DOWNLOAD_CONCURRENCY);
        let mut completed = 0_usize;
        let mut reused = 0_usize;
        while let Some(result) = pending.next().await {
            match result {
                Ok(TaskOutcome::Reused { .. }) => reused += 1,
                Ok(TaskOutcome::Downloaded { .. }) => {}
                Err(DownloadError::Cancelled | DownloadError::Stopped) => {
                    return Err(format!("{} Loader 安装已取消", flavor.display_name))
                }
                Err(DownloadError::TimedOut(message)) => {
                    return Err(format!("下载 {} 依赖超时：{message}", flavor.display_name))
                }
                Err(DownloadError::Failed(message)) => {
                    return Err(format!("下载 {} 依赖失败：{message}", flavor.display_name))
                }
            }
            completed += 1;
            let percent = 28.0 + (completed as f64 / total as f64) * 54.0;
            emit_progress(
                app,
                instance,
                minecraft_version,
                &loader_version,
                "downloading",
                &format!(
                    "正在下载并校验 {} 依赖 · {completed}/{total}",
                    flavor.display_name
                ),
                percent,
                None,
            );
        }
        ensure_loader_not_cancelled(&cancel, flavor)?;

        emit_progress(
            app,
            instance,
            minecraft_version,
            &loader_version,
            "merging",
            &format!("正在合并 Vanilla 与 {} 启动配置…", flavor.display_name),
            86.0,
            None,
        );
        let base_bytes = fs::read(&vanilla_json_path)
            .map_err(|error| format!("读取 Vanilla 版本 JSON 失败：{error}"))?;
        let mut merged: Value = serde_json::from_slice(&base_bytes)
            .map_err(|error| format!("解析 Vanilla 版本 JSON 失败：{error}"))?;
        if merged.get("id").and_then(Value::as_str) != Some(minecraft_version) {
            return Err("Vanilla 版本 JSON ID 与实例配置不一致".to_string());
        }
        let enriched = prepared
            .into_iter()
            .map(|library| library.enriched)
            .collect::<Vec<_>>();
        merge_loader_profile(&mut merged, &profile, flavor, enriched)?;
        ensure_loader_not_cancelled(&cancel, flavor)?;

        let game_directory = Path::new(&instance.game_directory)
            .canonicalize()
            .map_err(|error| format!("无法解析实例游戏目录：{error}"))?;
        let loader_storage = storage_segment(&loader_version);
        let loader_directory = game_directory
            .join("modloaders")
            .join(flavor.id)
            .join(&loader_storage);
        fs::create_dir_all(&loader_directory)
            .map_err(|error| format!("创建 {} 配置目录失败：{error}", flavor.display_name))?;
        let launch_json_path = loader_directory.join("launch.json");
        write_atomic_json(&launch_json_path, &merged)?;
        write_atomic_json(&loader_directory.join("profile.json"), &profile)?;
        ensure_loader_not_cancelled(&cancel, flavor)?;
        instances.set_mod_loader_version(&instance.id, flavor.id, &loader_version)?;

        let now = now_millis();
        let installed_at = fs::metadata(&launch_json_path)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as u64)
            .unwrap_or(now);
        emit_progress(
            app,
            instance,
            minecraft_version,
            &loader_version,
            "verifying",
            &format!(
                "正在验证 {} 启动配置 · 复用 {reused} 个本地依赖",
                flavor.display_name
            ),
            96.0,
            None,
        );
        let _verify: Value = serde_json::from_slice(
            &fs::read(&launch_json_path)
                .map_err(|error| format!("读取 {} 启动配置失败：{error}", flavor.display_name))?,
        )
        .map_err(|error| format!("{} 启动配置写入后无法解析：{error}", flavor.display_name))?;

        Ok(FabricInstallResult {
            instance_id: instance.id.clone(),
            minecraft_version: minecraft_version.to_string(),
            loader_version,
            profile_id,
            main_class,
            libraries: profile_libraries.len(),
            launch_json_path: launch_json_path.display().to_string(),
            installed_at,
            verified_at: now,
        })
    }

    async fn fetch_catalog(
        &self,
        flavor: LoaderFlavor,
        minecraft_version: &str,
        cancel: &AtomicBool,
    ) -> Result<Value, String> {
        let url = meta_url(
            flavor.meta_base,
            &[flavor.api_version, "versions", "loader", minecraft_version],
        )?;
        self.fetch_json(
            &url,
            &format!("{} Loader 版本列表", flavor.display_name),
            cancel,
        )
        .await
    }

    async fn fetch_json(
        &self,
        url: &str,
        label: &str,
        cancel: &AtomicBool,
    ) -> Result<Value, String> {
        let bytes = fetch_bytes_with_retry(&self.client, url, None, cancel)
            .await
            .map_err(|error| format_download_error(&format!("读取 {label}"), error))?;
        serde_json::from_slice(&bytes).map_err(|_| format!("{label} 响应格式异常"))
    }

    async fn prepare_library(
        &self,
        library: &Value,
        metadata: &HashMap<String, LibraryMetadata>,
        flavor: LoaderFlavor,
        cancelled: &AtomicBool,
    ) -> Result<PreparedLibrary, String> {
        let object = library
            .as_object()
            .ok_or_else(|| format!("{} profile 包含无效的 library 项", flavor.display_name))?;
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("{} library 缺少 name", flavor.display_name))?;
        let coordinate = MavenCoordinate::parse(name)?;
        let metadata = metadata.get(name);
        let base_url = object
            .get("url")
            .and_then(Value::as_str)
            .or_else(|| metadata.and_then(|item| item.url.as_deref()))
            .unwrap_or(flavor.default_maven);
        let url = coordinate.artifact_url(base_url)?;
        let sha1 = match object
            .get("sha1")
            .and_then(Value::as_str)
            .or_else(|| metadata.map(|item| item.sha1.as_str()))
        {
            Some(value) => normalize_sha1(value)?,
            None => {
                let sidecar_url = format!("{url}.sha1");
                let bytes = fetch_bytes_with_retry(&self.client, &sidecar_url, None, cancelled)
                    .await
                    .map_err(|error| {
                        format_download_error(
                            &format!("获取 {} 库 SHA-1", flavor.display_name),
                            error,
                        )
                    })?;
                let text = String::from_utf8_lossy(&bytes);
                normalize_sha1(text.split_whitespace().next().unwrap_or_default())?
            }
        };
        let size = object
            .get("size")
            .and_then(Value::as_u64)
            .or_else(|| metadata.map(|item| item.size))
            .unwrap_or(0);
        let relative_path = safe_relative_path(&coordinate.relative_path())?;
        let destination = self.shared_root.join("libraries").join(&relative_path);
        let mut enriched = library.clone();
        let enriched_object = enriched
            .as_object_mut()
            .ok_or_else(|| format!("{} library 无法转换为 JSON 对象", flavor.display_name))?;
        enriched_object.insert(
            "downloads".to_string(),
            json!({
                "artifact": {
                    "path": coordinate.relative_path(),
                    "sha1": sha1,
                    "size": size,
                    "url": url
                }
            }),
        );
        Ok(PreparedLibrary {
            task: FileTask {
                kind: FileKind::Library,
                label: format!("{} 库 {name}", flavor.display_name),
                url,
                sha1,
                size,
                destination,
            },
            enriched,
        })
    }
}

fn parse_catalog_summaries(
    catalog: &Value,
    flavor: LoaderFlavor,
    minecraft_version: &str,
) -> Result<Vec<FabricLoaderSummary>, String> {
    let entries = catalog
        .as_array()
        .ok_or_else(|| format!("{} Loader 版本列表格式异常", flavor.display_name))?;
    let mut result = Vec::new();
    for entry in entries {
        let Some(loader) = entry.get("loader") else {
            continue;
        };
        let Some(version) = loader.get("version").and_then(Value::as_str) else {
            continue;
        };
        let version = match validate_version_id(version) {
            Ok(version) => version,
            Err(_) => continue,
        };
        result.push(FabricLoaderSummary {
            stable: catalog_entry_is_stable(loader, &version),
            version,
            minecraft_version: minecraft_version.to_string(),
        });
    }
    if result.is_empty() {
        return Err(format!(
            "{} Meta 没有 Minecraft {minecraft_version} 可用的 Loader 版本",
            flavor.display_name
        ));
    }
    Ok(result)
}

fn select_catalog_entry(
    catalog: &Value,
    flavor: LoaderFlavor,
    minecraft_version: &str,
    requested: Option<&str>,
) -> Result<SelectedCatalogEntry, String> {
    let entries = catalog
        .as_array()
        .ok_or_else(|| format!("{} Loader 版本列表格式异常", flavor.display_name))?;
    let mut parsed = Vec::new();
    for entry in entries {
        let Some(loader) = entry.get("loader") else {
            continue;
        };
        let Some(version) = loader.get("version").and_then(Value::as_str) else {
            continue;
        };
        let Ok(version) = validate_version_id(version) else {
            continue;
        };
        parsed.push((
            FabricLoaderSummary {
                stable: catalog_entry_is_stable(loader, &version),
                version,
                minecraft_version: minecraft_version.to_string(),
            },
            entry.get("launcherMeta").cloned().unwrap_or(Value::Null),
        ));
    }
    let chosen = if let Some(requested) = requested {
        let requested = validate_version_id(requested)?;
        parsed
            .iter()
            .find(|(summary, _)| summary.version == requested)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "{} Loader {requested} 不存在或不支持 Minecraft {minecraft_version}",
                    flavor.display_name
                )
            })?
    } else {
        parsed
            .iter()
            .find(|(summary, _)| summary.stable)
            .or_else(|| parsed.first())
            .cloned()
            .ok_or_else(|| {
                format!(
                    "{} Meta 没有 Minecraft {minecraft_version} 可用的 Loader 版本",
                    flavor.display_name
                )
            })?
    };
    Ok(SelectedCatalogEntry {
        summary: chosen.0,
        launcher_meta: chosen.1,
    })
}

fn catalog_entry_is_stable(loader: &Value, version: &str) -> bool {
    loader
        .get("stable")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| {
            let lower = version.to_ascii_lowercase();
            !lower.contains("alpha")
                && !lower.contains("beta")
                && !lower.contains("pre")
                && !lower.contains("rc")
        })
}

fn catalog_library_metadata(launcher_meta: &Value) -> HashMap<String, LibraryMetadata> {
    let mut result = HashMap::new();
    for group in ["common", "client"] {
        let Some(items) = launcher_meta
            .get("libraries")
            .and_then(|libraries| libraries.get(group))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for item in items {
            let (Some(name), Some(sha1)) = (
                item.get("name").and_then(Value::as_str),
                item.get("sha1").and_then(Value::as_str),
            ) else {
                continue;
            };
            let Ok(sha1) = normalize_sha1(sha1) else {
                continue;
            };
            result.insert(
                name.to_string(),
                LibraryMetadata {
                    sha1,
                    size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
                    url: item.get("url").and_then(Value::as_str).map(str::to_string),
                },
            );
        }
    }
    result
}

fn validate_profile(
    profile: &Value,
    flavor: LoaderFlavor,
    minecraft_version: &str,
) -> Result<String, String> {
    let object = profile
        .as_object()
        .ok_or_else(|| format!("{} Loader profile 不是 JSON 对象", flavor.display_name))?;
    let profile_id = object
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{} Loader profile 缺少 id", flavor.display_name))?;
    validate_version_id(profile_id)?;
    let inherits_from = object
        .get("inheritsFrom")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{} Loader profile 缺少 inheritsFrom", flavor.display_name))?;
    if inherits_from != minecraft_version {
        return Err(format!(
            "{} profile 对应的 Minecraft 版本不一致：需要 {minecraft_version}，实际 {inherits_from}",
            flavor.display_name
        ));
    }
    let main_class = object
        .get("mainClass")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{} Loader profile 缺少 mainClass", flavor.display_name))?;
    if !main_class
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'$'))
    {
        return Err(format!(
            "{} Loader profile 的 mainClass 包含不安全字符",
            flavor.display_name
        ));
    }
    Ok(profile_id.to_string())
}

fn merge_loader_profile(
    base: &mut Value,
    profile: &Value,
    flavor: LoaderFlavor,
    loader_libraries: Vec<Value>,
) -> Result<(), String> {
    let base_object = base
        .as_object_mut()
        .ok_or_else(|| "Vanilla 版本 JSON 不是对象".to_string())?;
    let profile_object = profile
        .as_object()
        .ok_or_else(|| format!("{} Loader profile 不是对象", flavor.display_name))?;
    let main_class = profile_object
        .get("mainClass")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{} Loader profile 缺少 mainClass", flavor.display_name))?;
    let profile_arguments = profile_object.get("arguments");
    if let Some(arguments) = profile_arguments {
        if base_object.get("arguments").is_some() {
            let base_arguments = base_object
                .get_mut("arguments")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| "Vanilla 版本 JSON 的 arguments 不是对象".to_string())?;
            let profile_arguments = arguments
                .as_object()
                .ok_or_else(|| format!("{} profile 的 arguments 不是对象", flavor.display_name))?;
            for section in ["jvm", "game"] {
                let Some(extra) = profile_arguments.get(section).and_then(Value::as_array) else {
                    continue;
                };
                if extra.is_empty() {
                    continue;
                }
                let target = base_arguments
                    .entry(section.to_string())
                    .or_insert_with(|| Value::Array(Vec::new()))
                    .as_array_mut()
                    .ok_or_else(|| format!("Vanilla 版本 JSON 的 arguments.{section} 不是数组"))?;
                for item in extra {
                    if !target.contains(item) {
                        target.push(item.clone());
                    }
                }
            }
        } else {
            let profile_jvm_nonempty = arguments
                .get("jvm")
                .and_then(Value::as_array)
                .is_some_and(|items| !items.is_empty());
            if profile_jvm_nonempty {
                return Err(format!(
                    "旧版 Vanilla JSON 缺少 arguments.jvm，无法安全合并 {} JVM 参数",
                    flavor.display_name
                ));
            }
        }
    }
    if base_object.get("arguments").is_none() {
        if let Some(tweakers) = profile_object
            .get("launchwrapper")
            .and_then(|value| value.get("tweakers"))
            .and_then(|value| value.get("client"))
            .and_then(Value::as_array)
        {
            let mut legacy = base_object
                .get("minecraftArguments")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            for tweaker in tweakers.iter().filter_map(Value::as_str).filter(|value| {
                !value.is_empty()
                    && value.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'$')
                    })
            }) {
                legacy.push_str(" --tweakClass ");
                legacy.push_str(tweaker);
            }
            base_object.insert("minecraftArguments".to_string(), Value::String(legacy));
        }
    }
    for library in &loader_libraries {
        library
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{} library 缺少 name", flavor.display_name))?;
    }
    let libraries = base_object
        .get("libraries")
        .and_then(Value::as_array)
        .ok_or_else(|| "Vanilla 版本 JSON 缺少 libraries 数组".to_string())?;
    let merged_libraries = merge_library_arrays(libraries, &loader_libraries)?;
    base_object.insert("libraries".to_string(), Value::Array(merged_libraries));
    base_object.insert(
        "mainClass".to_string(),
        Value::String(main_class.to_string()),
    );
    base_object.remove("inheritsFrom");
    Ok(())
}

fn normalize_maven_base(raw: &str) -> Result<String, String> {
    let mut url = Url::parse(raw.trim()).map_err(|_| format!("加载器库 Maven 地址无效：{raw}"))?;
    if url.scheme() != "https" {
        return Err(format!("加载器库 Maven 地址必须使用 HTTPS：{raw}"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| format!("加载器库 Maven 地址缺少主机名：{raw}"))?;
    if !ALLOWED_FABRIC_MAVEN_HOSTS.contains(&host) {
        return Err(format!("加载器库使用了不受信任的 Maven 主机：{host}"));
    }
    url.set_query(None);
    url.set_fragment(None);
    let mut normalized = url.to_string();
    if !normalized.ends_with('/') {
        normalized.push('/');
    }
    Ok(normalized)
}

fn validate_coordinate_part(raw: &str, label: &str) -> Result<(), String> {
    if raw.is_empty()
        || raw.len() > 128
        || raw == "."
        || raw == ".."
        || !raw
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'+' | b'.'))
    {
        return Err(format!("无效的加载器库 {label}：{raw}"));
    }
    Ok(())
}

fn find_installed_loader_directory(root: &Path) -> Option<PathBuf> {
    let mut candidates = fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .filter(|path| path.join("launch.json").is_file() && path.join("profile.json").is_file())
        .collect::<Vec<_>>();
    candidates.sort_by_key(|path| {
        std::cmp::Reverse(
            fs::metadata(path.join("launch.json"))
                .and_then(|metadata| metadata.modified())
                .ok(),
        )
    });
    candidates.into_iter().next()
}

fn meta_url(base: &str, segments: &[&str]) -> Result<String, String> {
    let mut url = Url::parse(base).map_err(|_| "加载器 Meta 基础地址无效".to_string())?;
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| "加载器 Meta 地址无法构造".to_string())?;
        path.pop_if_empty();
        for segment in segments {
            path.push(segment);
        }
    }
    Ok(url.to_string())
}

fn format_download_error(context: &str, error: DownloadError) -> String {
    match error {
        DownloadError::Cancelled | DownloadError::Stopped => format!("{context} 已取消"),
        DownloadError::TimedOut(message) => format!("{context} 超时：{message}"),
        DownloadError::Failed(message) => format!("{context} 失败：{message}"),
    }
}

fn ensure_loader_not_cancelled(cancel: &AtomicBool, flavor: LoaderFlavor) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        Err(format!("{} Loader 安装已取消", flavor.display_name))
    } else {
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_progress(
    app: Option<&AppHandle>,
    instance: &ManagedInstance,
    minecraft_version: &str,
    loader_version: &str,
    stage: &str,
    message: &str,
    progress: f64,
    error: Option<String>,
) {
    let snapshot = FabricInstallSnapshot {
        instance_id: instance.id.clone(),
        minecraft_version: minecraft_version.to_string(),
        loader_version: loader_version.to_string(),
        stage: stage.to_string(),
        message: message.to_string(),
        progress: progress.clamp(0.0, 100.0),
        error,
        updated_at: now_millis(),
    };
    if let Some(app) = app {
        let _ = app.emit(FABRIC_PROGRESS_EVENT, snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instances::InstanceInput;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn catalog() -> Value {
        json!([
            {"loader":{"version":"0.20.1","stable":true},"launcherMeta":{"libraries":{"common":[]}}},
            {"loader":{"version":"0.20.0","stable":false},"launcherMeta":{"libraries":{"common":[]}}},
            {"loader":{"version":"0.19.5","stable":false},"launcherMeta":{"libraries":{"common":[]}}}
        ])
    }

    #[test]
    fn loader_state_requires_a_real_installed_profile() {
        let root = std::env::temp_dir().join(format!(
            "lumen-loader-state-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let instances = InstanceManager::new(root.clone());
        let manager = FabricManager::new(root.clone());
        let input = InstanceInput {
            name: "Loader State Test".to_string(),
            minecraft_version: "1.21.1".to_string(),
            memory_mb: 2048,
            java_path: String::new(),
            mod_loader: "fabric".to_string(),
            mod_loader_version: String::new(),
        };
        let state = instances.create_instance(input.clone()).unwrap();
        let instance = state.instances.first().unwrap().clone();
        assert!(
            !manager
                .loader_state(&instances, &instance.id)
                .unwrap()
                .installed
        );

        let profile_directory = Path::new(&instance.game_directory)
            .join("modloaders")
            .join("fabric")
            .join("0.20.1");
        fs::create_dir_all(&profile_directory).unwrap();
        write_atomic_json(
            &profile_directory.join("profile.json"),
            &json!({
                "id": "fabric-loader-0.20.1-1.21.1",
                "inheritsFrom": "1.21.1",
                "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
                "libraries": []
            }),
        )
        .unwrap();
        write_atomic_json(
            &profile_directory.join("launch.json"),
            &json!({"mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient"}),
        )
        .unwrap();
        let detected = manager.loader_state(&instances, &instance.id).unwrap();
        assert!(detected.installed);
        assert_eq!(detected.installed_version.as_deref(), Some("0.20.1"));

        let mut mismatched = input;
        mismatched.mod_loader_version = "0.19.5".to_string();
        instances
            .update_instance(instance.id.clone(), mismatched)
            .unwrap();
        let missing = manager.loader_state(&instances, &instance.id).unwrap();
        assert!(!missing.installed);
        assert_eq!(missing.requested_version, "0.19.5");

        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn cancelled_loader_install_returns_and_releases_operation_lock() {
        let root = std::env::temp_dir().join(format!(
            "lumen-loader-cancel-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let instances = InstanceManager::new(root.clone());
        let vanilla = VanillaManager::new(root.clone());
        let manager = FabricManager::new(root.clone());
        let created = instances
            .create_instance(InstanceInput {
                name: "Loader Cancel Test".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 2048,
                java_path: String::new(),
                mod_loader: "fabric".to_string(),
                mod_loader_version: String::new(),
            })
            .unwrap();
        let instance_id = created.instances[0].id.clone();

        let cancel = Arc::new(AtomicBool::new(true));
        let error = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            manager.install_without_events_and_cancel(
                &instances,
                &vanilla,
                &instance_id,
                Some("0.20.1"),
                cancel,
            ),
        )
        .await
        .expect("a pre-cancelled install must return immediately")
        .unwrap_err();
        assert!(error.contains("Fabric Loader 安装已取消"));

        let following = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            manager.install_without_events(&instances, &vanilla, "missing-instance", None),
        )
        .await
        .expect("the operation lock must be released after cancellation")
        .unwrap_err();
        assert!(following.contains("不存在"));

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn maven_coordinates_build_safe_artifact_paths_and_urls() {
        let coordinate =
            MavenCoordinate::parse("net.fabricmc:sponge-mixin:0.17.5+mixin.0.8.7").unwrap();
        assert_eq!(
            coordinate.relative_path(),
            "net/fabricmc/sponge-mixin/0.17.5+mixin.0.8.7/sponge-mixin-0.17.5+mixin.0.8.7.jar"
        );
        assert_eq!(
            coordinate.artifact_url(DEFAULT_FABRIC_MAVEN).unwrap(),
            "https://maven.fabricmc.net/net/fabricmc/sponge-mixin/0.17.5+mixin.0.8.7/sponge-mixin-0.17.5+mixin.0.8.7.jar"
        );
        assert!(MavenCoordinate::parse("bad").is_err());
        assert!(MavenCoordinate::parse("a:b:../x").is_err());
        assert!(coordinate
            .artifact_url("https://evil.example/")
            .unwrap_err()
            .contains("不受信任"));
        assert!(coordinate
            .artifact_url("http://maven.fabricmc.net/")
            .unwrap_err()
            .contains("HTTPS"));
    }

    #[test]
    fn catalog_selects_requested_or_latest_stable_loader() {
        let catalog = catalog();
        let summaries = parse_catalog_summaries(&catalog, FABRIC_FLAVOR, "1.21.1").unwrap();
        assert_eq!(summaries[0].version, "0.20.1");
        assert!(summaries[0].stable);
        let latest = select_catalog_entry(&catalog, FABRIC_FLAVOR, "1.21.1", None).unwrap();
        assert_eq!(latest.summary.version, "0.20.1");
        let requested =
            select_catalog_entry(&catalog, FABRIC_FLAVOR, "1.21.1", Some("0.20.0")).unwrap();
        assert_eq!(requested.summary.version, "0.20.0");
        assert!(select_catalog_entry(&catalog, FABRIC_FLAVOR, "1.21.1", Some("9.9.9")).is_err());
    }

    #[test]
    fn quilt_catalog_defaults_to_latest_beta() {
        let catalog = json!([
            {"loader":{"version":"0.20.0-beta.9"},"launcherMeta":{"libraries":{"common":[]}}},
            {"loader":{"version":"0.20.0-beta.8"},"launcherMeta":{"libraries":{"common":[]}}}
        ]);
        let summaries = parse_catalog_summaries(&catalog, QUILT_FLAVOR, "1.21.1").unwrap();
        assert!(!summaries[0].stable);
        let selected = select_catalog_entry(&catalog, QUILT_FLAVOR, "1.21.1", None).unwrap();
        assert_eq!(selected.summary.version, "0.20.0-beta.9");
        assert_eq!(
            meta_url(
                QUILT_FLAVOR.meta_base,
                &["v3", "versions", "loader", "1.21.1"]
            )
            .unwrap(),
            "https://meta.quiltmc.org/v3/versions/loader/1.21.1"
        );
    }

    #[test]
    fn profile_validation_checks_inheritance_and_main_class() {
        let profile = json!({
            "id":"fabric-loader-0.20.1-1.21.1",
            "inheritsFrom":"1.21.1",
            "mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient",
            "libraries":[]
        });
        assert_eq!(
            validate_profile(&profile, FABRIC_FLAVOR, "1.21.1").unwrap(),
            "fabric-loader-0.20.1-1.21.1"
        );
        let mut wrong = profile.clone();
        wrong["inheritsFrom"] = json!("1.20.6");
        assert!(validate_profile(&wrong, FABRIC_FLAVOR, "1.21.1").is_err());
        let mut unsafe_main = profile;
        unsafe_main["mainClass"] = json!("bad;class");
        assert!(validate_profile(&unsafe_main, FABRIC_FLAVOR, "1.21.1").is_err());
    }

    #[test]
    fn merge_replaces_vanilla_libraries_and_appends_arguments() {
        let mut base = json!({
            "id":"1.21.1",
            "type":"release",
            "mainClass":"net.minecraft.client.main.Main",
            "minimumLauncherVersion":21,
            "arguments":{
                "jvm":["-cp","${classpath}"],
                "game":["--username","${auth_player_name}"]
            },
            "libraries":[
                {"name":"org.ow2.asm:asm:9.6","downloads":{"artifact":{"path":"old","sha1":"a","size":1,"url":"x"}}},
                {"name":"org.lwjgl:lwjgl:3.3.3"}
            ]
        });
        let profile = json!({
            "id":"fabric-loader-0.20.1-1.21.1",
            "inheritsFrom":"1.21.1",
            "mainClass":"net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments":{
                "jvm":["-DFabricMcEmu= net.minecraft.client.main.Main "],
                "game":[]
            },
            "libraries":[]
        });
        let fabric_libraries = vec![
            json!({"name":"org.ow2.asm:asm:9.10.1","downloads":{"artifact":{"path":"new-asm"}}}),
            json!({"name":"net.fabricmc:fabric-loader:0.20.1","downloads":{"artifact":{"path":"loader"}}}),
            json!({"name":"net.fabricmc:intermediary:1.21.1","downloads":{"artifact":{"path":"intermediary"}}}),
        ];
        merge_loader_profile(&mut base, &profile, FABRIC_FLAVOR, fabric_libraries).unwrap();
        assert_eq!(
            base["mainClass"],
            json!("net.fabricmc.loader.impl.launch.knot.KnotClient")
        );
        assert_eq!(base["id"], json!("1.21.1"));
        assert!(base.get("inheritsFrom").is_none());
        assert_eq!(base["arguments"]["jvm"].as_array().unwrap().len(), 3);
        let names = base["libraries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|library| library["name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(names.contains(&"org.ow2.asm:asm:9.10.1".to_string()));
        assert!(names.contains(&"org.lwjgl:lwjgl:3.3.3".to_string()));
        assert!(names.contains(&"net.fabricmc:fabric-loader:0.20.1".to_string()));
        let asm = base["libraries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|library| library["name"] == "org.ow2.asm:asm:9.10.1")
            .unwrap();
        assert_eq!(asm["downloads"]["artifact"]["path"], json!("new-asm"));
    }

    #[test]
    fn legacy_profile_can_add_launchwrapper_tweaker() {
        let mut base = json!({
            "id":"1.5.2",
            "type":"release",
            "mainClass":"net.minecraft.client.main.Main",
            "minecraftArguments":"${auth_player_name} ${auth_session}",
            "libraries":[]
        });
        let profile = json!({
            "id":"fabric-loader-old-1.5.2",
            "inheritsFrom":"1.5.2",
            "mainClass":"net.minecraft.launchwrapper.Launch",
            "arguments":{"jvm":[],"game":[]},
            "launchwrapper":{"tweakers":{"client":["net.fabricmc.loader.launch.FabricClientTweaker"]}},
            "libraries":[]
        });
        merge_loader_profile(&mut base, &profile, FABRIC_FLAVOR, Vec::new()).unwrap();
        assert!(base["minecraftArguments"]
            .as_str()
            .unwrap()
            .contains("--tweakClass net.fabricmc.loader.launch.FabricClientTweaker"));
        assert!(base.get("arguments").is_none());
    }
}
