use crate::instances::{InstanceManager, ManagedInstance};
use crate::java::{JavaManager, JavaProgress, JavaProgressCallback};
use crate::vanilla::download::{
    extract_archive, fetch_bytes_with_retry, file_matches, make_client, normalize_sha1, now_millis,
    safe_join, safe_relative_path, sha1_file, storage_segment, validate_version_id,
    write_atomic_bytes, DownloadError, FileKind, FileTask,
};
use crate::vanilla::metadata::{
    build_install_plan, rules_allow, AssetIndexInfo, AssetIndexRef, AssetObject, DownloadInfo,
    InstallPlan, Library, ResolvedVersion, Rule, TargetPlatform,
};
use futures_util::{stream, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;

pub const PROGRESS_EVENT: &str = "game-launch-progress";
pub const LOG_EVENT: &str = "game-log";

const LAUNCHER_NAME: &str = "LUMEN";
const INSTALL_STATE_FILE: &str = "vanilla-installations.json";
const MAX_LOG_LINES: usize = 2000;
const MAX_LOG_LINE_CHARS: usize = 4000;
const VALIDATION_CONCURRENCY: usize = 8;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STOP_GRACE: Duration = Duration::from_secs(5);

static NEXT_VALIDATION_ID: AtomicU64 = AtomicU64::new(0);

pub struct GameIdentity {
    pub uuid: String,
    pub name: String,
    pub access_token: String,
    pub xuid: String,
    pub user_type: String,
    pub client_id: String,
}

impl fmt::Debug for GameIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GameIdentity")
            .field("uuid", &self.uuid)
            .field("name", &self.name)
            .field("access_token", &"<redacted>")
            .field("xuid", &self.xuid)
            .field("user_type", &self.user_type)
            .field("client_id", &self.client_id)
            .finish()
    }
}

impl GameIdentity {
    fn validate(&self) -> Result<(), String> {
        if self.uuid.trim().is_empty() {
            return Err("登录身份缺少 Minecraft UUID，请先登录 Microsoft 账号".to_string());
        }
        if self.name.trim().is_empty() {
            return Err("登录身份缺少 Minecraft 用户名，请先登录 Microsoft 账号".to_string());
        }
        if self.access_token.trim().is_empty() {
            return Err(
                "登录身份缺少 Minecraft Access Token，请重新登录 Microsoft 账号".to_string(),
            );
        }
        Ok(())
    }

    fn legacy_session(&self) -> String {
        format!("token:{}:{}", self.access_token, self.uuid)
    }

    fn redaction_secrets(&self) -> Vec<String> {
        let mut secrets = vec![self.access_token.clone(), self.legacy_session()];
        secrets.retain(|value| !value.is_empty());
        secrets.sort_by(|left, right| right.len().cmp(&left.len()));
        secrets
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GameLaunchSnapshot {
    pub job_id: String,
    pub instance_id: String,
    pub instance_name: String,
    pub version_id: String,
    pub status: String,
    pub message: String,
    pub progress: f64,
    pub pid: Option<u32>,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    pub duration_ms: Option<u64>,
    pub exit_code: Option<i32>,
    pub error: Option<String>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GameLogEntry {
    pub job_id: String,
    pub sequence: u64,
    pub timestamp: u64,
    pub stream: String,
    pub line: String,
}

struct GameState {
    snapshot: Option<GameLaunchSnapshot>,
    logs: VecDeque<GameLogEntry>,
    next_sequence: u64,
    stop_sender: Option<oneshot::Sender<()>>,
}

struct GameShared {
    shared_root: PathBuf,
    state: Mutex<GameState>,
}

pub struct GameManager {
    shared: Arc<GameShared>,
}

impl GameManager {
    pub fn new(app_data_root: PathBuf) -> Self {
        Self {
            shared: Arc::new(GameShared {
                shared_root: app_data_root.join("shared").join("vanilla"),
                state: Mutex::new(GameState {
                    snapshot: None,
                    logs: VecDeque::new(),
                    next_sequence: 0,
                    stop_sender: None,
                }),
            }),
        }
    }

    pub fn snapshot(&self) -> Option<GameLaunchSnapshot> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot
            .clone()
    }

    pub fn recent_logs(&self) -> Vec<GameLogEntry> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .logs
            .iter()
            .cloned()
            .collect()
    }

    pub fn stop(&self) -> Result<bool, String> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let GameState {
            snapshot,
            stop_sender,
            ..
        } = &mut *state;
        let Some(snapshot) = snapshot.as_mut() else {
            return Ok(false);
        };
        if !matches!(snapshot.status.as_str(), "starting" | "running") {
            return Ok(false);
        }
        let Some(sender) = stop_sender.take() else {
            return Ok(false);
        };
        snapshot.status = "stopping".to_string();
        snapshot.message = "正在结束 Minecraft 游戏进程…".to_string();
        snapshot.updated_at = now_millis();
        sender
            .send(())
            .map_err(|_| "游戏进程监控通道已关闭".to_string())?;
        Ok(true)
    }

    pub async fn launch(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        java: &JavaManager,
        instance_id: &str,
        identity: GameIdentity,
    ) -> Result<GameLaunchSnapshot, String> {
        self.launch_internal(Some(app.clone()), instances, java, instance_id, identity)
            .await
    }

    #[cfg(test)]
    pub(crate) async fn launch_without_events(
        &self,
        instances: &InstanceManager,
        java: &JavaManager,
        instance_id: &str,
        identity: GameIdentity,
    ) -> Result<GameLaunchSnapshot, String> {
        self.launch_internal(None, instances, java, instance_id, identity)
            .await
    }

    async fn launch_internal(
        &self,
        app: Option<AppHandle>,
        instances: &InstanceManager,
        java: &JavaManager,
        instance_id: &str,
        identity: GameIdentity,
    ) -> Result<GameLaunchSnapshot, String> {
        identity.validate()?;
        let instance = instances.resolve_instance(instance_id)?;
        let job_id = format!("game-{}-{}", now_millis(), std::process::id());
        let initial = GameLaunchSnapshot {
            job_id: job_id.clone(),
            instance_id: instance.id.clone(),
            instance_name: instance.name.clone(),
            version_id: instance.minecraft_version.clone(),
            status: "validating".to_string(),
            message: "正在校验实例配置文件与安装文件…".to_string(),
            progress: 2.0,
            pid: None,
            started_at: None,
            ended_at: None,
            duration_ms: None,
            exit_code: None,
            error: None,
            updated_at: now_millis(),
        };
        {
            let mut state = self
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if state
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| is_active_status(&snapshot.status))
            {
                return Err("已有 Minecraft 游戏实例正在启动或运行".to_string());
            }
            state.logs.clear();
            state.next_sequence = 0;
            state.stop_sender = None;
            state.snapshot = Some(initial.clone());
        }
        emit_snapshot(app.as_ref(), &initial);

        let secrets = Arc::new(identity.redaction_secrets());
        let result = self
            .run_launch(
                app.clone(),
                &job_id,
                &instance,
                java,
                &identity,
                secrets.clone(),
            )
            .await;
        match result {
            Ok(snapshot) => Ok(snapshot),
            Err(error) => {
                let error = sanitize_text(&error, &secrets);
                fail_job(&self.shared, app.as_ref(), &job_id, &error, &secrets);
                Err(error)
            }
        }
    }

    async fn run_launch(
        &self,
        app: Option<AppHandle>,
        job_id: &str,
        instance: &ManagedInstance,
        java: &JavaManager,
        identity: &GameIdentity,
        secrets: Arc<Vec<String>>,
    ) -> Result<GameLaunchSnapshot, String> {
        append_log(
            &self.shared,
            app.as_ref(),
            job_id,
            "launcher",
            &format!(
                "开始启动 Minecraft {}（实例：{}）",
                instance.minecraft_version, instance.name
            ),
            &secrets,
        );

        let preparation =
            prepare_launch(&self.shared, app.as_ref(), job_id, instance, &secrets).await?;
        update_snapshot(&self.shared, app.as_ref(), job_id, |snapshot| {
            snapshot.status = "preparing_java".to_string();
            snapshot.message = "正在检测并准备合适的 Java Runtime…".to_string();
            snapshot.progress = snapshot.progress.max(50.0);
        });

        let progress_shared = self.shared.clone();
        let progress_job = job_id.to_string();
        let progress_app = app.clone();
        let callback: JavaProgressCallback = Arc::new(move |progress: JavaProgress| {
            let download_ratio = if progress.total_bytes > 0 {
                (progress.downloaded_bytes as f64 / progress.total_bytes as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let percent = 52.0 + download_ratio * 16.0;
            update_snapshot(
                &progress_shared,
                progress_app.as_ref(),
                &progress_job,
                |snapshot| {
                    snapshot.status = "preparing_java".to_string();
                    snapshot.message = progress.message.clone();
                    snapshot.progress = snapshot.progress.max(percent);
                },
            );
        });
        let runtime = java
            .ensure_runtime(
                &preparation.plan.resolved_json,
                &preparation.plan.version_id,
                &instance.java_path,
                callback,
            )
            .await?;
        if !runtime.executable.is_file() {
            return Err(format!(
                "检测到的 Java 可执行文件不存在：{}",
                runtime.executable.display()
            ));
        }
        append_log(
            &self.shared,
            app.as_ref(),
            job_id,
            "launcher",
            &format!(
                "Java 已就绪 · Java {}（main {}）· {}",
                runtime.version, runtime.major_version, runtime.source
            ),
            &secrets,
        );

        update_snapshot(&self.shared, app.as_ref(), job_id, |snapshot| {
            snapshot.status = "preparing".to_string();
            snapshot.message = "正在生成 Java / Minecraft 启动参数…".to_string();
            snapshot.progress = snapshot.progress.max(72.0);
        });
        let target = TargetPlatform::current();
        let launch = build_launch_spec(
            &self.shared.shared_root,
            instance,
            &preparation,
            runtime.executable.clone(),
            identity,
            &target,
        )?;

        update_snapshot(&self.shared, app.as_ref(), job_id, |snapshot| {
            snapshot.status = "starting".to_string();
            snapshot.message = "正在启动 Minecraft Java 进程…".to_string();
            snapshot.progress = snapshot.progress.max(86.0);
        });
        let mut command = Command::new(&launch.executable);
        command
            .args(&launch.arguments)
            .current_dir(&launch.working_directory)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);

        spawn_tracked_process(
            self.shared.clone(),
            app,
            job_id.to_string(),
            instance.id.clone(),
            instance.name.clone(),
            instance.minecraft_version.clone(),
            command,
            secrets,
        )
        .await
    }
}

fn is_active_status(status: &str) -> bool {
    matches!(
        status,
        "validating" | "preparing_java" | "preparing" | "starting" | "running" | "stopping"
    )
}

fn emit_snapshot(app: Option<&AppHandle>, snapshot: &GameLaunchSnapshot) {
    if let Some(app) = app {
        let _ = app.emit(PROGRESS_EVENT, snapshot.clone());
    }
}

fn update_snapshot(
    shared: &Arc<GameShared>,
    app: Option<&AppHandle>,
    job_id: &str,
    update: impl FnOnce(&mut GameLaunchSnapshot),
) {
    let snapshot = {
        let mut state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(snapshot) = state.snapshot.as_mut() else {
            return;
        };
        if snapshot.job_id != job_id {
            return;
        }
        update(snapshot);
        snapshot.updated_at = now_millis();
        snapshot.clone()
    };
    emit_snapshot(app, &snapshot);
}

fn append_log(
    shared: &Arc<GameShared>,
    app: Option<&AppHandle>,
    job_id: &str,
    stream_name: &str,
    line: &str,
    secrets: &[String],
) -> GameLogEntry {
    let sanitized = sanitize_log_line(line, secrets);
    let entry = {
        let mut state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let sequence = state.next_sequence;
        state.next_sequence = state.next_sequence.saturating_add(1);
        let entry = GameLogEntry {
            job_id: job_id.to_string(),
            sequence,
            timestamp: now_millis(),
            stream: stream_name.to_string(),
            line: sanitized,
        };
        state.logs.push_back(entry.clone());
        while state.logs.len() > MAX_LOG_LINES {
            state.logs.pop_front();
        }
        entry
    };
    if let Some(app) = app {
        let _ = app.emit(LOG_EVENT, entry.clone());
    }
    entry
}

fn fail_job(
    shared: &Arc<GameShared>,
    app: Option<&AppHandle>,
    job_id: &str,
    message: &str,
    secrets: &[String],
) {
    append_log(
        shared,
        app,
        job_id,
        "launcher",
        &format!("启动失败：{message}"),
        secrets,
    );
    let ended_at = now_millis();
    update_snapshot(shared, app, job_id, |snapshot| {
        snapshot.status = "failed".to_string();
        snapshot.message = "Minecraft 未能启动".to_string();
        snapshot.error = Some(message.to_string());
        snapshot.ended_at = Some(ended_at);
        snapshot.duration_ms = Some(
            snapshot
                .started_at
                .map(|started| ended_at.saturating_sub(started))
                .unwrap_or(0),
        );
    });
    let mut state = shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.stop_sender = None;
}

fn sanitize_text(text: &str, secrets: &[String]) -> String {
    let mut result = text.to_string();
    for secret in secrets {
        if !secret.is_empty() {
            result = result.replace(secret, "[已脱敏]");
        }
    }
    result.replace('\0', "")
}

fn sanitize_log_line(line: &str, secrets: &[String]) -> String {
    let sanitized = sanitize_text(line.trim_end_matches(['\r', '\n']), secrets);
    if sanitized.chars().count() <= MAX_LOG_LINE_CHARS {
        sanitized
    } else {
        let mut shortened = sanitized
            .chars()
            .take(MAX_LOG_LINE_CHARS)
            .collect::<String>();
        shortened.push('…');
        shortened
    }
}

struct LaunchPreparation {
    plan: InstallPlan,
    asset_index: AssetIndexInfo,
    installed_native_files: Option<u64>,
    logging_config: Option<LoggingConfig>,
}

#[derive(Debug, Clone)]
struct LoggingConfig {
    argument: String,
    path: PathBuf,
    url: String,
    sha1: String,
    size: u64,
}

struct LaunchSpec {
    executable: PathBuf,
    arguments: Vec<String>,
    working_directory: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledRecord {
    #[serde(default)]
    version_id: String,
    #[serde(default)]
    native_files: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedInstallations {
    #[serde(default)]
    schema_version: u32,
    #[serde(default)]
    installations: BTreeMap<String, InstalledRecord>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResolvedFields {
    #[serde(default)]
    id: String,
    #[serde(rename = "type", default)]
    version_type: String,
    #[serde(default)]
    main_class: String,
    #[serde(default)]
    assets: Option<String>,
    asset_index: AssetIndexRef,
    #[serde(default)]
    downloads: HashMap<String, DownloadInfo>,
    #[serde(default)]
    libraries: Vec<Library>,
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

async fn prepare_launch(
    shared: &Arc<GameShared>,
    app: Option<&AppHandle>,
    job_id: &str,
    instance: &ManagedInstance,
    secrets: &[String],
) -> Result<LaunchPreparation, String> {
    let shared_root = shared.shared_root.clone();
    let instance_directory = PathBuf::from(&instance.instance_directory);
    let game_directory = resolve_game_directory(instance)?;
    let version_id = validate_version_id(&instance.minecraft_version)?;
    let version_id_for_load = version_id.clone();
    let loader_json_override = loader_launch_json_path(instance, &game_directory)?;
    let loader_description = loader_display_name(&instance.mod_loader)
        .map(|name| format!("{name} {}", instance.mod_loader_version))
        .unwrap_or_else(|| "Vanilla".to_string());

    let preparation = tokio::task::spawn_blocking(move || {
        load_launch_preparation_with_override(
            &shared_root,
            &instance_directory,
            &game_directory,
            &version_id_for_load,
            loader_json_override.as_deref(),
        )
    })
    .await
    .map_err(|error| format!("读取启动数据后台任务失败：{error}"))??;

    if let Some(logging) = &preparation.logging_config {
        ensure_logging_config(shared, app, job_id, logging, secrets).await?;
    }

    append_log(
        shared,
        app,
        job_id,
        "launcher",
        &format!(
            "安装记录有效：Minecraft {} · {} · {} 个计划文件待校验",
            preparation.plan.version_id,
            loader_description,
            preparation.plan.tasks.len() + 1
        ),
        secrets,
    );

    let tasks = preparation.plan.tasks.clone();
    let total_tasks = tasks.len().max(1) as f64;
    let report_interval = ((tasks.len() / 20).max(1)) as usize;
    let mut completed_tasks = 0_usize;
    let mut last_reported = 0_usize;
    let mut pending = stream::iter(tasks.into_iter().map(|task| async move {
        tokio::task::spawn_blocking(move || verify_file_task(&task))
            .await
            .map_err(|error| format!("校验后台任务失败：{error}"))?
    }))
    .buffer_unordered(VALIDATION_CONCURRENCY);
    while let Some(result) = pending.next().await {
        result?;
        completed_tasks += 1;
        if completed_tasks == tasks_count_total(&preparation.plan)
            || completed_tasks.saturating_sub(last_reported) >= report_interval
        {
            last_reported = completed_tasks;
            let ratio = completed_tasks as f64 / total_tasks;
            let progress = 8.0 + ratio * 28.0;
            let message = format!(
                "正在重新校验安装文件 SHA-1 · {completed_tasks}/{}",
                tasks_count_total(&preparation.plan)
            );
            update_snapshot(shared, app, job_id, |snapshot| {
                snapshot.message = message;
                snapshot.progress = snapshot.progress.max(progress);
            });
        }
    }

    let plan_for_checks = preparation.plan.clone();
    let resource_checks = build_resource_checks(&plan_for_checks, &preparation.asset_index)?;
    let native_check = tokio::task::spawn_blocking(move || {
        verify_client_copy(&plan_for_checks)?;
        verify_resources(&plan_for_checks, &resource_checks)?;
        verify_natives(&plan_for_checks, preparation.installed_native_files)
    })
    .await
    .map_err(|error| format!("校验原生库与资源后台任务失败：{error}"))??;

    update_snapshot(shared, app, job_id, |snapshot| {
        snapshot.message = format!(
            "完整性与 SHA-1 校验通过 · 原生文件 {} 个",
            native_check.unwrap_or(0)
        );
        snapshot.progress = snapshot.progress.max(46.0);
    });
    append_log(
        shared,
        app,
        job_id,
        "launcher",
        "客户端、Libraries、Assets、旧版资源与原生库校验通过",
        secrets,
    );
    Ok(preparation)
}

fn tasks_count_total(plan: &InstallPlan) -> usize {
    plan.tasks.len()
}

fn resolve_game_directory(instance: &ManagedInstance) -> Result<PathBuf, String> {
    let configured = PathBuf::from(&instance.game_directory);
    let candidate = if configured.is_absolute() {
        configured
    } else {
        PathBuf::from(&instance.instance_directory).join(configured)
    };
    if !candidate.is_dir() {
        return Err(format!(
            "实例游戏目录不存在：{}；请先完成 Vanilla 安装",
            candidate.display()
        ));
    }
    candidate
        .canonicalize()
        .map_err(|error| format!("无法解析实例游戏目录 {}：{error}", candidate.display()))
}

fn loader_launch_json_path(
    instance: &ManagedInstance,
    game_directory: &Path,
) -> Result<Option<PathBuf>, String> {
    let loader = instance.mod_loader.trim();
    if loader == "vanilla" {
        return Ok(None);
    }
    if !matches!(loader, "fabric" | "quilt" | "forge") {
        return Err(format!("实例配置了不支持的模组加载器：{loader}"));
    }
    let loader_name = loader_display_name(loader).unwrap_or(loader);
    let loader_version = instance.mod_loader_version.trim();
    if loader_version.is_empty() {
        return Err(format!(
            "实例已选择 {} 加载器，但尚未安装；请先在模组页面完成加载器安装",
            loader_name
        ));
    }
    let path = game_directory
        .join("modloaders")
        .join(loader)
        .join(storage_segment(loader_version))
        .join("launch.json");
    if !path.is_file() {
        return Err(format!(
            "已配置 {} {}，但未找到加载器启动配置；请先在模组页面完成安装",
            loader_name, loader_version
        ));
    }
    Ok(Some(path))
}

fn loader_display_name(loader: &str) -> Option<&'static str> {
    match loader.trim() {
        "fabric" => Some("Fabric Loader"),
        "quilt" => Some("Quilt Loader"),
        "forge" => Some("Forge"),
        _ => None,
    }
}

#[cfg(test)]
fn load_launch_preparation(
    shared_root: &Path,
    instance_directory: &Path,
    game_directory: &Path,
    version_id: &str,
) -> Result<LaunchPreparation, String> {
    load_launch_preparation_with_override(
        shared_root,
        instance_directory,
        game_directory,
        version_id,
        None,
    )
}

fn load_launch_preparation_with_override(
    shared_root: &Path,
    instance_directory: &Path,
    game_directory: &Path,
    version_id: &str,
    loader_json_override: Option<&Path>,
) -> Result<LaunchPreparation, String> {
    let shared_root = shared_root
        .canonicalize()
        .map_err(|error| format!("共享 Vanilla 目录不存在 {}：{error}", shared_root.display()))?;
    let instance_root = instance_directory
        .canonicalize()
        .map_err(|error| format!("实例目录不存在 {}：{error}", instance_directory.display()))?;
    let game_root = canonical_within(game_directory, &instance_root, "实例游戏目录")?;

    let storage = storage_segment(version_id);
    let version_directory = game_root.join("versions").join(&storage);
    let version_json_path = canonical_within(
        &version_directory.join(format!("{storage}.json")),
        &game_root,
        "版本 JSON",
    )?;
    let launch_json_path = match loader_json_override {
        Some(path) => canonical_within(path, &game_root, "加载器启动配置")?,
        None => version_json_path.clone(),
    };

    let installation_state_path = game_root.join(INSTALL_STATE_FILE);
    let state_bytes = fs::read(&installation_state_path).map_err(|error| {
        format!(
            "实例尚未完成 Minecraft {version_id} 的 Vanilla 安装（读取 {} 失败：{error}）",
            installation_state_path.display()
        )
    })?;
    let state: PersistedInstallations = serde_json::from_slice(&state_bytes)
        .map_err(|_| "实例的 Vanilla 安装状态文件损坏，无法安全启动".to_string())?;
    if state.schema_version != 1 {
        return Err(format!(
            "实例 Vanilla 安装状态版本不受支持：{}",
            state.schema_version
        ));
    }
    let record = state.installations.get(version_id).ok_or_else(|| {
        format!("实例配置的 Minecraft {version_id} 尚未安装或安装记录缺失，请先在下载页完成安装")
    })?;
    if record.version_id != version_id {
        return Err(format!(
            "实例安装记录版本不一致：期望 {version_id}，记录为 {}",
            record.version_id
        ));
    }

    let version_bytes = fs::read(&launch_json_path)
        .map_err(|error| format!("读取版本 JSON {} 失败：{error}", launch_json_path.display()))?;
    let raw: Value = serde_json::from_slice(&version_bytes)
        .map_err(|error| format!("解析版本 JSON 失败：{error}"))?;
    let fields: ResolvedFields = serde_json::from_value(raw.clone())
        .map_err(|error| format!("版本 JSON 缺少启动必需字段：{error}"))?;
    if fields.id != version_id {
        return Err(format!(
            "版本 JSON ID 不一致：实例要求 {version_id}，文件为 {}",
            fields.id
        ));
    }
    if fields.main_class.trim().is_empty() {
        return Err("版本 JSON 缺少 mainClass，无法启动".to_string());
    }
    let version_type = if fields.version_type.trim().is_empty() {
        "release".to_string()
    } else {
        fields.version_type.clone()
    };
    let asset_index_id = validate_version_id(&fields.asset_index.id)?;
    let asset_storage = storage_segment(&asset_index_id);
    let asset_index_path = canonical_within(
        &shared_root
            .join("assets")
            .join("indexes")
            .join(format!("{asset_storage}.json")),
        &shared_root,
        "资源索引",
    )?;
    let expected_index_sha1 = fields.asset_index.sha1.trim();
    if expected_index_sha1.is_empty() || !file_matches(&asset_index_path, expected_index_sha1) {
        return Err(format!("资源索引 {asset_index_id} 缺失或 SHA-1 校验失败"));
    }
    let asset_bytes =
        fs::read(&asset_index_path).map_err(|error| format!("读取资源索引失败：{error}"))?;
    if fields.asset_index.size > 0 && asset_bytes.len() as u64 != fields.asset_index.size {
        return Err(format!(
            "资源索引 {asset_index_id} 大小不符：期望 {}，实际 {}",
            fields.asset_index.size,
            asset_bytes.len()
        ));
    }
    let raw_assets: RawAssetIndex = serde_json::from_slice(&asset_bytes)
        .map_err(|error| format!("解析资源索引失败：{error}"))?;
    let asset_index = AssetIndexInfo {
        id: asset_index_id,
        path: asset_index_path,
        objects: raw_assets.objects,
        virtual_assets: raw_assets.virtual_assets,
        map_to_resources: raw_assets.map_to_resources,
    };
    let resolved = ResolvedVersion {
        id: fields.id,
        version_type,
        main_class: Some(fields.main_class),
        assets: fields.assets,
        asset_index: Some(fields.asset_index),
        client: fields.downloads.get("client").cloned(),
        libraries: fields.libraries,
        raw,
    };
    let target = TargetPlatform::current();
    let plan = build_install_plan(
        &resolved,
        &asset_index,
        &shared_root,
        &instance_root,
        &target,
    )?;
    validate_plan_paths(&plan, &shared_root, &game_root, &version_json_path)?;
    let logging_config = parse_logging_config(&resolved.raw, &shared_root)?;
    Ok(LaunchPreparation {
        plan,
        asset_index,
        installed_native_files: record.native_files,
        logging_config,
    })
}

fn parse_logging_config(raw: &Value, shared_root: &Path) -> Result<Option<LoggingConfig>, String> {
    let Some(client) = raw.get("logging").and_then(|logging| logging.get("client")) else {
        return Ok(None);
    };
    if client.is_null() {
        return Ok(None);
    }
    let argument = client
        .get("argument")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "版本 JSON 的 logging.client 缺少 argument".to_string())?;
    let file = client
        .get("file")
        .ok_or_else(|| "版本 JSON 的 logging.client 缺少 file".to_string())?;
    let id = file
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| "版本 JSON 的日志配置缺少 id".to_string())?;
    let relative_id = safe_relative_path(id)?;
    let url = file
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "版本 JSON 的日志配置缺少下载地址".to_string())?;
    let sha1 = normalize_sha1(file.get("sha1").and_then(Value::as_str).unwrap_or_default())?;
    let size = file.get("size").and_then(Value::as_u64).unwrap_or(0);
    let path = shared_root
        .join("assets")
        .join("log_configs")
        .join(relative_id);
    Ok(Some(LoggingConfig {
        argument: argument.to_string(),
        path,
        url: url.to_string(),
        sha1,
        size,
    }))
}

async fn ensure_logging_config(
    shared: &Arc<GameShared>,
    app: Option<&AppHandle>,
    job_id: &str,
    logging: &LoggingConfig,
    secrets: &[String],
) -> Result<(), String> {
    if file_matches(&logging.path, &logging.sha1)
        && (logging.size == 0
            || fs::metadata(&logging.path)
                .map(|metadata| metadata.len() == logging.size)
                .unwrap_or(false))
    {
        return Ok(());
    }
    update_snapshot(shared, app, job_id, |snapshot| {
        snapshot.message = "正在补全并校验 Mojang 官方日志配置…".to_string();
    });
    let client = make_client()?;
    let cancelled = AtomicBool::new(false);
    let bytes = fetch_bytes_with_retry(&client, &logging.url, Some(&logging.sha1), &cancelled)
        .await
        .map_err(|error| match error {
            DownloadError::Failed(message) => format!("下载 Mojang 日志配置失败：{message}"),
            DownloadError::Cancelled | DownloadError::Stopped => {
                "下载 Mojang 日志配置已取消".to_string()
            }
        })?;
    if logging.size > 0 && bytes.len() as u64 != logging.size {
        return Err(format!(
            "Mojang 日志配置大小不符：期望 {}，实际 {}",
            logging.size,
            bytes.len()
        ));
    }
    write_atomic_bytes(&logging.path, &bytes)?;
    if !file_matches(&logging.path, &logging.sha1) {
        return Err("Mojang 日志配置写入后 SHA-1 校验失败".to_string());
    }
    append_log(
        shared,
        app,
        job_id,
        "launcher",
        "已补全 Mojang 官方日志配置并通过 SHA-1 校验",
        secrets,
    );
    Ok(())
}

fn canonical_within(path: &Path, root: &Path, label: &str) -> Result<PathBuf, String> {
    let canonical = path
        .canonicalize()
        .map_err(|error| format!("{label}不存在或不可访问（{}）：{error}", path.display()))?;
    if !canonical.starts_with(root) {
        return Err(format!("{label}路径越出实例或共享目录：{}", path.display()));
    }
    Ok(canonical)
}

fn validate_plan_paths(
    plan: &InstallPlan,
    shared_root: &Path,
    game_root: &Path,
    version_json_path: &Path,
) -> Result<(), String> {
    if plan.version_id.trim().is_empty() || plan.version_type.trim().is_empty() {
        return Err("安装计划缺少版本标识或版本类型".to_string());
    }
    canonical_within(&plan.client_shared_path, shared_root, "共享客户端 JAR")?;
    canonical_within(&plan.client_instance_path, game_root, "实例客户端 JAR")?;
    canonical_within(&plan.natives_directory, game_root, "原生库目录")?;
    let planned_json =
        canonical_within(&plan.version_json_instance_path, game_root, "计划版本 JSON")?;
    if planned_json != version_json_path {
        return Err("版本 JSON 路径与官方安装计划不一致".to_string());
    }
    for task in &plan.tasks {
        canonical_within(&task.destination, shared_root, "共享依赖文件")?;
    }
    for archive in &plan.native_archives {
        canonical_within(&archive.archive_path, shared_root, "原生库压缩包")?;
    }
    Ok(())
}

fn verify_file_task(task: &FileTask) -> Result<(), String> {
    verify_file(&task.destination, &task.sha1, task.size, &task.label)
}

fn verify_file(
    path: &Path,
    expected_sha1: &str,
    expected_size: u64,
    label: &str,
) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("安装文件缺失：{label}（{}）", path.display()));
    }
    if !expected_sha1.trim().is_empty() {
        if !file_matches(path, expected_sha1) {
            return Err(format!("文件 SHA-1 校验失败：{label}"));
        }
    } else if expected_size > 0 {
        let metadata =
            fs::metadata(path).map_err(|error| format!("读取文件信息失败 {label}：{error}"))?;
        if metadata.len() != expected_size {
            return Err(format!(
                "文件大小不符：{label}（期望 {expected_size}，实际 {}）",
                metadata.len()
            ));
        }
    }
    Ok(())
}

fn verify_client_copy(plan: &InstallPlan) -> Result<(), String> {
    let client_task = plan
        .tasks
        .iter()
        .find(|task| task.kind == FileKind::Client)
        .ok_or_else(|| "安装计划缺少客户端 JAR 校验记录".to_string())?;
    verify_file(
        &plan.client_instance_path,
        &client_task.sha1,
        client_task.size,
        "实例客户端 JAR",
    )
}

fn build_resource_checks(
    plan: &InstallPlan,
    asset_index: &AssetIndexInfo,
) -> Result<Vec<(PathBuf, String)>, String> {
    if !asset_index.map_to_resources && !asset_index.virtual_assets {
        return Ok(Vec::new());
    }
    let mut checks = Vec::with_capacity(plan.resource_copies.len());
    for copy in &plan.resource_copies {
        let object = asset_index
            .objects
            .get(&copy.logical_name)
            .ok_or_else(|| format!("资源索引缺少旧版资源 {}", copy.logical_name))?;
        let expected_hash = object.hash.trim().to_ascii_lowercase();
        if expected_hash.len() != 40 || !expected_hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(format!("旧版资源校验值无效：{}", copy.logical_name));
        }
        checks.push((
            safe_join(Path::new("__RESOURCES_PLACEHOLDER__"), &copy.logical_name)?,
            expected_hash,
        ));
    }
    Ok(checks)
}

fn verify_resources(plan: &InstallPlan, checks: &[(PathBuf, String)]) -> Result<(), String> {
    let Some(game_directory) = plan
        .client_instance_path
        .parent()
        .and_then(|path| path.parent())
        .and_then(|path| path.parent())
    else {
        return Err("无法确定实例游戏目录".to_string());
    };
    let resources_root = game_directory.join("resources");
    for (placeholder_path, expected_hash) in checks {
        let relative = placeholder_path
            .strip_prefix("__RESOURCES_PLACEHOLDER__")
            .map_err(|_| "旧版资源相对路径无效".to_string())?;
        let destination = safe_join(
            &resources_root,
            &relative.to_string_lossy().replace('\\', "/"),
        )?;
        verify_file(&destination, expected_hash, 0, "旧版资源文件")?;
    }
    Ok(())
}

fn verify_natives(
    plan: &InstallPlan,
    installed_native_files: Option<u64>,
) -> Result<Option<u64>, String> {
    if plan.native_archives.is_empty() {
        if installed_native_files.unwrap_or(0) > 0 {
            return Err("安装记录声明了原生文件，但版本安装计划不包含原生库".to_string());
        }
        return Ok(Some(0));
    }
    if !plan.natives_directory.is_dir() {
        return Err(format!(
            "原生库目录缺失：{}",
            plan.natives_directory.display()
        ));
    }
    let temp_root = std::env::temp_dir().join(format!(
        "lumen-native-verify-{}-{}-{}",
        std::process::id(),
        now_millis(),
        NEXT_VALIDATION_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let _guard = TempDirectoryGuard(temp_root.clone());
    fs::create_dir_all(&temp_root)
        .map_err(|error| format!("创建原生库校验临时目录失败：{error}"))?;
    for archive in &plan.native_archives {
        extract_archive(&archive.archive_path, &temp_root, &archive.excludes, false)?;
    }
    let expected = collect_relative_files(&temp_root)?;
    if expected.is_empty() {
        return Err("原生库压缩包没有提取出任何文件".to_string());
    }
    if let Some(installed_count) = installed_native_files {
        if installed_count > 0 && installed_count != expected.len() as u64 {
            return Err(format!(
                "安装记录中的原生文件数量不一致：记录 {installed_count}，期望 {}",
                expected.len()
            ));
        }
    }
    let actual = collect_relative_files(&plan.natives_directory)?;
    for (relative, expected_path) in &expected {
        let actual_path = actual
            .get(relative)
            .ok_or_else(|| format!("原生库文件缺失：{}", relative.display()))?;
        let expected_hash =
            sha1_file(expected_path).map_err(|error| format!("计算原生库校验值失败：{error}"))?;
        let actual_hash =
            sha1_file(actual_path).map_err(|error| format!("计算实例原生库校验值失败：{error}"))?;
        if !expected_hash.eq_ignore_ascii_case(&actual_hash) {
            return Err(format!("实例原生库文件校验失败：{}", relative.display()));
        }
    }
    Ok(Some(expected.len() as u64))
}

struct TempDirectoryGuard(PathBuf);

impl Drop for TempDirectoryGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn collect_relative_files(root: &Path) -> Result<HashMap<PathBuf, PathBuf>, String> {
    let mut files = HashMap::new();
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
                let relative = entry
                    .path()
                    .strip_prefix(root)
                    .map_err(|_| "原生库相对路径无效".to_string())?
                    .to_path_buf();
                files.insert(relative, entry.path());
            }
        }
    }
    Ok(files)
}

fn build_launch_spec(
    shared_root: &Path,
    instance: &ManagedInstance,
    preparation: &LaunchPreparation,
    java_executable: PathBuf,
    identity: &GameIdentity,
    target: &TargetPlatform,
) -> Result<LaunchSpec, String> {
    let plan = &preparation.plan;
    let main_class = plan
        .resolved_json
        .get("mainClass")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "版本 JSON 缺少 mainClass".to_string())?;
    let game_directory = resolve_game_directory(instance)?;
    let shared_assets = shared_root.join("assets");
    let legacy_assets =
        preparation.asset_index.map_to_resources || preparation.asset_index.virtual_assets;
    let game_assets = if legacy_assets {
        game_directory.join("resources")
    } else {
        shared_assets.clone()
    };
    let native_archives = plan
        .native_archives
        .iter()
        .map(|archive| archive.archive_path.clone())
        .collect::<HashSet<_>>();
    let mut classpath_paths = plan
        .tasks
        .iter()
        .filter(|task| {
            task.kind == FileKind::Library && !native_archives.contains(&task.destination)
        })
        .map(|task| task.destination.clone())
        .collect::<Vec<_>>();
    classpath_paths.push(plan.client_instance_path.clone());
    if classpath_paths.is_empty() {
        return Err("版本 Classpath 为空".to_string());
    }
    let separator = if cfg!(windows) { ";" } else { ":" };
    let classpath = classpath_paths
        .iter()
        .map(|path| path_for_command(path))
        .collect::<Vec<_>>()
        .join(separator);
    let mut values = placeholder_values(
        plan,
        identity,
        &game_directory,
        &shared_assets,
        &game_assets,
        shared_root,
        &classpath,
        separator,
    );
    if let Some(logging) = &preparation.logging_config {
        values.insert("path".to_string(), path_for_command(&logging.path));
    }
    let jvm_arguments = build_jvm_arguments(
        &plan.resolved_json,
        target,
        &values,
        instance.memory_mb,
        preparation.logging_config.as_ref(),
    )?;
    let game_arguments = build_game_arguments(&plan.resolved_json, target, &values)?;
    let mut arguments = jvm_arguments;
    arguments.push(main_class.to_string());
    arguments.extend(game_arguments);
    Ok(LaunchSpec {
        executable: java_executable,
        arguments,
        working_directory: PathBuf::from(path_for_command(&game_directory)),
    })
}

fn path_for_command(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return rest.to_string();
        }
    }
    text.into_owned()
}

#[allow(clippy::too_many_arguments)]
fn placeholder_values(
    plan: &InstallPlan,
    identity: &GameIdentity,
    game_directory: &Path,
    shared_assets: &Path,
    game_assets: &Path,
    shared_root: &Path,
    classpath: &str,
    classpath_separator: &str,
) -> HashMap<String, String> {
    let mut values = HashMap::new();
    values.insert("auth_player_name".to_string(), identity.name.clone());
    values.insert("auth_uuid".to_string(), identity.uuid.clone());
    values.insert(
        "auth_access_token".to_string(),
        identity.access_token.clone(),
    );
    values.insert("auth_session".to_string(), identity.legacy_session());
    values.insert("auth_xuid".to_string(), identity.xuid.clone());
    values.insert("clientid".to_string(), identity.client_id.clone());
    values.insert("user_type".to_string(), identity.user_type.clone());
    values.insert("user_properties".to_string(), "{}".to_string());
    values.insert("version_name".to_string(), plan.version_id.clone());
    values.insert("version_type".to_string(), plan.version_type.clone());
    values.insert(
        "game_directory".to_string(),
        path_for_command(game_directory),
    );
    values.insert("assets_root".to_string(), path_for_command(shared_assets));
    values.insert("game_assets".to_string(), path_for_command(game_assets));
    values.insert("assets_index_name".to_string(), plan.asset_index_id.clone());
    values.insert(
        "natives_directory".to_string(),
        path_for_command(&plan.natives_directory),
    );
    values.insert("launcher_name".to_string(), LAUNCHER_NAME.to_string());
    values.insert(
        "launcher_version".to_string(),
        env!("CARGO_PKG_VERSION").to_string(),
    );
    values.insert("classpath".to_string(), classpath.to_string());
    values.insert(
        "classpath_separator".to_string(),
        classpath_separator.to_string(),
    );
    values.insert(
        "library_directory".to_string(),
        path_for_command(&shared_root.join("libraries")),
    );
    values.insert("resolution_width".to_string(), "854".to_string());
    values.insert("resolution_height".to_string(), "480".to_string());
    values.insert("profile_name".to_string(), plan.version_id.clone());
    values.insert("quickPlayPath".to_string(), String::new());
    values.insert("quickPlaySingleplayer".to_string(), String::new());
    values.insert("quickPlayMultiplayer".to_string(), String::new());
    values.insert("quickPlayRealms".to_string(), String::new());
    values
}

fn build_jvm_arguments(
    raw: &Value,
    target: &TargetPlatform,
    values: &HashMap<String, String>,
    memory_mb: u32,
    logging_config: Option<&LoggingConfig>,
) -> Result<Vec<String>, String> {
    let mut arguments = Vec::new();
    let minimum_memory = memory_mb.min(1024).max(64);
    arguments.push(format!("-Xms{minimum_memory}M"));
    arguments.push(format!("-Xmx{memory_mb}M"));

    if let Some(entries) = raw
        .get("arguments")
        .and_then(|arguments| arguments.get("jvm"))
        .and_then(Value::as_array)
    {
        let templated = evaluate_argument_entries(entries, target, values)?;
        let mut iter = templated.into_iter();
        while let Some(argument) = iter.next() {
            if argument.starts_with("-Xms") || argument.starts_with("-Xmx") {
                continue;
            }
            if matches!(argument.as_str(), "-cp" | "-classpath") {
                let Some(value) = iter.next() else {
                    return Err("版本 JVM 参数中的 Classpath 标志缺少值".to_string());
                };
                arguments.push(argument);
                arguments.push(value);
                continue;
            }
            arguments.push(argument);
        }
    }

    if let Some(logging) = logging_config {
        let rendered = substitute_placeholders(&logging.argument, values)?;
        if !arguments.iter().any(|argument| argument == &rendered) {
            arguments.push(rendered);
        }
    }
    if !has_classpath_flag(&arguments) {
        arguments.push("-cp".to_string());
        arguments.push(
            values
                .get("classpath")
                .cloned()
                .ok_or_else(|| "缺少 Classpath 占位符值".to_string())?,
        );
    }
    if !arguments
        .iter()
        .any(|argument| argument.starts_with("-Djava.library.path="))
    {
        let natives = values
            .get("natives_directory")
            .ok_or_else(|| "缺少原生库目录占位符值".to_string())?;
        arguments.push(format!("-Djava.library.path={natives}"));
    }
    if !arguments
        .iter()
        .any(|argument| argument.starts_with("-Dminecraft.launcher.brand="))
    {
        arguments.push(format!("-Dminecraft.launcher.brand={LAUNCHER_NAME}"));
    }
    if !arguments
        .iter()
        .any(|argument| argument.starts_with("-Dminecraft.launcher.version="))
    {
        arguments.push(format!(
            "-Dminecraft.launcher.version={}",
            env!("CARGO_PKG_VERSION")
        ));
    }
    Ok(arguments)
}

fn has_classpath_flag(arguments: &[String]) -> bool {
    arguments.iter().any(|argument| {
        matches!(argument.as_str(), "-cp" | "-classpath")
            || argument.starts_with("-cp=")
            || argument.starts_with("-classpath=")
    })
}

fn build_game_arguments(
    raw: &Value,
    target: &TargetPlatform,
    values: &HashMap<String, String>,
) -> Result<Vec<String>, String> {
    if let Some(entries) = raw
        .get("arguments")
        .and_then(|arguments| arguments.get("game"))
        .and_then(Value::as_array)
    {
        let arguments = evaluate_argument_entries(entries, target, values)?;
        if arguments.is_empty() {
            return Err("版本的 Minecraft 游戏参数为空".to_string());
        }
        return Ok(arguments);
    }
    let legacy = raw
        .get("minecraftArguments")
        .and_then(Value::as_str)
        .ok_or_else(|| "版本 JSON 缺少 arguments.game 或 minecraftArguments".to_string())?;
    let mut arguments = Vec::new();
    for token in legacy.split_whitespace() {
        arguments.push(substitute_placeholders(token, values)?);
    }
    if arguments.is_empty() {
        return Err("版本的旧式 Minecraft 游戏参数为空".to_string());
    }
    Ok(arguments)
}

fn evaluate_argument_entries(
    entries: &[Value],
    target: &TargetPlatform,
    values: &HashMap<String, String>,
) -> Result<Vec<String>, String> {
    let mut arguments = Vec::new();
    for entry in entries {
        match entry {
            Value::String(template) => {
                arguments.push(substitute_placeholders(template, values)?);
            }
            Value::Object(object) => {
                let rules = match object.get("rules") {
                    Some(value) => Some(
                        serde_json::from_value::<Vec<Rule>>(value.clone())
                            .map_err(|error| format!("启动参数规则无效：{error}"))?,
                    ),
                    None => None,
                };
                if !rules_allow(rules.as_deref(), target)? {
                    continue;
                }
                let value = object
                    .get("value")
                    .ok_or_else(|| "启动参数规则项缺少 value".to_string())?;
                match value {
                    Value::String(template) => {
                        arguments.push(substitute_placeholders(template, values)?);
                    }
                    Value::Array(items) => {
                        for item in items {
                            let template = item
                                .as_str()
                                .ok_or_else(|| "启动参数 value 数组包含非字符串项".to_string())?;
                            arguments.push(substitute_placeholders(template, values)?);
                        }
                    }
                    _ => return Err("启动参数 value 必须是字符串或字符串数组".to_string()),
                }
            }
            _ => return Err("启动参数项必须是字符串或规则对象".to_string()),
        }
    }
    Ok(arguments)
}

fn substitute_placeholders(
    template: &str,
    values: &HashMap<String, String>,
) -> Result<String, String> {
    let mut result = String::with_capacity(template.len());
    let mut cursor = 0_usize;
    while let Some(start_offset) = template[cursor..].find("${") {
        let start = cursor + start_offset;
        result.push_str(&template[cursor..start]);
        let key_start = start + 2;
        let Some(end_offset) = template[key_start..].find('}') else {
            return Err(format!("启动参数包含未闭合的占位符：{template}"));
        };
        let end = key_start + end_offset;
        let key = &template[key_start..end];
        let value = values
            .get(key)
            .ok_or_else(|| format!("启动参数包含未知占位符：${{{key}}}"))?;
        result.push_str(value);
        cursor = end + 1;
    }
    result.push_str(&template[cursor..]);
    Ok(result)
}

async fn spawn_tracked_process(
    shared: Arc<GameShared>,
    app: Option<AppHandle>,
    job_id: String,
    instance_id: String,
    instance_name: String,
    version_id: String,
    mut command: Command,
    secrets: Arc<Vec<String>>,
) -> Result<GameLaunchSnapshot, String> {
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动 Java 进程：{error}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let started_at = now_millis();
    let (stop_sender, stop_receiver) = oneshot::channel();
    let snapshot = GameLaunchSnapshot {
        job_id: job_id.clone(),
        instance_id,
        instance_name,
        version_id,
        status: "running".to_string(),
        message: "Minecraft 已启动，正在捕获游戏日志".to_string(),
        progress: 100.0,
        pid,
        started_at: Some(started_at),
        ended_at: None,
        duration_ms: None,
        exit_code: None,
        error: None,
        updated_at: started_at,
    };
    {
        let mut state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.snapshot = Some(snapshot.clone());
        state.stop_sender = Some(stop_sender);
    }
    emit_snapshot(app.as_ref(), &snapshot);
    append_log(
        &shared,
        app.as_ref(),
        &job_id,
        "launcher",
        &format!(
            "Minecraft 进程已启动{}",
            pid.map(|value| format!("（PID {value}）"))
                .unwrap_or_default()
        ),
        &secrets,
    );

    let stdout_task = stdout.map(|reader| {
        let shared = shared.clone();
        let app = app.clone();
        let job_id = job_id.clone();
        let secrets = secrets.clone();
        tokio::spawn(async move {
            let _ = read_stream(reader, "stdout", shared, app, job_id, secrets).await;
        })
    });
    let stderr_task = stderr.map(|reader| {
        let shared = shared.clone();
        let app = app.clone();
        let job_id = job_id.clone();
        let secrets = secrets.clone();
        tokio::spawn(async move {
            let _ = read_stream(reader, "stderr", shared, app, job_id, secrets).await;
        })
    });
    let monitor_shared = shared.clone();
    let monitor_app = app.clone();
    tokio::spawn(async move {
        monitor_process(
            monitor_shared,
            monitor_app,
            child,
            stop_receiver,
            job_id,
            started_at,
            stdout_task,
            stderr_task,
            secrets,
        )
        .await;
    });
    Ok(snapshot)
}

async fn read_stream<R>(
    reader: R,
    stream_name: &str,
    shared: Arc<GameShared>,
    app: Option<AppHandle>,
    job_id: String,
    secrets: Arc<Vec<String>>,
) -> Result<(), String>
where
    R: AsyncRead + Unpin,
{
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let read = reader
            .read_until(b'\n', &mut buffer)
            .await
            .map_err(|error| format!("读取 Minecraft 日志失败：{error}"))?;
        if read == 0 {
            break;
        }
        let line = decode_process_line(&buffer[..read]);
        append_log(&shared, app.as_ref(), &job_id, stream_name, &line, &secrets);
    }
    Ok(())
}

#[cfg(windows)]
fn decode_process_line(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    const CP_ACP: u32 = 0;
    let required = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        )
    };
    if required > 0 {
        let mut wide = vec![0_u16; required as usize];
        let written = unsafe {
            MultiByteToWideChar(
                CP_ACP,
                0,
                bytes.as_ptr(),
                bytes.len() as i32,
                wide.as_mut_ptr(),
                wide.len() as i32,
            )
        };
        if written > 0 {
            return String::from_utf16_lossy(&wide[..written as usize]);
        }
    }
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(not(windows))]
fn decode_process_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        code_page: u32,
        flags: u32,
        multi_byte_str: *const u8,
        multi_byte: i32,
        wide_char_str: *mut u16,
        wide_char: i32,
    ) -> i32;
}

#[allow(clippy::too_many_arguments)]
async fn monitor_process(
    shared: Arc<GameShared>,
    app: Option<AppHandle>,
    mut child: Child,
    mut stop_receiver: oneshot::Receiver<()>,
    job_id: String,
    started_at: u64,
    stdout_task: Option<tokio::task::JoinHandle<()>>,
    stderr_task: Option<tokio::task::JoinHandle<()>>,
    secrets: Arc<Vec<String>>,
) {
    let mut stop_requested = false;
    let mut kill_sent_at: Option<Instant> = None;
    let exit = loop {
        if !stop_requested && stop_receiver.try_recv().is_ok() {
            stop_requested = true;
            kill_sent_at = Some(Instant::now());
            append_log(
                &shared,
                app.as_ref(),
                &job_id,
                "launcher",
                "收到停止请求，正在结束 Minecraft 进程",
                &secrets,
            );
            update_snapshot(&shared, app.as_ref(), &job_id, |snapshot| {
                snapshot.status = "stopping".to_string();
                snapshot.message = "正在结束 Minecraft 游戏进程…".to_string();
            });
            let _ = child.start_kill();
        }
        if let Some(kill_started) = kill_sent_at {
            if kill_started.elapsed() >= STOP_GRACE {
                let _ = child.start_kill();
                kill_sent_at = Some(Instant::now());
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(error) => break Err(error.to_string()),
        }
        if stop_requested {
            tokio::time::sleep(Duration::from_millis(100)).await;
        } else {
            tokio::select! {
                result = &mut stop_receiver => {
                    if result.is_ok() {
                        stop_requested = true;
                        kill_sent_at = Some(Instant::now());
                        append_log(
                            &shared,
                            app.as_ref(),
                            &job_id,
                            "launcher",
                            "收到停止请求，正在结束 Minecraft 进程",
                            &secrets,
                        );
                        update_snapshot(
                            &shared,
                            app.as_ref(),
                            &job_id,
                            |snapshot| {
                                snapshot.status = "stopping".to_string();
                                snapshot.message = "正在结束 Minecraft 游戏进程…".to_string();
                            },
                        );
                        let _ = child.start_kill();
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis(100)) => {}
            }
        }
    };
    if !stop_requested && stop_receiver.try_recv().is_ok() {
        stop_requested = true;
    }

    finish_reader_task(stdout_task).await;
    finish_reader_task(stderr_task).await;
    let ended_at = now_millis();
    let duration_ms = ended_at.saturating_sub(started_at);
    match exit {
        Ok(status) if stop_requested => {
            append_log(
                &shared,
                app.as_ref(),
                &job_id,
                "launcher",
                "Minecraft 进程已由用户停止",
                &secrets,
            );
            update_snapshot(&shared, app.as_ref(), &job_id, |snapshot| {
                snapshot.status = "stopped".to_string();
                snapshot.message = "游戏已被用户停止".to_string();
                snapshot.exit_code = status.code();
                snapshot.ended_at = Some(ended_at);
                snapshot.duration_ms = Some(duration_ms);
                snapshot.error = None;
            });
        }
        Ok(status) if status.success() => {
            append_log(
                &shared,
                app.as_ref(),
                &job_id,
                "launcher",
                "Minecraft 已正常退出（退出码 0）",
                &secrets,
            );
            update_snapshot(&shared, app.as_ref(), &job_id, |snapshot| {
                snapshot.status = "normal_exit".to_string();
                snapshot.message = "Minecraft 已正常退出".to_string();
                snapshot.exit_code = status.code();
                snapshot.ended_at = Some(ended_at);
                snapshot.duration_ms = Some(duration_ms);
                snapshot.error = None;
            });
        }
        Ok(status) => {
            let code_text = status
                .code()
                .map(|code| format!("退出码 {code}"))
                .unwrap_or_else(|| "进程被系统终止".to_string());
            append_log(
                &shared,
                app.as_ref(),
                &job_id,
                "launcher",
                &format!("Minecraft 异常退出：{code_text}"),
                &secrets,
            );
            update_snapshot(&shared, app.as_ref(), &job_id, |snapshot| {
                snapshot.status = "abnormal_exit".to_string();
                snapshot.message = format!("Minecraft 异常退出（{code_text}）");
                snapshot.exit_code = status.code();
                snapshot.ended_at = Some(ended_at);
                snapshot.duration_ms = Some(duration_ms);
                snapshot.error = Some("Minecraft 游戏进程异常退出".to_string());
            });
        }
        Err(error) => {
            let message = format!("无法读取 Minecraft 进程退出状态：{error}");
            append_log(
                &shared,
                app.as_ref(),
                &job_id,
                "launcher",
                &message,
                &secrets,
            );
            update_snapshot(&shared, app.as_ref(), &job_id, |snapshot| {
                snapshot.status = "abnormal_exit".to_string();
                snapshot.message = "无法读取 Minecraft 退出状态".to_string();
                snapshot.ended_at = Some(ended_at);
                snapshot.duration_ms = Some(duration_ms);
                snapshot.error = Some(message.clone());
            });
        }
    }
    let mut state = shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.stop_sender = None;
}

async fn finish_reader_task(task: Option<tokio::task::JoinHandle<()>>) {
    let Some(mut task) = task else {
        return;
    };
    if tokio::time::timeout(Duration::from_secs(3), &mut task)
        .await
        .is_err()
    {
        task.abort();
        let _ = task.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vanilla::download::sha1_bytes;
    use serde_json::json;
    use std::io::Write;
    use std::sync::atomic::AtomicU64;

    static NEXT_TEMP_ROOT: AtomicU64 = AtomicU64::new(0);

    struct TempRoot {
        path: PathBuf,
    }

    impl TempRoot {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "lumen-game-tests-{label}-{}-{}-{}",
                std::process::id(),
                now_millis(),
                NEXT_TEMP_ROOT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create temp test root");
            Self { path }
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn windows_target() -> TargetPlatform {
        TargetPlatform {
            os_name: "windows".to_string(),
            os_version: "10.0".to_string(),
            arch: "x86_64".to_string(),
            arch_bits: "64".to_string(),
            is_arm64: false,
        }
    }

    fn identity(token: &str) -> GameIdentity {
        GameIdentity {
            uuid: "0123456789abcdef0123456789abcdef".to_string(),
            name: "TestPlayer".to_string(),
            access_token: token.to_string(),
            xuid: "123456789".to_string(),
            user_type: "msa".to_string(),
            client_id: "client-id".to_string(),
        }
    }

    fn placeholder_map() -> HashMap<String, String> {
        let mut values = HashMap::new();
        values.insert("auth_player_name".to_string(), "TestPlayer".to_string());
        values.insert("auth_uuid".to_string(), identity("token-123").uuid);
        values.insert("auth_access_token".to_string(), "token-123".to_string());
        values.insert(
            "auth_session".to_string(),
            "token:token-123:test".to_string(),
        );
        values.insert("auth_xuid".to_string(), "123456789".to_string());
        values.insert("clientid".to_string(), "client-id".to_string());
        values.insert("user_type".to_string(), "msa".to_string());
        values.insert("version_name".to_string(), "1.21.1".to_string());
        values.insert("version_type".to_string(), "release".to_string());
        values.insert("game_directory".to_string(), "C:\\game".to_string());
        values.insert("assets_root".to_string(), "C:\\assets".to_string());
        values.insert("game_assets".to_string(), "C:\\resources".to_string());
        values.insert("assets_index_name".to_string(), "17".to_string());
        values.insert("natives_directory".to_string(), "C:\\natives".to_string());
        values.insert("launcher_name".to_string(), "LUMEN".to_string());
        values.insert(
            "launcher_version".to_string(),
            env!("CARGO_PKG_VERSION").to_string(),
        );
        values.insert("classpath".to_string(), "a.jar;b.jar".to_string());
        values.insert("classpath_separator".to_string(), ";".to_string());
        values.insert("library_directory".to_string(), "C:\\libraries".to_string());
        values
    }

    #[test]
    fn modern_and_legacy_arguments_are_data_driven() {
        let target = windows_target();
        let values = placeholder_map();
        let modern = json!({
            "arguments": {
                "game": [
                    "--username", "${auth_player_name}",
                    "--accessToken", "${auth_access_token}",
                    {"rules": [{"action": "allow", "os": {"name": "windows"}}], "value": ["--windows", "arg"]},
                    {"rules": [{"action": "allow", "os": {"name": "osx"}}], "value": "--osx"},
                    {"rules": [{"action": "allow", "features": {"is_demo_user": true}}], "value": "--demo"}
                ]
            }
        });
        let arguments = build_game_arguments(&modern, &target, &values).unwrap();
        assert_eq!(
            arguments,
            vec![
                "--username",
                "TestPlayer",
                "--accessToken",
                "token-123",
                "--windows",
                "arg"
            ]
        );

        let legacy = json!({
            "minecraftArguments": "${auth_player_name} ${auth_session} --gameDir ${game_directory} --assetsDir ${game_assets}"
        });
        let arguments = build_game_arguments(&legacy, &target, &values).unwrap();
        assert_eq!(arguments[0], "TestPlayer");
        assert_eq!(arguments[1], "token:token-123:test");
        assert_eq!(arguments[2], "--gameDir");
        assert_eq!(arguments[3], "C:\\game");
    }

    #[test]
    fn jvm_arguments_apply_rules_and_do_not_duplicate_classpath() {
        let target = windows_target();
        let values = placeholder_map();
        let raw = json!({
            "arguments": {
                "jvm": [
                    {"rules": [{"action": "allow", "os": {"name": "windows"}}], "value": "-Djava.library.path=${natives_directory}"},
                    "-Dminecraft.launcher.brand=${launcher_name}",
                    "-cp",
                    "${classpath}",
                    {"rules": [{"action": "allow", "features": {"is_demo_user": true}}], "value": "--should-not-exist"}
                ]
            }
        });
        let arguments = build_jvm_arguments(&raw, &target, &values, 4096, None).unwrap();
        assert!(arguments.contains(&"-Xmx4096M".to_string()));
        assert_eq!(
            arguments
                .iter()
                .filter(|argument| argument.as_str() == "-cp")
                .count(),
            1
        );
        assert!(arguments.contains(&"a.jar;b.jar".to_string()));
        assert!(!arguments
            .iter()
            .any(|argument| argument.contains("should-not-exist")));

        let mut values_with_path = values.clone();
        values_with_path.insert("path".to_string(), "C:\\logs\\client.xml".to_string());
        let logging = LoggingConfig {
            argument: "-Dlog4j.configurationFile=${path}".to_string(),
            path: PathBuf::from("C:\\logs\\client.xml"),
            url: String::new(),
            sha1: String::new(),
            size: 0,
        };
        let arguments =
            build_jvm_arguments(&raw, &target, &values_with_path, 4096, Some(&logging)).unwrap();
        assert!(arguments.contains(&"-Dlog4j.configurationFile=C:\\logs\\client.xml".to_string()));
    }

    #[test]
    fn unknown_placeholder_and_log_redaction_are_safe() {
        let values = placeholder_map();
        assert!(substitute_placeholders("${missing}", &values)
            .unwrap_err()
            .contains("未知占位符"));
        let secrets = vec![
            "token:secret-value:uuid".to_string(),
            "secret-value".to_string(),
        ];
        let sanitized = sanitize_log_line(
            "debug token:secret-value:uuid and secret-value plus \0nul",
            &secrets,
        );
        assert!(!sanitized.contains("secret-value"));
        assert!(!sanitized.contains('\0'));
        assert!(sanitized.contains("[已脱敏]"));
    }

    fn write_file(path: &Path, bytes: &[u8]) -> String {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        let mut file = fs::File::create(path).expect("create fixture file");
        file.write_all(bytes).expect("write fixture file");
        sha1_bytes(bytes)
    }

    struct InstallFixture {
        _root: TempRoot,
        app_data: PathBuf,
        instance_directory: PathBuf,
        game_directory: PathBuf,
        shared_root: PathBuf,
        instance: ManagedInstance,
        token: String,
    }

    fn create_install_fixture(version_id: &str) -> InstallFixture {
        let root = TempRoot::new("plan");
        let app_data = root.path.join("appdata");
        let shared_root = app_data.join("shared").join("vanilla");
        let instance_directory = app_data.join("instances").join("test-instance");
        let game_directory = instance_directory.join("game");
        let storage = storage_segment(version_id);
        let version_directory = game_directory.join("versions").join(&storage);
        let natives_directory = version_directory.join("natives");
        fs::create_dir_all(&natives_directory).unwrap();
        fs::create_dir_all(shared_root.join("libraries")).unwrap();
        fs::create_dir_all(shared_root.join("assets").join("objects")).unwrap();
        fs::create_dir_all(shared_root.join("clients").join(&storage)).unwrap();

        let client_bytes = b"client-jar-fixture";
        let client_hash = sha1_bytes(client_bytes);
        let client_shared = shared_root
            .join("clients")
            .join(&storage)
            .join(format!("{storage}.jar"));
        write_file(&client_shared, client_bytes);
        write_file(
            &version_directory.join(format!("{storage}.jar")),
            client_bytes,
        );

        let library_bytes = b"library-fixture";
        let library_hash = sha1_bytes(library_bytes);
        let library_rel = "example/lib/1/lib-1.jar";
        write_file(
            &shared_root.join("libraries").join(library_rel),
            library_bytes,
        );

        let resource_bytes = b"legacy-resource";
        let resource_hash = sha1_bytes(resource_bytes);
        let resource_object = shared_root
            .join("assets")
            .join("objects")
            .join(&resource_hash[..2])
            .join(&resource_hash);
        write_file(&resource_object, resource_bytes);
        write_file(
            &game_directory.join("resources").join("test.txt"),
            resource_bytes,
        );

        let asset_index = json!({
            "map_to_resources": true,
            "objects": {
                "test.txt": {"hash": resource_hash, "size": resource_bytes.len()}
            }
        });
        let asset_index_bytes = serde_json::to_vec(&asset_index).unwrap();
        let asset_index_hash = sha1_bytes(&asset_index_bytes);
        write_file(
            &shared_root
                .join("assets")
                .join("indexes")
                .join("legacy.json"),
            &asset_index_bytes,
        );

        let version_json = json!({
            "id": version_id,
            "type": "release",
            "mainClass": "example.Main",
            "assets": "legacy",
            "assetIndex": {
                "id": "legacy",
                "sha1": asset_index_hash,
                "size": asset_index_bytes.len(),
                "url": "https://example.invalid/legacy.json"
            },
            "downloads": {
                "client": {
                    "sha1": client_hash,
                    "size": client_bytes.len(),
                    "url": "https://example.invalid/client.jar"
                }
            },
            "libraries": [
                {
                    "name": "example:lib:1",
                    "downloads": {
                        "artifact": {
                            "path": library_rel,
                            "sha1": library_hash,
                            "size": library_bytes.len(),
                            "url": "https://example.invalid/lib-1.jar"
                        }
                    }
                }
            ],
            "minecraftArguments": "--username ${auth_player_name} --gameDir ${game_directory} --assetsDir ${game_assets}"
        });
        write_file(
            &version_directory.join(format!("{storage}.json")),
            &serde_json::to_vec_pretty(&version_json).unwrap(),
        );
        let mut installation_entries = serde_json::Map::new();
        installation_entries.insert(
            version_id.to_string(),
            json!({
                "versionId": version_id,
                "nativeFiles": 0
            }),
        );
        let installations = json!({
            "schemaVersion": 1,
            "installations": installation_entries
        });
        write_file(
            &game_directory.join(INSTALL_STATE_FILE),
            &serde_json::to_vec_pretty(&installations).unwrap(),
        );
        let instance = ManagedInstance {
            id: "test-instance".to_string(),
            name: "Test Instance".to_string(),
            minecraft_version: version_id.to_string(),
            memory_mb: 2048,
            java_path: String::new(),
            mod_loader: "vanilla".to_string(),
            mod_loader_version: String::new(),
            game_directory: game_directory.to_string_lossy().into_owned(),
            instance_directory: instance_directory.to_string_lossy().into_owned(),
            config_path: instance_directory
                .join("instance.json")
                .to_string_lossy()
                .into_owned(),
            created_at: 1,
            updated_at: 1,
        };
        let token = "test-access-token-should-not-leak".to_string();
        InstallFixture {
            _root: root,
            app_data,
            instance_directory,
            game_directory,
            shared_root,
            instance,
            token,
        }
    }

    #[tokio::test]
    async fn launch_plan_rejects_corrupted_installation_files() {
        let fixture = create_install_fixture("1.5.2");
        let manager = GameManager::new(fixture.app_data.clone());
        let job_id = "game-test";
        {
            let mut state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.snapshot = Some(GameLaunchSnapshot {
                job_id: job_id.to_string(),
                instance_id: fixture.instance.id.clone(),
                instance_name: fixture.instance.name.clone(),
                version_id: "1.5.2".to_string(),
                status: "validating".to_string(),
                message: String::new(),
                progress: 0.0,
                pid: None,
                started_at: None,
                ended_at: None,
                duration_ms: None,
                exit_code: None,
                error: None,
                updated_at: 0,
            });
        }
        let good = prepare_launch(
            &manager.shared,
            None,
            job_id,
            &fixture.instance,
            &[fixture.token.clone()],
        )
        .await
        .expect("valid installation");
        assert_eq!(good.plan.version_id, "1.5.2");

        let library = fixture
            .shared_root
            .join("libraries")
            .join("example/lib/1/lib-1.jar");
        fs::write(&library, b"corrupted").unwrap();
        let error = prepare_launch(
            &manager.shared,
            None,
            job_id,
            &fixture.instance,
            &[fixture.token.clone()],
        )
        .await
        .err()
        .expect("corruption must fail");
        assert!(error.contains("SHA-1"));
    }

    #[tokio::test]
    async fn loader_launch_profile_overrides_main_class_and_requires_installation() {
        let fixture = create_install_fixture("1.21.1");
        let manager = GameManager::new(fixture.app_data.clone());
        let mut loader_instance = fixture.instance.clone();
        loader_instance.mod_loader = "fabric".to_string();
        loader_instance.mod_loader_version = "0.20.1".to_string();

        let missing = prepare_launch(
            &manager.shared,
            None,
            "game-loader-test",
            &loader_instance,
            &[fixture.token.clone()],
        )
        .await
        .err()
        .expect("未安装 Fabric 时必须拒绝启动");
        assert!(missing.contains("Fabric Loader"));

        let storage = storage_segment("1.21.1");
        let vanilla_path = fixture
            .game_directory
            .join("versions")
            .join(&storage)
            .join(format!("{storage}.json"));
        let mut merged: Value = serde_json::from_slice(&fs::read(&vanilla_path).unwrap()).unwrap();
        merged["mainClass"] = json!("example.FabricMain");
        let loader_directory = fixture
            .game_directory
            .join("modloaders")
            .join("fabric")
            .join(storage_segment("0.20.1"));
        fs::create_dir_all(&loader_directory).unwrap();
        write_file(
            &loader_directory.join("launch.json"),
            &serde_json::to_vec_pretty(&merged).unwrap(),
        );

        let preparation = prepare_launch(
            &manager.shared,
            None,
            "game-loader-test",
            &loader_instance,
            &[fixture.token.clone()],
        )
        .await
        .expect("Fabric launch profile should load");
        assert_eq!(
            preparation.plan.resolved_json["mainClass"],
            json!("example.FabricMain")
        );
        let spec = build_launch_spec(
            &fixture.shared_root,
            &loader_instance,
            &preparation,
            PathBuf::from("java.exe"),
            &identity(&fixture.token),
            &windows_target(),
        )
        .expect("build Fabric launch spec");
        assert!(spec.arguments.contains(&"example.FabricMain".to_string()));
    }

    #[tokio::test]
    async fn forge_launch_profile_uses_offline_client_library_and_forge_arguments() {
        let fixture = create_install_fixture("1.21.1");
        let manager = GameManager::new(fixture.app_data.clone());
        let mut forge_instance = fixture.instance.clone();
        forge_instance.mod_loader = "forge".to_string();
        forge_instance.mod_loader_version = "52.1.22".to_string();

        let storage = storage_segment("1.21.1");
        let vanilla_path = fixture
            .game_directory
            .join("versions")
            .join(&storage)
            .join(format!("{storage}.json"));
        let mut merged: Value = serde_json::from_slice(&fs::read(&vanilla_path).unwrap()).unwrap();
        merged["mainClass"] = json!("cpw.mods.bootstraplauncher.BootstrapLauncher");
        merged["arguments"] = json!({
            "jvm": ["-DlibraryDirectory=${library_directory}"],
            "game": [
                "--launchTarget",
                "forgeclient",
                "--fml.forgeVersion",
                "52.1.22"
            ]
        });
        let forge_client = b"forge-client-library-fixture";
        let forge_client_path =
            "net/minecraftforge/forge/1.21.1-52.1.22/forge-1.21.1-52.1.22-client.jar";
        let forge_client_hash = write_file(
            &fixture
                .shared_root
                .join("libraries")
                .join(forge_client_path),
            forge_client,
        );
        merged["libraries"].as_array_mut().unwrap().push(json!({
            "name": "net.minecraftforge:forge:1.21.1-52.1.22:client",
            "downloads": {
                "artifact": {
                    "path": forge_client_path,
                    "url": "",
                    "sha1": forge_client_hash,
                    "size": forge_client.len()
                }
            }
        }));
        let loader_directory = fixture
            .game_directory
            .join("modloaders")
            .join("forge")
            .join(storage_segment("52.1.22"));
        fs::create_dir_all(&loader_directory).unwrap();
        write_file(
            &loader_directory.join("launch.json"),
            &serde_json::to_vec_pretty(&merged).unwrap(),
        );

        let preparation = prepare_launch(
            &manager.shared,
            None,
            "game-forge-test",
            &forge_instance,
            &[fixture.token.clone()],
        )
        .await
        .expect("Forge launch profile should load with offline Forge client library");
        assert_eq!(
            preparation.plan.resolved_json["mainClass"],
            json!("cpw.mods.bootstraplauncher.BootstrapLauncher")
        );
        let spec = build_launch_spec(
            &fixture.shared_root,
            &forge_instance,
            &preparation,
            PathBuf::from("java.exe"),
            &identity(&fixture.token),
            &windows_target(),
        )
        .expect("build Forge launch spec");
        assert!(spec
            .arguments
            .contains(&"cpw.mods.bootstraplauncher.BootstrapLauncher".to_string()));
        assert!(spec.arguments.contains(&"forgeclient".to_string()));
        assert!(spec.arguments.contains(&"52.1.22".to_string()));

        fs::write(
            fixture
                .shared_root
                .join("libraries")
                .join(forge_client_path),
            b"tampered",
        )
        .unwrap();
        let error = prepare_launch(
            &manager.shared,
            None,
            "game-forge-test",
            &forge_instance,
            &[fixture.token.clone()],
        )
        .await
        .err()
        .expect("tampered Forge client library must fail");
        assert!(error.contains("SHA-1"), "{error}");
    }

    #[test]
    fn launch_spec_uses_legacy_resources_and_excludes_native_jars_from_classpath() {
        let fixture = create_install_fixture("1.5.2");
        let preparation = load_launch_preparation(
            &fixture.shared_root,
            &fixture.instance_directory,
            &fixture.game_directory,
            "1.5.2",
        )
        .expect("load preparation");
        let spec = build_launch_spec(
            &fixture.shared_root,
            &fixture.instance,
            &preparation,
            PathBuf::from("java.exe"),
            &identity(&fixture.token),
            &windows_target(),
        )
        .expect("build spec");
        let canonical_game = PathBuf::from(path_for_command(
            &fixture
                .game_directory
                .canonicalize()
                .expect("canonical game dir"),
        ));
        assert_eq!(spec.working_directory, canonical_game);
        let assets_index = spec
            .arguments
            .iter()
            .position(|argument| argument == "--assetsDir")
            .expect("assetsDir");
        assert_eq!(
            spec.arguments[assets_index + 1],
            canonical_game.join("resources").to_string_lossy()
        );
        let classpath_index = spec
            .arguments
            .iter()
            .position(|argument| argument == "-cp")
            .expect("cp");
        let classpath = &spec.arguments[classpath_index + 1];
        assert!(classpath.contains("lib-1.jar"));
        assert!(classpath.contains("1.5.2.jar"));
        assert!(!spec
            .arguments
            .iter()
            .any(|argument| argument.contains("natives-windows")));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn process_monitor_captures_logs_exit_codes_and_redacts_tokens() {
        let temp = TempRoot::new("process");
        let shared = Arc::new(GameShared {
            shared_root: temp.path.clone(),
            state: Mutex::new(GameState {
                snapshot: None,
                logs: VecDeque::new(),
                next_sequence: 0,
                stop_sender: None,
            }),
        });
        let token = "process-secret-token";
        let secrets = Arc::new(vec![token.to_string()]);
        let mut command = Command::new("cmd.exe");
        command
            .arg("/C")
            .arg(format!(
                "echo hello & echo {token} & echo oops 1>&2 & exit /b 7"
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        let running = spawn_tracked_process(
            shared.clone(),
            None,
            "job-process".to_string(),
            "instance".to_string(),
            "Instance".to_string(),
            "1.5.2".to_string(),
            command,
            secrets,
        )
        .await
        .expect("spawn test process");
        assert_eq!(running.status, "running");
        let terminal = loop {
            let state = shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(snapshot) = state.snapshot.clone() {
                if !is_active_status(&snapshot.status) {
                    break snapshot;
                }
            }
            drop(state);
            tokio::time::sleep(Duration::from_millis(25)).await;
        };
        assert_eq!(terminal.status, "abnormal_exit");
        assert_eq!(terminal.exit_code, Some(7));
        assert!(terminal.duration_ms.is_some());
        let logs = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .logs
            .iter()
            .map(|entry| entry.line.clone())
            .collect::<Vec<_>>();
        assert!(logs.iter().any(|line| line.contains("hello")));
        assert!(logs.iter().any(|line| line.contains("oops")));
        assert!(logs.iter().any(|line| line.contains("[已脱敏]")));
        assert!(!logs.iter().any(|line| line.contains(token)));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn process_monitor_distinguishes_normal_exit_and_user_stop() {
        let temp = TempRoot::new("process-states");
        let shared = Arc::new(GameShared {
            shared_root: temp.path.clone(),
            state: Mutex::new(GameState {
                snapshot: None,
                logs: VecDeque::new(),
                next_sequence: 0,
                stop_sender: None,
            }),
        });
        let secrets = Arc::new(Vec::new());
        let mut normal_command = Command::new("cmd.exe");
        normal_command
            .arg("/C")
            .arg("exit /b 0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        normal_command.creation_flags(CREATE_NO_WINDOW);
        spawn_tracked_process(
            shared.clone(),
            None,
            "job-normal".to_string(),
            "instance".to_string(),
            "Instance".to_string(),
            "1.21.1".to_string(),
            normal_command,
            secrets.clone(),
        )
        .await
        .expect("spawn normal process");
        let normal = loop {
            let state = shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(snapshot) = state.snapshot.clone() {
                if !is_active_status(&snapshot.status) {
                    break snapshot;
                }
            }
            drop(state);
            tokio::time::sleep(Duration::from_millis(25)).await;
        };
        assert_eq!(normal.status, "normal_exit");
        assert_eq!(normal.exit_code, Some(0));

        let manager = GameManager {
            shared: shared.clone(),
        };
        let mut running_command = Command::new("powershell.exe");
        running_command
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        running_command.creation_flags(CREATE_NO_WINDOW);
        spawn_tracked_process(
            shared.clone(),
            None,
            "job-stop".to_string(),
            "instance".to_string(),
            "Instance".to_string(),
            "1.21.1".to_string(),
            running_command,
            secrets,
        )
        .await
        .expect("spawn stoppable process");
        assert!(manager.stop().expect("request stop"));
        let stopped = loop {
            let state = shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(snapshot) = state.snapshot.clone() {
                if !is_active_status(&snapshot.status) {
                    break snapshot;
                }
            }
            drop(state);
            tokio::time::sleep(Duration::from_millis(25)).await;
        };
        assert_eq!(stopped.status, "stopped");
        assert!(stopped.ended_at.is_some());
        assert!(stopped.duration_ms.is_some());
    }
}
