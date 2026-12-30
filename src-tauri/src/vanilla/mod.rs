pub mod download;
pub mod metadata;

use crate::instances::{InstanceManager, ManagedInstance};
use download::{
    copy_file_atomic, download_task, extract_archive_cancellable, fetch_bytes_with_retry,
    file_matches, join_error, make_client, normalize_sha1, now_millis, safe_join,
    validate_version_id, write_atomic_json, DownloadControl, DownloadError, FileKind, FileTask,
    TaskOutcome,
};
use futures_util::{stream, StreamExt};
use metadata::{
    build_install_plan, fetch_asset_index, fetch_resolved_version, load_manifest, InstallPlan,
    TargetPlatform, VanillaManifest,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

pub const PROGRESS_EVENT: &str = "vanilla-install-progress";
pub const CANCELLED_MESSAGE: &str = "安装已取消";
const CONCURRENCY: usize = 12;
const INSTALL_STATE_FILE: &str = "vanilla-installations.json";
const INSTALL_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstallJobSnapshot {
    pub job_id: String,
    pub instance_id: String,
    pub instance_name: String,
    pub version_id: String,
    pub stage: String,
    pub message: String,
    pub percent: f64,
    pub total_bytes: u64,
    pub completed_bytes: u64,
    pub total_files: u64,
    pub completed_files: u64,
    pub downloaded_files: u64,
    pub reused_files: u64,
    pub libraries_total: u64,
    pub libraries_completed: u64,
    pub assets_total: u64,
    pub assets_completed: u64,
    pub client_total: u64,
    pub client_completed: u64,
    pub error: Option<String>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledVanillaVersion {
    pub version_id: String,
    pub version_type: String,
    pub installed_at: u64,
    pub verified_at: u64,
    pub client_jar: String,
    pub version_json: String,
    pub natives_directory: String,
    pub asset_index_id: String,
    pub asset_index_path: String,
    pub library_files: u64,
    pub asset_files: u64,
    pub native_files: u64,
    pub total_bytes: u64,
    pub downloaded_files: u64,
    pub reused_files: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VanillaInstanceState {
    pub instance_id: String,
    pub installed_versions: Vec<InstalledVanillaVersion>,
    pub active_job: Option<InstallJobSnapshot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub instance_id: String,
    pub version_id: String,
    pub already_up_to_date: bool,
    pub downloaded_files: u64,
    pub reused_files: u64,
    pub installed: InstalledVanillaVersion,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PersistedInstallations {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    installations: BTreeMap<String, InstalledVanillaVersion>,
}

struct InnerState {
    active_job: Option<InstallJobSnapshot>,
    cancel_flag: Option<Arc<AtomicBool>>,
}

pub struct VanillaManager {
    shared_root: PathBuf,
    inner: Mutex<InnerState>,
}

impl VanillaManager {
    pub fn new(app_data_root: PathBuf) -> Self {
        Self {
            shared_root: app_data_root.join("shared").join("vanilla"),
            inner: Mutex::new(InnerState {
                active_job: None,
                cancel_flag: None,
            }),
        }
    }

    pub async fn get_manifest(&self, refresh: bool) -> Result<VanillaManifest, String> {
        let client = make_client()?;
        let cancel = AtomicBool::new(false);
        let loaded = load_manifest(&self.shared_root, &client, refresh, &cancel).await?;
        Ok(loaded.public())
    }

    pub fn instance_state(
        &self,
        instance: &ManagedInstance,
    ) -> Result<VanillaInstanceState, String> {
        let persisted = load_installation_state(&instance.instance_directory)?;
        let active_job = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .active_job
            .clone();
        let mut installed_versions: Vec<InstalledVanillaVersion> =
            persisted.installations.into_values().collect();
        installed_versions.sort_by(|left, right| {
            right
                .installed_at
                .cmp(&left.installed_at)
                .then_with(|| left.version_id.cmp(&right.version_id))
        });
        Ok(VanillaInstanceState {
            instance_id: instance.id.clone(),
            installed_versions,
            active_job,
        })
    }

    pub fn cancel_install(&self) -> bool {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if inner.active_job.is_some() {
            if let Some(flag) = &inner.cancel_flag {
                flag.store(true, Ordering::SeqCst);
                return true;
            }
        }
        false
    }

    pub async fn install(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
    ) -> Result<InstallResult, String> {
        self.install_inner(Some(app), instances, instance_id, version_id, None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn install_with_cancel(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
        cancel: Arc<AtomicBool>,
    ) -> Result<InstallResult, String> {
        self.install_inner(Some(app), instances, instance_id, version_id, Some(cancel))
            .await
    }

    #[allow(dead_code)]
    pub(crate) async fn install_without_events(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
    ) -> Result<InstallResult, String> {
        self.install_inner(None, instances, instance_id, version_id, None)
            .await
    }

    #[allow(dead_code)]
    pub(crate) async fn install_without_events_and_cancel(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
        cancel: Arc<AtomicBool>,
    ) -> Result<InstallResult, String> {
        self.install_inner(None, instances, instance_id, version_id, Some(cancel))
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn install_inner(
        &self,
        app: Option<&AppHandle>,
        instances: &InstanceManager,
        instance_id: &str,
        version_id: &str,
        cancel: Option<Arc<AtomicBool>>,
    ) -> Result<InstallResult, String> {
        let version_id = validate_version_id(version_id)?;
        let instance = instances.resolve_instance(instance_id)?;
        let job_id = format!("vanilla-{}-{}", now_millis(), std::process::id());
        let cancel_flag = cancel.unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
        let initial = InstallJobSnapshot {
            job_id: job_id.clone(),
            instance_id: instance.id.clone(),
            instance_name: instance.name.clone(),
            version_id: version_id.clone(),
            stage: "preparing".to_string(),
            message: "正在读取 Mojang 官方版本清单…".to_string(),
            percent: 0.0,
            total_bytes: 0,
            completed_bytes: 0,
            total_files: 0,
            completed_files: 0,
            downloaded_files: 0,
            reused_files: 0,
            libraries_total: 0,
            libraries_completed: 0,
            assets_total: 0,
            assets_completed: 0,
            client_total: 1,
            client_completed: 0,
            error: None,
            updated_at: now_millis(),
        };

        {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if inner.active_job.is_some() {
                return Err("已有 Vanilla 安装任务正在进行，请等待完成或先取消".to_string());
            }
            inner.active_job = Some(initial.clone());
            inner.cancel_flag = Some(cancel_flag.clone());
        }

        let reporter = ProgressReporter::new(self, app, initial);
        let run_result = self
            .run_install(
                &instance,
                &version_id,
                &job_id,
                cancel_flag.clone(),
                instances,
                &reporter,
            )
            .await;

        match run_result {
            Ok(result) => {
                reporter.complete(result.downloaded_files, result.reused_files);
                let mut inner = self
                    .inner
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                inner.active_job = None;
                inner.cancel_flag = None;
                Ok(result)
            }
            Err(InstallError::Cancelled) => {
                reporter.finish(
                    "cancelled",
                    CANCELLED_MESSAGE,
                    Some(CANCELLED_MESSAGE.to_string()),
                );
                let mut inner = self
                    .inner
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                inner.active_job = None;
                inner.cancel_flag = None;
                Err(CANCELLED_MESSAGE.to_string())
            }
            Err(InstallError::Failed(message)) => {
                reporter.finish("failed", &message, Some(message.clone()));
                let mut inner = self
                    .inner
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                inner.active_job = None;
                inner.cancel_flag = None;
                Err(message)
            }
        }
    }

    async fn run_install(
        &self,
        instance: &ManagedInstance,
        version_id: &str,
        job_id: &str,
        cancel_flag: Arc<AtomicBool>,
        instances: &InstanceManager,
        reporter: &Arc<ProgressReporter<'_>>,
    ) -> Result<InstallResult, InstallError> {
        let client = make_client().map_err(InstallError::Failed)?;
        ensure_not_cancelled(&cancel_flag)?;

        reporter.set_message("正在读取 Mojang 官方版本清单…");
        let mut manifest = load_manifest(&self.shared_root, &client, false, &cancel_flag)
            .await
            .map_err(map_metadata_error)?;
        ensure_not_cancelled(&cancel_flag)?;
        if manifest.entry(version_id).is_none() {
            reporter.set_message("缓存清单中没有该版本，正在刷新官方清单…");
            manifest = load_manifest(&self.shared_root, &client, true, &cancel_flag)
                .await
                .map_err(map_metadata_error)?;
            ensure_not_cancelled(&cancel_flag)?;
        }

        reporter.set_message(format!(
            "正在解析 Minecraft {version_id} 版本 JSON 与继承关系…"
        ));
        let resolved = fetch_resolved_version(
            &client,
            &self.shared_root,
            &manifest,
            version_id,
            &cancel_flag,
        )
        .await
        .map_err(map_metadata_error)?;
        ensure_not_cancelled(&cancel_flag)?;

        let asset_ref = resolved.asset_index.as_ref().ok_or_else(|| {
            InstallError::Failed(format!("版本 {version_id} 缺少 assetIndex 配置"))
        })?;
        reporter.set_message(format!("正在读取资源索引 {}…", asset_ref.id));
        let asset_index = fetch_asset_index(&client, &self.shared_root, asset_ref, &cancel_flag)
            .await
            .map_err(map_metadata_error)?;
        ensure_not_cancelled(&cancel_flag)?;

        reporter.set_message("正在生成下载计划并解析原生库规则…");
        let target = TargetPlatform::current();
        let mut plan = build_install_plan(
            &resolved,
            &asset_index,
            &self.shared_root,
            Path::new(&instance.instance_directory),
            &target,
        )
        .map_err(InstallError::Failed)?;
        resolve_missing_checksums(&client, &mut plan.tasks, &cancel_flag, reporter).await?;
        ensure_not_cancelled(&cancel_flag)?;

        let total_bytes = plan.total_bytes();
        reporter.start_downloading(&plan);

        let control = DownloadControl::new(cancel_flag.clone());
        let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let tasks = plan.tasks.clone();
        stream::iter(tasks)
            .for_each_concurrent(Some(CONCURRENCY), |task| {
                let client = client.clone();
                let control = control.clone();
                let reporter = reporter.clone();
                let failure = failure.clone();
                async move {
                    if control.failure_kind().is_some() {
                        return;
                    }
                    match download_task(&client, &task, &control).await {
                        Ok(outcome) => {
                            let (bytes, reused) = match outcome {
                                TaskOutcome::Reused { bytes } => (bytes, true),
                                TaskOutcome::Downloaded { bytes } => (bytes, false),
                            };
                            reporter.on_task(task.kind, bytes, reused);
                        }
                        Err(DownloadError::Cancelled) => {
                            control.cancelled.store(true, Ordering::SeqCst);
                        }
                        Err(DownloadError::Stopped) => {}
                        Err(DownloadError::Failed(message)) => {
                            let mut slot = failure
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            if slot.is_none() {
                                *slot = Some(format!("{}：{message}", task.label));
                            }
                            control.stopped.store(true, Ordering::SeqCst);
                        }
                        Err(DownloadError::TimedOut(message)) => {
                            let mut slot = failure
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            if slot.is_none() {
                                *slot = Some(format!("{}：请求超时（{message}）", task.label));
                            }
                            control.stopped.store(true, Ordering::SeqCst);
                        }
                    }
                }
            })
            .await;

        if let Some(message) = failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
        {
            return Err(InstallError::Failed(message));
        }
        ensure_not_cancelled(&cancel_flag)?;
        instances
            .resolve_instance(&instance.id)
            .map_err(|error| InstallError::Failed(format!("写入实例前校验失败：{error}")))?;

        reporter.set_stage(
            "extracting",
            "下载完成，正在解压原生库并写入实例目录…",
            99.0,
        );
        let native_files = materialize_plan(&plan, job_id, cancel_flag.clone(), true).await?;
        ensure_not_cancelled(&cancel_flag)?;

        instances.resolve_instance(&instance.id).map_err(|error| {
            InstallError::Failed(format!("写入安装状态前校验实例失败：{error}"))
        })?;

        let now = now_millis();
        let mut persisted =
            load_installation_state(&instance.instance_directory).map_err(InstallError::Failed)?;
        let installed_at = persisted
            .installations
            .get(version_id)
            .map(|entry| entry.installed_at)
            .unwrap_or(now);
        let (downloaded_files, reused_files) = reporter.file_counts();
        let installed = InstalledVanillaVersion {
            version_id: plan.version_id.clone(),
            version_type: plan.version_type.clone(),
            installed_at,
            verified_at: now,
            client_jar: path_string(&plan.client_instance_path),
            version_json: path_string(&plan.version_json_instance_path),
            natives_directory: path_string(&plan.natives_directory),
            asset_index_id: plan.asset_index_id.clone(),
            asset_index_path: path_string(&plan.asset_index_path),
            library_files: plan.libraries_total(),
            asset_files: plan.assets_total(),
            native_files,
            total_bytes,
            downloaded_files,
            reused_files,
        };
        persisted
            .installations
            .insert(version_id.to_string(), installed.clone());
        persisted.schema_version = INSTALL_SCHEMA_VERSION;
        let state_path = installation_state_path(&instance.instance_directory);
        write_atomic_json(&state_path, &persisted).map_err(InstallError::Failed)?;

        Ok(InstallResult {
            instance_id: instance.id.clone(),
            version_id: version_id.to_string(),
            already_up_to_date: downloaded_files == 0,
            downloaded_files,
            reused_files,
            installed,
        })
    }

    fn update_active_snapshot(&self, snapshot: InstallJobSnapshot) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(active) = &mut inner.active_job {
            *active = snapshot;
        }
    }
}

#[derive(Debug)]
enum InstallError {
    Cancelled,
    Failed(String),
}

fn ensure_not_cancelled(cancel_flag: &AtomicBool) -> Result<(), InstallError> {
    if cancel_flag.load(Ordering::SeqCst) {
        Err(InstallError::Cancelled)
    } else {
        Ok(())
    }
}

fn map_metadata_error(error: String) -> InstallError {
    if error.contains("取消") || error.contains("Cancelled") {
        InstallError::Cancelled
    } else {
        InstallError::Failed(error)
    }
}

struct ProgressReporter<'a> {
    manager: &'a VanillaManager,
    app: Option<&'a AppHandle>,
    snapshot: Mutex<InstallJobSnapshot>,
}

impl<'a> ProgressReporter<'a> {
    fn new(
        manager: &'a VanillaManager,
        app: Option<&'a AppHandle>,
        initial: InstallJobSnapshot,
    ) -> Arc<Self> {
        let reporter = Arc::new(Self {
            manager,
            app,
            snapshot: Mutex::new(initial),
        });
        reporter.publish();
        reporter
    }

    fn publish(&self) {
        let snapshot = self
            .snapshot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        self.manager.update_active_snapshot(snapshot.clone());
        if let Some(app) = self.app {
            let _ = app.emit(PROGRESS_EVENT, snapshot);
        }
    }

    fn mutate(&self, mutator: impl FnOnce(&mut InstallJobSnapshot)) {
        {
            let mut snapshot = self
                .snapshot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            mutator(&mut snapshot);
            snapshot.updated_at = now_millis();
            self.manager.update_active_snapshot(snapshot.clone());
            if let Some(app) = self.app {
                let _ = app.emit(PROGRESS_EVENT, snapshot.clone());
            }
        }
    }

    fn set_message(&self, message: impl Into<String>) {
        let message = message.into();
        self.mutate(|snapshot| snapshot.message = message);
    }

    fn set_stage(&self, stage: &str, message: impl Into<String>, percent: f64) {
        let stage = stage.to_string();
        let message = message.into();
        self.mutate(|snapshot| {
            snapshot.stage = stage;
            snapshot.message = message;
            snapshot.percent = percent.clamp(0.0, 100.0);
        });
    }

    fn start_downloading(&self, plan: &InstallPlan) {
        let libraries_total = plan.libraries_total();
        let assets_total = plan.assets_total();
        let client_total = plan.client_total();
        let total_bytes = plan.total_bytes();
        let total_files = plan.tasks.len() as u64;
        let message = format!(
            "并发下载并校验 {} 个文件（Libraries {} · Assets {} · Client {}）",
            total_files, libraries_total, assets_total, client_total
        );
        self.mutate(|snapshot| {
            snapshot.stage = "downloading".to_string();
            snapshot.message = message;
            snapshot.percent = 0.0;
            snapshot.total_bytes = total_bytes;
            snapshot.completed_bytes = 0;
            snapshot.total_files = total_files;
            snapshot.completed_files = 0;
            snapshot.downloaded_files = 0;
            snapshot.reused_files = 0;
            snapshot.libraries_total = libraries_total;
            snapshot.libraries_completed = 0;
            snapshot.assets_total = assets_total;
            snapshot.assets_completed = 0;
            snapshot.client_total = client_total;
            snapshot.client_completed = 0;
        });
    }

    fn on_task(&self, kind: FileKind, bytes: u64, reused: bool) {
        self.mutate(|snapshot| {
            snapshot.completed_files = snapshot.completed_files.saturating_add(1);
            snapshot.completed_bytes = snapshot.completed_bytes.saturating_add(bytes);
            if reused {
                snapshot.reused_files = snapshot.reused_files.saturating_add(1);
            } else {
                snapshot.downloaded_files = snapshot.downloaded_files.saturating_add(1);
            }
            match kind {
                FileKind::Library => {
                    snapshot.libraries_completed = snapshot.libraries_completed.saturating_add(1)
                }
                FileKind::Asset => {
                    snapshot.assets_completed = snapshot.assets_completed.saturating_add(1)
                }
                FileKind::Client => {
                    snapshot.client_completed = snapshot.client_completed.saturating_add(1)
                }
            }
            let raw_percent = if snapshot.total_bytes > 0 {
                (snapshot.completed_bytes as f64 / snapshot.total_bytes as f64) * 100.0
            } else if snapshot.total_files > 0 {
                (snapshot.completed_files as f64 / snapshot.total_files as f64) * 100.0
            } else {
                0.0
            };
            let capped = raw_percent.min(99.0);
            snapshot.percent = snapshot.percent.max(capped);
            snapshot.message = format!(
                "正在下载并校验 · Libraries {}/{} · Assets {}/{} · Client {}/{}",
                snapshot.libraries_completed,
                snapshot.libraries_total,
                snapshot.assets_completed,
                snapshot.assets_total,
                snapshot.client_completed,
                snapshot.client_total
            );
        });
    }

    fn file_counts(&self) -> (u64, u64) {
        let snapshot = self
            .snapshot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (snapshot.downloaded_files, snapshot.reused_files)
    }

    fn complete(&self, downloaded_files: u64, reused_files: u64) {
        self.mutate(|snapshot| {
            snapshot.stage = "completed".to_string();
            snapshot.message = format!(
                "安装完成并经 SHA-1 校验 · 下载 {} 个文件，复用 {} 个文件",
                downloaded_files, reused_files
            );
            snapshot.percent = 100.0;
            snapshot.error = None;
            snapshot.downloaded_files = downloaded_files;
            snapshot.reused_files = reused_files;
            snapshot.completed_files = snapshot.total_files;
            snapshot.completed_bytes = snapshot.total_bytes;
            snapshot.libraries_completed = snapshot.libraries_total;
            snapshot.assets_completed = snapshot.assets_total;
            snapshot.client_completed = snapshot.client_total;
        });
    }

    fn finish(&self, stage: &str, message: &str, error: Option<String>) {
        let stage = stage.to_string();
        let message = message.to_string();
        self.mutate(|snapshot| {
            snapshot.stage = stage;
            snapshot.message = message;
            snapshot.error = error;
        });
    }
}

async fn resolve_missing_checksums(
    client: &reqwest::Client,
    tasks: &mut [FileTask],
    cancel_flag: &AtomicBool,
    reporter: &Arc<ProgressReporter<'_>>,
) -> Result<(), InstallError> {
    resolve_missing_checksums_with(client, tasks, cancel_flag, |message| {
        reporter.set_message(message)
    })
    .await
}

async fn resolve_missing_checksums_with<F>(
    client: &reqwest::Client,
    tasks: &mut [FileTask],
    cancel_flag: &AtomicBool,
    mut on_message: F,
) -> Result<(), InstallError>
where
    F: FnMut(&str) + Send,
{
    let mut resolved_count = 0_usize;
    for task in tasks.iter_mut() {
        if task.sha1.trim().is_empty() {
            if task.url.trim().is_empty() {
                return Err(InstallError::Failed(format!(
                    "{} 缺少 SHA-1，且没有可用于补全校验值的下载地址",
                    task.label
                )));
            }
            on_message(&format!("正在获取 {} 的官方 SHA-1…", task.label));
            let sidecar_url = format!("{}.sha1", task.url);
            let bytes = fetch_bytes_with_retry(client, &sidecar_url, None, cancel_flag)
                .await
                .map_err(|error| match error {
                    DownloadError::Cancelled => InstallError::Cancelled,
                    DownloadError::Stopped => InstallError::Cancelled,
                    DownloadError::TimedOut(message) => InstallError::Failed(format!(
                        "获取 {} 的 SHA-1 超时：{message}",
                        task.label
                    )),
                    DownloadError::Failed(message) => InstallError::Failed(format!(
                        "获取 {} 的 SHA-1 失败：{message}",
                        task.label
                    )),
                })?;
            let text = String::from_utf8_lossy(&bytes);
            let token = text.split_whitespace().next().unwrap_or("");
            task.sha1 = normalize_sha1(token)
                .map_err(|error| InstallError::Failed(format!("{}：{error}", task.label)))?;
            resolved_count += 1;
        } else {
            task.sha1 = normalize_sha1(&task.sha1)
                .map_err(|error| InstallError::Failed(format!("{}：{error}", task.label)))?;
        }
    }
    if resolved_count > 0 {
        on_message(&format!(
            "已通过官方 .sha1 补全 {resolved_count} 个历史库的校验值，准备下载…"
        ));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub(crate) struct LaunchRepairProgress {
    pub message: String,
    pub completed: usize,
    pub total: usize,
}

type LaunchRepairCallback = Arc<dyn Fn(LaunchRepairProgress) + Send + Sync>;

pub(crate) async fn repair_launch_files(
    plan: &InstallPlan,
    job_id: &str,
    failed_tasks: Vec<FileTask>,
    materialize_required: bool,
    cancel_flag: Arc<AtomicBool>,
    progress: LaunchRepairCallback,
) -> Result<Option<u64>, String> {
    let total = failed_tasks.len();
    if total == 0 && !materialize_required {
        return Ok(None);
    }
    let client = make_client()?;
    let mut tasks = failed_tasks;
    if let Some(task) = tasks.iter().find(|task| task.url.trim().is_empty()) {
        return Err(format!(
            "离线依赖 {} 缺失或校验失败，且该文件没有下载地址，无法自动修复；请重新安装对应加载器",
            task.label
        ));
    }
    if !tasks.is_empty() {
        resolve_missing_checksums_with(&client, &mut tasks, &cancel_flag, |message| {
            progress(LaunchRepairProgress {
                message: message.to_string(),
                completed: 0,
                total,
            });
        })
        .await
        .map_err(|error| match error {
            InstallError::Cancelled => "启动前文件修复已取消".to_string(),
            InstallError::Failed(message) => message,
        })?;
    }

    let control = DownloadControl::new(cancel_flag.clone());
    let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let counts = Arc::new(Mutex::new((0_usize, 0_usize, 0_usize)));
    stream::iter(tasks)
        .for_each_concurrent(Some(CONCURRENCY), |task| {
            let client = client.clone();
            let control = control.clone();
            let failure = failure.clone();
            let counts = counts.clone();
            let progress = progress.clone();
            async move {
                if control.failure_kind().is_some() {
                    return;
                }
                match download_task(&client, &task, &control).await {
                    Ok(outcome) => {
                        let (completed, downloaded, reused) = {
                            let mut values = counts
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            values.0 += 1;
                            match outcome {
                                TaskOutcome::Downloaded { .. } => values.1 += 1,
                                TaskOutcome::Reused { .. } => values.2 += 1,
                            }
                            *values
                        };
                        progress(LaunchRepairProgress {
                            message: format!(
                                "正在自动修复 Minecraft 依赖与资源 · {completed}/{total}（下载 {downloaded} · 复用 {reused}）"
                            ),
                            completed,
                            total,
                        });
                    }
                    Err(DownloadError::Cancelled) => {
                        control.cancelled.store(true, Ordering::SeqCst);
                    }
                    Err(DownloadError::Stopped) => {}
                    Err(DownloadError::Failed(message)) => {
                        let mut slot = failure
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if slot.is_none() {
                            *slot = Some(format!("{}：{message}", task.label));
                        }
                        control.stopped.store(true, Ordering::SeqCst);
                    }
                    Err(DownloadError::TimedOut(message)) => {
                        let mut slot = failure
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if slot.is_none() {
                            *slot = Some(format!("{}：请求超时（{message}）", task.label));
                        }
                        control.stopped.store(true, Ordering::SeqCst);
                    }
                }
            }
        })
        .await;

    if control.is_cancelled() {
        return Err("启动前文件修复已取消".to_string());
    }
    if let Some(message) = failure
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    {
        return Err(format!("自动修复安装文件失败：{message}"));
    }
    ensure_not_cancelled(&cancel_flag).map_err(|_| "启动前文件修复已取消".to_string())?;
    if materialize_required {
        progress(LaunchRepairProgress {
            message: "正在重新写入客户端、原生库与旧版资源…".to_string(),
            completed: total,
            total,
        });
        let native_files = materialize_plan(plan, job_id, cancel_flag, false)
            .await
            .map_err(|error| match error {
                InstallError::Cancelled => "启动前文件修复已取消".to_string(),
                InstallError::Failed(message) => message,
            })?;
        return Ok(Some(native_files));
    }
    Ok(None)
}

async fn materialize_plan(
    plan: &InstallPlan,
    job_id: &str,
    cancel_flag: Arc<AtomicBool>,
    write_version_json: bool,
) -> Result<u64, InstallError> {
    let version_dir = plan
        .version_json_instance_path
        .parent()
        .ok_or_else(|| InstallError::Failed("实例版本目录无效".to_string()))?
        .to_path_buf();
    fs::create_dir_all(&version_dir)
        .map_err(|error| InstallError::Failed(format!("创建实例版本目录失败：{error}")))?;

    let client_task = plan
        .tasks
        .iter()
        .find(|task| task.kind == FileKind::Client)
        .ok_or_else(|| InstallError::Failed("下载计划缺少客户端 JAR".to_string()))?;
    if !file_matches(&plan.client_shared_path, &client_task.sha1) {
        return Err(InstallError::Failed(
            "共享客户端 JAR 校验失败，无法写入实例".to_string(),
        ));
    }
    if !file_matches(&plan.client_instance_path, &client_task.sha1) {
        copy_file_atomic(
            plan.client_shared_path.clone(),
            plan.client_instance_path.clone(),
        )
        .await
        .map_err(InstallError::Failed)?;
        if !file_matches(&plan.client_instance_path, &client_task.sha1) {
            return Err(InstallError::Failed(
                "客户端 JAR 写入实例后 SHA-1 校验失败".to_string(),
            ));
        }
    }
    if write_version_json {
        write_atomic_json(&plan.version_json_instance_path, &plan.resolved_json)
            .map_err(InstallError::Failed)?;
    }
    ensure_not_cancelled(&cancel_flag)?;

    let staging_directory = version_dir.join(format!(".natives.tmp-{job_id}"));
    remove_path_for_replace(&staging_directory, "清理原生库临时目录")?;
    let archives = plan.native_archives.clone();
    let staging_for_task = staging_directory.clone();
    let cancel_for_extract = cancel_flag.clone();
    let extraction_result = tokio::task::spawn_blocking(move || -> Result<u64, InstallError> {
        extract_native_archives(&archives, &staging_for_task, &cancel_for_extract)
    })
    .await
    .map_err(|error| InstallError::Failed(join_error(error)))?;

    let native_files = extraction_result?;
    ensure_not_cancelled(&cancel_flag)?;
    remove_path_for_replace(&plan.natives_directory, "替换原生库目录")?;
    fs::rename(&staging_directory, &plan.natives_directory)
        .map_err(|error| InstallError::Failed(format!("提交原生库目录失败：{error}")))?;

    if !plan.resource_copies.is_empty() {
        let copies = plan.resource_copies.clone();
        let cancel_for_copy = cancel_flag.clone();
        tokio::task::spawn_blocking(move || -> Result<(), InstallError> {
            let mut prepared_roots = HashSet::new();
            for copy in copies {
                if cancel_for_copy.load(Ordering::SeqCst) {
                    return Err(InstallError::Cancelled);
                }
                if !copy.source_path.is_file() {
                    return Err(InstallError::Failed(format!(
                        "共享资源对象缺失：{}",
                        copy.source_path.display()
                    )));
                }
                if prepared_roots.insert(copy.destination_root.clone()) {
                    if copy.replace_root {
                        remove_path_for_replace(&copy.destination_root, "清理旧版资源映射目录")?;
                    }
                    ensure_directory_for_replace(&copy.destination_root, "创建旧版资源目录")?;
                    fs::create_dir_all(&copy.destination_root).map_err(|error| {
                        InstallError::Failed(format!(
                            "创建旧版资源目录失败（{}）：{error}",
                            copy.destination_root.display()
                        ))
                    })?;
                }
                let destination = safe_join(&copy.destination_root, &copy.logical_name)
                    .map_err(InstallError::Failed)?;
                if let Some(parent) = destination.parent() {
                    fs::create_dir_all(parent).map_err(|error| {
                        InstallError::Failed(format!("创建资源目录失败：{error}"))
                    })?;
                }
                fs::copy(&copy.source_path, &destination).map_err(|error| {
                    InstallError::Failed(format!(
                        "复制旧版资源 {} 失败：{error}",
                        copy.logical_name
                    ))
                })?;
            }
            Ok(())
        })
        .await
        .map_err(|error| InstallError::Failed(join_error(error)))??;
    }
    ensure_not_cancelled(&cancel_flag)?;
    Ok(native_files)
}

fn extract_native_archives(
    archives: &[metadata::NativeArchive],
    staging_directory: &Path,
    cancel: &AtomicBool,
) -> Result<u64, InstallError> {
    let result = (|| {
        fs::create_dir_all(staging_directory)
            .map_err(|error| InstallError::Failed(format!("创建原生库临时目录失败：{error}")))?;
        for archive in archives {
            if cancel.load(Ordering::SeqCst) {
                return Err(InstallError::Cancelled);
            }
            if !archive.archive_path.is_file() {
                return Err(InstallError::Failed(format!(
                    "原生库文件缺失：{}",
                    archive.archive_path.display()
                )));
            }
            extract_archive_cancellable(
                &archive.archive_path,
                staging_directory,
                &archive.excludes,
                false,
                Some(cancel),
            )
            .map_err(|error| match error {
                DownloadError::Cancelled | DownloadError::Stopped => InstallError::Cancelled,
                DownloadError::TimedOut(message) | DownloadError::Failed(message) => {
                    InstallError::Failed(message)
                }
            })?;
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(InstallError::Cancelled);
        }
        count_files(staging_directory).map_err(InstallError::Failed)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(staging_directory);
    }
    result
}

fn remove_path_for_replace(path: &Path, action: &str) -> Result<(), InstallError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() => {
            fs::remove_dir_all(path).map_err(|error| {
                InstallError::Failed(format!("{action}失败（{}）：{error}", path.display()))
            })
        }
        Ok(_) => fs::remove_file(path).map_err(|error| {
            InstallError::Failed(format!("{action}失败（{}）：{error}", path.display()))
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(InstallError::Failed(format!(
            "{action}失败（{}）：{error}",
            path.display()
        ))),
    }
}

fn ensure_directory_for_replace(path: &Path, action: &str) -> Result<(), InstallError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.file_type().is_dir() => fs::remove_file(path).map_err(|error| {
            InstallError::Failed(format!("{action}失败（{}）：{error}", path.display()))
        }),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(InstallError::Failed(format!(
            "{action}失败（{}）：{error}",
            path.display()
        ))),
    }
}

fn count_files(root: &Path) -> Result<u64, String> {
    let mut count = 0_u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        let entries = fs::read_dir(&directory)
            .map_err(|error| format!("读取目录 {} 失败：{error}", directory.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("读取目录项失败：{error}"))?;
            let file_type = entry
                .file_type()
                .map_err(|error| format!("读取目录项类型失败：{error}"))?;
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file() {
                count += 1;
            }
        }
    }
    Ok(count)
}

fn installation_state_path(instance_directory: &str) -> PathBuf {
    Path::new(instance_directory)
        .join("game")
        .join(INSTALL_STATE_FILE)
}

fn load_installation_state(instance_directory: &str) -> Result<PersistedInstallations, String> {
    let path = installation_state_path(instance_directory);
    if !path.is_file() {
        return Ok(PersistedInstallations {
            schema_version: INSTALL_SCHEMA_VERSION,
            installations: BTreeMap::new(),
        });
    }
    let bytes = fs::read(&path)
        .map_err(|error| format!("读取实例安装状态 {} 失败：{error}", path.display()))?;
    let mut persisted: PersistedInstallations = serde_json::from_slice(&bytes)
        .map_err(|error| format!("实例安装状态文件损坏（{}）：{error}", path.display()))?;
    if persisted.schema_version == 0 {
        persisted.schema_version = INSTALL_SCHEMA_VERSION;
    }
    if persisted.schema_version != INSTALL_SCHEMA_VERSION {
        return Err(format!(
            "实例安装状态版本不受支持：{}",
            persisted.schema_version
        ));
    }
    Ok(persisted)
}

fn path_string(path: &Path) -> String {
    path.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instances::InstanceInput;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn cancelled_native_extraction_removes_staging_directory() {
        let root = std::env::temp_dir().join(format!(
            "lumen-native-staging-{}-{}",
            std::process::id(),
            now_millis()
        ));
        let staging = root.join(".natives.tmp-job");
        fs::create_dir_all(&staging).unwrap();
        fs::write(staging.join("partial.dll"), b"partial").unwrap();

        let error = extract_native_archives(&[], &staging, &AtomicBool::new(true))
            .expect_err("pre-cancelled extraction must stop");

        assert!(matches!(error, InstallError::Cancelled));
        assert!(
            !staging.exists(),
            "cancelled extraction kept its staging directory"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn cancelled_install_clears_active_job_and_allows_retry() {
        let root = std::env::temp_dir().join(format!(
            "lumen-vanilla-cancel-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let instances = InstanceManager::new(root.clone());
        let manager = VanillaManager::new(root.clone());
        let created = instances
            .create_instance(InstanceInput {
                name: "Vanilla Cancel Test".to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 2048,
                java_path: String::new(),
                mod_loader: "vanilla".to_string(),
                mod_loader_version: String::new(),
            })
            .unwrap();
        let instance_id = created.instances[0].id.clone();

        for _ in 0..2 {
            let error = tokio::time::timeout(
                Duration::from_secs(2),
                manager.install_without_events_and_cancel(
                    &instances,
                    &instance_id,
                    "1.21.1",
                    Arc::new(AtomicBool::new(true)),
                ),
            )
            .await
            .expect("a pre-cancelled install must return immediately")
            .unwrap_err();

            assert_eq!(error, CANCELLED_MESSAGE);
            assert!(manager
                .instance_state(&created.instances[0])
                .unwrap()
                .active_job
                .is_none());
            assert!(!manager.cancel_install());
        }

        let _ = fs::remove_dir_all(root);
    }
}
