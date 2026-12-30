use crate::instances::{InstanceManager, ManagedInstance};
use crate::java::{JavaManager, JavaProgress, JavaProgressCallback};
use crate::memory::{
    analyze_native_jvm_args, count_active_mods, is_gc_argument, is_upper_heap_argument,
    resolve_memory, GcPreset, JavaInfo, MemoryPreviewInput, MemoryResolution, MemorySnapshot,
    MemorySource, NativeJvmPolicy,
};
use crate::vanilla::download::{
    extract_archive, fetch_bytes_with_retry, file_matches, make_client, normalize_sha1, now_millis,
    safe_join, safe_relative_path, sha1_file, storage_segment, validate_version_id,
    write_atomic_bytes, write_atomic_json, DownloadError, FileKind, FileTask,
};
use crate::vanilla::metadata::{
    build_install_plan, rules_allow, AssetIndexInfo, AssetIndexRef, AssetObject, DownloadInfo,
    InstallPlan, Library, ResolvedVersion, Rule, TargetPlatform,
};
use crate::vanilla::{repair_launch_files, LaunchRepairProgress};
use futures_util::{stream, StreamExt};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
#[cfg(windows)]
use std::ffi::c_void;
use std::fmt;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;

pub const PROGRESS_EVENT: &str = "game-launch-progress";
pub const LOG_EVENT: &str = "game-log";

const LAUNCHER_NAME: &str = "LUMEN";
const INSTALL_STATE_FILE: &str = "vanilla-installations.json";
const GAME_STATE_SCHEMA: u32 = 1;
const SESSION_FILE: &str = "session.json";
const LOGS_DIRECTORY: &str = "logs";
const DIAGNOSTICS_DIRECTORY: &str = "diagnostics";
const CRASH_REPORTS_DIRECTORY: &str = "crash-reports";
const MAX_LOG_LINES: usize = 2000;
const MAX_LOG_LINE_CHARS: usize = 4000;
const MAX_LOG_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ARCHIVED_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_ARCHIVED_CRASH_REPORTS: usize = 8;
const MAX_RETAINED_LOG_FILES: usize = 40;
const CRASH_TIMESTAMP_GRACE_MS: u64 = 5_000;
const VALIDATION_CONCURRENCY: usize = 8;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_SUSPENDED: u32 = 0x0000_0004;
const STOP_GRACE: Duration = Duration::from_secs(5);
const RECOVERY_RETRY_INTERVAL: Duration = Duration::from_millis(200);
const WINDOWS_COMMAND_LINE_LIMIT: usize = 32_766;
const LAUNCH_ARGUMENT_DIRECTORY: &str = ".launch-args";
const STOP_ACCESS_DENIED_MESSAGE: &str = "无法结束 Minecraft 进程：权限不足。请在任务管理器中结束对应 Java 进程，或关闭游戏后以管理员身份重新打开 LUMEN；LUMEN 将保持“正在停止”并继续重试。";

static NEXT_VALIDATION_ID: AtomicU64 = AtomicU64::new(0);
static NEXT_GAME_OPERATION_ID: AtomicU64 = AtomicU64::new(1);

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
        secrets.sort_by_key(|value| std::cmp::Reverse(value.len()));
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
    #[serde(default)]
    pub diagnosis: Option<GameDiagnosis>,
    #[serde(default)]
    pub session_log_path: Option<String>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GameDiagnosis {
    pub code: String,
    pub title: String,
    pub summary: String,
    pub archive_path: Option<String>,
    pub crash_report_path: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct ProcessIdentity {
    pid: u32,
    created_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedGameSession {
    schema_version: u32,
    snapshot: GameLaunchSnapshot,
    #[serde(default)]
    process_identity: Option<ProcessIdentity>,
    #[serde(default)]
    game_directory: Option<String>,
}

#[derive(Debug, Clone)]
struct GameOperationReservation {
    id: u64,
    instance_id: Option<String>,
    action: String,
}

struct GameState {
    snapshot: Option<GameLaunchSnapshot>,
    logs: VecDeque<GameLogEntry>,
    next_sequence: u64,
    stop_sender: Option<oneshot::Sender<()>>,
    process_identity: Option<ProcessIdentity>,
    game_directory: Option<PathBuf>,
    operations: Vec<GameOperationReservation>,
}

struct GameShared {
    shared_root: PathBuf,
    storage_root: PathBuf,
    state: Mutex<GameState>,
}

pub struct GameManager {
    shared: Arc<GameShared>,
}

pub struct GameOperationGuard {
    shared: Arc<GameShared>,
    operation_id: u64,
}

impl Drop for GameOperationGuard {
    fn drop(&mut self) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state
            .operations
            .retain(|operation| operation.id != self.operation_id);
    }
}

pub struct LaunchReservation {
    shared: Arc<GameShared>,
    app: Option<AppHandle>,
    job_id: String,
    instance: ManagedInstance,
    armed: bool,
}

impl LaunchReservation {
    fn disarm(&mut self) {
        self.armed = false;
    }

    fn fail(mut self, message: &str) -> String {
        self.disarm();
        fail_job(&self.shared, self.app.as_ref(), &self.job_id, message, &[]);
        message.to_string()
    }
}

impl Drop for LaunchReservation {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        fail_job(
            &self.shared,
            self.app.as_ref(),
            &self.job_id,
            "启动任务已取消或中断",
            &[],
        );
    }
}

impl GameManager {
    pub fn new(app_data_root: PathBuf) -> Self {
        let storage_root = app_data_root.join("game");
        let manager = Self {
            shared: Arc::new(GameShared {
                shared_root: app_data_root.join("shared").join("vanilla"),
                storage_root: storage_root.clone(),
                state: Mutex::new(GameState {
                    snapshot: None,
                    logs: VecDeque::new(),
                    next_sequence: 0,
                    stop_sender: None,
                    process_identity: None,
                    game_directory: None,
                    operations: Vec::new(),
                }),
            }),
        };
        manager.restore_persisted_session();
        manager
    }

    fn restore_persisted_session(&self) {
        restore_persisted_session(&self.shared);
    }

    pub fn start_recovery_monitor(&self, app: AppHandle) {
        start_recovery_monitor(self.shared.clone(), Some(app));
    }

    pub fn open_artifact(&self, kind: &str) -> Result<(), String> {
        let snapshot = self
            .snapshot()
            .ok_or_else(|| "当前没有可查看的游戏会话".to_string())?;
        let path = match kind {
            "log" => snapshot.session_log_path.map(PathBuf::from),
            "diagnostic" => snapshot
                .diagnosis
                .as_ref()
                .and_then(|diagnosis| diagnosis.archive_path.as_deref())
                .map(PathBuf::from),
            "crash_report" => snapshot
                .diagnosis
                .as_ref()
                .and_then(|diagnosis| diagnosis.crash_report_path.as_deref())
                .map(PathBuf::from),
            _ => return Err("不支持的游戏诊断条目".to_string()),
        }
        .ok_or_else(|| "本次游戏会话没有对应的诊断文件".to_string())?;
        if !path.exists() {
            return Err(format!("诊断文件不存在：{}", path.display()));
        }
        open::that_detached(&path).map_err(|error| format!("无法打开 {}：{error}", path.display()))
    }

    #[cfg(test)]
    pub(crate) fn start_recovery_monitor_without_events(&self) {
        start_recovery_monitor(self.shared.clone(), None);
    }

    pub fn snapshot(&self) -> Option<GameLaunchSnapshot> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot
            .clone()
    }

    pub async fn preview_memory(
        &self,
        existing: Option<ManagedInstance>,
        input: &MemoryPreviewInput,
        java: &JavaManager,
    ) -> Result<MemoryResolution, String> {
        let snapshot = MemorySnapshot::sample()?;
        let version_id = validate_version_id(&input.minecraft_version)?;
        let mod_loader = input.mod_loader.trim().to_ascii_lowercase();
        if !matches!(
            mod_loader.as_str(),
            "vanilla" | "fabric" | "quilt" | "forge"
        ) {
            return Err(format!("不支持的 Mod 加载器：{mod_loader}"));
        }
        let preview_instance = existing.map(|mut instance| {
            instance.minecraft_version = input.minecraft_version.trim().to_string();
            instance.memory_mb = input.memory_mb;
            instance.java_path = input.java_path.trim().to_string();
            instance.mod_loader = mod_loader.clone();
            instance.mod_loader_version = input.mod_loader_version.trim().to_string();
            instance
        });
        let mut warnings = Vec::new();
        let game_directory = preview_instance
            .as_ref()
            .and_then(|instance| resolve_game_directory(instance).ok());
        if preview_instance.is_none() {
            warnings.push(
                "新实例尚未安装版本文件，预览只按当前系统内存估算；实际启动前会重新采样并检查版本原生 JVM 参数"
                    .to_string(),
            );
        } else if game_directory.is_none() {
            warnings.push(
                "实例游戏目录尚不可用，预览未计入版本原生 JVM 参数；实际启动前会重新校验"
                    .to_string(),
            );
        }
        let mod_count = game_directory
            .as_ref()
            .map(|directory| count_active_mods(&mod_loader, directory))
            .unwrap_or(0);

        let mut native = NativeJvmPolicy::default();
        let mut required_java = None;
        let mut component = None;
        if let (Some(instance), Some(game_directory)) =
            (preview_instance.as_ref(), game_directory.as_ref())
        {
            let preparation =
                loader_launch_json_path(instance, game_directory).and_then(|loader_path| {
                    let shared_root = self.shared.shared_root.clone();
                    let instance_directory = PathBuf::from(&instance.instance_directory);
                    let game_directory = game_directory.clone();
                    let version_id = version_id.clone();
                    load_launch_preparation_with_override(
                        &shared_root,
                        &instance_directory,
                        &game_directory,
                        &version_id,
                        loader_path.as_deref(),
                    )
                });
            match preparation {
                Ok(preparation) => {
                    required_java = Some(JavaManager::required_major(
                        &preparation.plan.resolved_json,
                        &preparation.plan.version_id,
                    ));
                    component = JavaManager::required_component(&preparation.plan.resolved_json);
                    match preview_native_jvm_policy(&preparation, snapshot) {
                        Ok(policy) => native = policy,
                        Err(error) => warnings.push(format!(
                            "预览未计入版本原生 JVM 参数；实际启动前仍会重新检查：{error}"
                        )),
                    }
                }
                Err(error) => warnings.push(format!(
                    "预览尚未读取到已安装版本的原生 JVM 参数，实际启动时会重新校验：{error}"
                )),
            }
        }

        let java_info = preview_java_info(java, &input.java_path, required_java, component)?;
        let mut resolution = resolve_memory(
            input.memory_mb,
            snapshot,
            mod_count,
            java_info,
            &native,
            GcPreset::Auto,
        );
        resolution.warnings.extend(warnings);
        Ok(resolution)
    }

    #[cfg(test)]
    pub fn has_active_process(&self) -> bool {
        self.snapshot()
            .is_some_and(|snapshot| is_active_status(&snapshot.status))
    }

    #[cfg(test)]
    pub fn ensure_instance_idle(&self, instance_id: &str, action: &str) -> Result<(), String> {
        let state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.instance_id == instance_id && is_active_status(&snapshot.status)
        }) {
            Err(format!(
                "实例正在启动或运行 Minecraft，暂时不能{action}；请先停止游戏"
            ))
        } else if let Some(operation) = state.operations.iter().find(|operation| {
            operation.instance_id.is_none() || operation.instance_id.as_deref() == Some(instance_id)
        }) {
            Err(format!(
                "实例正在{}，暂时不能{action}；请等待操作完成",
                operation.action
            ))
        } else {
            Ok(())
        }
    }

    pub fn reserve_instance_operation(
        &self,
        instance_id: &str,
        action: &str,
    ) -> Result<GameOperationGuard, String> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if state.snapshot.as_ref().is_some_and(|snapshot| {
            snapshot.instance_id == instance_id && is_active_status(&snapshot.status)
        }) {
            return Err(format!(
                "实例正在启动或运行 Minecraft，暂时不能{action}；请先停止游戏"
            ));
        }
        if let Some(operation) = state.operations.iter().find(|operation| {
            operation.instance_id.is_none() || operation.instance_id.as_deref() == Some(instance_id)
        }) {
            return Err(format!(
                "实例正在{}，暂时不能{action}；请等待操作完成",
                operation.action
            ));
        }
        let operation_id = NEXT_GAME_OPERATION_ID.fetch_add(1, Ordering::Relaxed);
        state.operations.push(GameOperationReservation {
            id: operation_id,
            instance_id: Some(instance_id.to_string()),
            action: action.to_string(),
        });
        Ok(GameOperationGuard {
            shared: self.shared.clone(),
            operation_id,
        })
    }

    pub fn reserve_runtime_operation(&self, action: &str) -> Result<GameOperationGuard, String> {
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
            return Err(format!(
                "游戏进程正在运行或准备中，暂时不能{action}；请先停止游戏"
            ));
        }
        if let Some(operation) = state.operations.first() {
            return Err(format!(
                "实例操作「{}」正在进行，暂时不能{action}",
                operation.action
            ));
        }
        let operation_id = NEXT_GAME_OPERATION_ID.fetch_add(1, Ordering::Relaxed);
        state.operations.push(GameOperationReservation {
            id: operation_id,
            instance_id: None,
            action: action.to_string(),
        });
        Ok(GameOperationGuard {
            shared: self.shared.clone(),
            operation_id,
        })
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
        let result = sender
            .send(())
            .map_err(|_| "游戏进程监控通道已关闭".to_string());
        let _ = persist_state_record(&self.shared, &state);
        result?;
        Ok(true)
    }

    pub fn begin_launch(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        instance_id: &str,
    ) -> Result<LaunchReservation, String> {
        self.begin_launch_internal(Some(app.clone()), instances, instance_id)
    }

    pub async fn launch_reserved(
        &self,
        reservation: LaunchReservation,
        java: &JavaManager,
        identity: GameIdentity,
    ) -> Result<GameLaunchSnapshot, String> {
        self.launch_reserved_internal(reservation, java, identity)
            .await
    }

    pub fn fail_launch(&self, reservation: LaunchReservation, message: &str) -> String {
        reservation.fail(message)
    }

    #[cfg(test)]
    pub(crate) async fn launch_without_events(
        &self,
        instances: &InstanceManager,
        java: &JavaManager,
        instance_id: &str,
        identity: GameIdentity,
    ) -> Result<GameLaunchSnapshot, String> {
        let reservation = self.begin_launch_internal(None, instances, instance_id)?;
        self.launch_reserved_internal(reservation, java, identity)
            .await
    }

    #[cfg(test)]
    pub(crate) fn begin_launch_without_events(
        &self,
        instances: &InstanceManager,
        instance_id: &str,
    ) -> Result<LaunchReservation, String> {
        self.begin_launch_internal(None, instances, instance_id)
    }

    fn begin_launch_internal(
        &self,
        app: Option<AppHandle>,
        instances: &InstanceManager,
        instance_id: &str,
    ) -> Result<LaunchReservation, String> {
        let instance = instances.resolve_instance(instance_id)?;
        let game_directory = resolve_game_directory(&instance)?;
        let job_id = format!("game-{}-{}", now_millis(), std::process::id());
        let session_log_path = log_path_for_job(&self.shared.storage_root, &job_id);
        prepare_log_storage(&self.shared.storage_root, &session_log_path);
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
            diagnosis: None,
            session_log_path: Some(session_log_path.display().to_string()),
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
            if let Some(operation) = state.operations.iter().find(|operation| {
                operation.instance_id.is_none()
                    || operation.instance_id.as_deref() == Some(instance_id)
            }) {
                return Err(format!(
                    "实例正在{}，暂时不能启动 Minecraft；请等待操作完成",
                    operation.action
                ));
            }
            let previous_snapshot = state.snapshot.clone();
            let previous_logs = state.logs.clone();
            let previous_next_sequence = state.next_sequence;
            let previous_process_identity = state.process_identity.clone();
            let previous_game_directory = state.game_directory.clone();
            state.logs.clear();
            state.next_sequence = 0;
            state.stop_sender = None;
            state.process_identity = None;
            state.game_directory = Some(game_directory);
            state.snapshot = Some(initial.clone());
            if let Err(error) = persist_state_record(&self.shared, &state) {
                state.snapshot = previous_snapshot;
                state.logs = previous_logs;
                state.next_sequence = previous_next_sequence;
                state.process_identity = previous_process_identity;
                state.game_directory = previous_game_directory;
                return Err(format!("保存启动会话失败：{error}"));
            }
        }
        emit_snapshot(app.as_ref(), &initial);
        Ok(LaunchReservation {
            shared: self.shared.clone(),
            app,
            job_id,
            instance,
            armed: true,
        })
    }

    async fn launch_reserved_internal(
        &self,
        mut reservation: LaunchReservation,
        java: &JavaManager,
        identity: GameIdentity,
    ) -> Result<GameLaunchSnapshot, String> {
        if let Err(error) = identity.validate() {
            return Err(reservation.fail(&error));
        }
        let secrets = Arc::new(identity.redaction_secrets());
        let result = self
            .run_launch(
                reservation.app.clone(),
                &reservation.job_id,
                &reservation.instance,
                java,
                &identity,
                secrets.clone(),
            )
            .await;
        match result {
            Ok(snapshot) => {
                reservation.disarm();
                Ok(snapshot)
            }
            Err(error) => {
                let error = sanitize_text(&error, &secrets);
                reservation.disarm();
                fail_job(
                    &reservation.shared,
                    reservation.app.as_ref(),
                    &reservation.job_id,
                    &error,
                    &secrets,
                );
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
        let java_info = JavaInfo {
            major_version: runtime.major_version,
            is_64_bit: runtime.architecture == "x64",
        };
        let launch = build_launch_spec(
            &self.shared.shared_root,
            instance,
            &preparation,
            runtime.executable.clone(),
            identity,
            &target,
            java_info,
        )?;
        if let Some(memory) = &launch.memory {
            append_log(
                &self.shared,
                app.as_ref(),
                job_id,
                "launcher",
                &format!(
                    "内存策略 · {} MB · {:?} · {} 个 Mod",
                    memory.heap_mib, memory.source, memory.mod_count
                ),
                &secrets,
            );
            for warning in &memory.warnings {
                append_log(
                    &self.shared,
                    app.as_ref(),
                    job_id,
                    "launcher",
                    &format!("内存提示 · {warning}"),
                    &secrets,
                );
            }
        }
        let process_arguments = prepare_process_arguments(
            &self.shared.shared_root,
            job_id,
            &launch,
            runtime.major_version,
            &secrets,
        )?;

        update_snapshot(&self.shared, app.as_ref(), job_id, |snapshot| {
            snapshot.status = "starting".to_string();
            snapshot.message = "正在启动 Minecraft Java 进程…".to_string();
            snapshot.progress = snapshot.progress.max(86.0);
        });
        let mut command = Command::new(&launch.executable);
        command
            .args(&process_arguments.arguments)
            .current_dir(&launch.working_directory)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        spawn_tracked_process(
            self.shared.clone(),
            app,
            job_id.to_string(),
            instance.id.clone(),
            instance.name.clone(),
            instance.minecraft_version.clone(),
            command,
            secrets,
            process_arguments.argfile_path,
            launch.working_directory.clone(),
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
    let (snapshot, record) = {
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
        (snapshot.clone(), persisted_session_from_state(&state))
    };
    if let Some(record) = record.as_ref() {
        let _ = persist_session_record(shared, record);
    }
    emit_snapshot(app, &snapshot);
    if snapshot
        .diagnosis
        .as_ref()
        .is_some_and(|diagnosis| diagnosis.archive_path.is_some())
    {
        let _ = write_diagnosis_artifact(shared, &snapshot);
    }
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
        if let Some(path) = state
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.session_log_path.as_deref())
        {
            let _ = persist_log_entry(Path::new(path), &entry);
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
    let (started_at, log_path, game_directory) = {
        let state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            state
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.started_at)
                .unwrap_or_else(now_millis),
            state
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.session_log_path.clone())
                .map(PathBuf::from),
            state.game_directory.clone(),
        )
    };
    let diagnosis = diagnose_terminal_session(
        "failed",
        None,
        Some(message),
        started_at,
        game_directory.as_deref(),
        log_path.as_deref(),
        &shared.storage_root,
        job_id,
        secrets,
    );
    let ended_at = now_millis();
    update_snapshot(shared, app, job_id, |snapshot| {
        snapshot.status = "failed".to_string();
        snapshot.message = "Minecraft 未能启动".to_string();
        snapshot.error = Some(message.to_string());
        snapshot.ended_at = Some(ended_at);
        snapshot.diagnosis = Some(diagnosis);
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
    state.process_identity = None;
    let _ = persist_state_record(shared, &state);
    let _ = fs::remove_file(argfile_path_for_job(&shared.shared_root, job_id));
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

fn log_path_for_job(storage_root: &Path, job_id: &str) -> PathBuf {
    storage_root
        .join(LOGS_DIRECTORY)
        .join(format!("{job_id}.jsonl"))
}

fn prepare_log_storage(storage_root: &Path, current_log: &Path) {
    let logs_directory = storage_root.join(LOGS_DIRECTORY);
    let _ = fs::create_dir_all(&logs_directory);
    let mut files = match fs::read_dir(&logs_directory) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let name = path.file_name()?.to_string_lossy();
                if !path.is_file()
                    || path == current_log
                    || !(name.ends_with(".jsonl") || name.ends_with(".jsonl.1"))
                {
                    return None;
                }
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|metadata| metadata.modified().ok())
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|duration| duration.as_millis() as u64)
                    .unwrap_or(0);
                Some((modified, path))
            })
            .collect::<Vec<_>>(),
        Err(_) => Vec::new(),
    };
    files.sort_by_key(|item| std::cmp::Reverse(item.0));
    for (_, path) in files.into_iter().skip(MAX_RETAINED_LOG_FILES) {
        let _ = fs::remove_file(path);
    }
}

fn persist_log_entry(path: &Path, entry: &GameLogEntry) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("日志路径缺少父目录：{}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("创建日志目录 {} 失败：{error}", parent.display()))?;
    let mut encoded =
        serde_json::to_vec(entry).map_err(|error| format!("序列化游戏日志失败：{error}"))?;
    encoded.push(b'\n');
    if fs::metadata(path)
        .map(|metadata| metadata.len().saturating_add(encoded.len() as u64))
        .unwrap_or(0)
        > MAX_LOG_FILE_BYTES
    {
        rotate_persisted_log(path)?;
    }
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("打开游戏日志 {} 失败：{error}", path.display()))?;
    file.write_all(&encoded)
        .map_err(|error| format!("写入游戏日志 {} 失败：{error}", path.display()))
}

fn rotate_persisted_log(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Ok(());
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("game-session.jsonl");
    let backup = path.with_file_name(format!("{file_name}.1"));
    if backup.exists() {
        fs::remove_file(&backup)
            .map_err(|error| format!("替换旧游戏日志 {} 失败：{error}", backup.display()))?;
    }
    fs::rename(path, &backup)
        .map_err(|error| format!("轮转游戏日志 {} 失败：{error}", path.display()))
}

fn load_session_logs(path: &Path, job_id: &str) -> Vec<GameLogEntry> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("game-session.jsonl");
    let backup = path.with_file_name(format!("{file_name}.1"));
    let mut entries = BTreeMap::new();
    for candidate in [backup, path.to_path_buf()] {
        let Ok(content) = fs::read_to_string(&candidate) else {
            continue;
        };
        for line in content.lines() {
            let Ok(entry) = serde_json::from_str::<GameLogEntry>(line) else {
                continue;
            };
            if entry.job_id == job_id {
                entries.insert(entry.sequence, entry);
            }
        }
    }
    entries
        .into_values()
        .rev()
        .take(MAX_LOG_LINES)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

fn persisted_session_from_state(state: &GameState) -> Option<PersistedGameSession> {
    let snapshot = state.snapshot.clone()?;
    Some(PersistedGameSession {
        schema_version: GAME_STATE_SCHEMA,
        snapshot,
        process_identity: state.process_identity.clone(),
        game_directory: state
            .game_directory
            .as_ref()
            .map(|path| path.display().to_string()),
    })
}

fn persist_session_record(
    shared: &GameShared,
    record: &PersistedGameSession,
) -> Result<(), String> {
    fs::create_dir_all(&shared.storage_root).map_err(|error| {
        format!(
            "创建游戏状态目录 {} 失败：{error}",
            shared.storage_root.display()
        )
    })?;
    write_atomic_json(&shared.storage_root.join(SESSION_FILE), record)
}

fn persist_state_record(shared: &GameShared, state: &GameState) -> Result<(), String> {
    match persisted_session_from_state(state) {
        Some(record) => persist_session_record(shared, &record),
        None => Ok(()),
    }
}

fn restore_persisted_session(shared: &Arc<GameShared>) {
    restore_persisted_session_with_probe(shared, probe_attached_process);
}

fn managed_session_log_path(managed_log_root: &Path, recorded: &str) -> Option<PathBuf> {
    let recorded_path = PathBuf::from(recorded);
    if recorded_path.starts_with(managed_log_root) {
        return Some(recorded_path);
    }
    let canonical_root = fs::canonicalize(managed_log_root).ok()?;
    let canonical_recorded = fs::canonicalize(&recorded_path).ok()?;
    canonical_recorded
        .starts_with(&canonical_root)
        .then_some(canonical_recorded)
}

fn restore_persisted_session_with_probe<P>(shared: &Arc<GameShared>, mut probe: P)
where
    P: FnMut(&ProcessIdentity) -> ProcessProbe,
{
    let session_path = shared.storage_root.join(SESSION_FILE);
    let Ok(content) = fs::read_to_string(&session_path) else {
        return;
    };
    let Ok(mut record) = serde_json::from_str::<PersistedGameSession>(&content) else {
        return;
    };
    if record.schema_version != GAME_STATE_SCHEMA {
        return;
    }

    let managed_log_root = shared.storage_root.join(LOGS_DIRECTORY);
    let log_path = record
        .snapshot
        .session_log_path
        .as_deref()
        .and_then(|recorded| managed_session_log_path(&managed_log_root, recorded));
    let mut logs = log_path
        .as_deref()
        .map(|path| load_session_logs(path, &record.snapshot.job_id))
        .unwrap_or_default();
    let mut next_sequence = logs
        .last()
        .map(|entry| entry.sequence.saturating_add(1))
        .unwrap_or(0);
    let mut changed = false;

    let active = is_active_status(&record.snapshot.status);
    let mut preserve_active = false;
    if active {
        let requires_identity = matches!(record.snapshot.status.as_str(), "running" | "stopping");
        let invalid_identity = record.process_identity.as_ref().is_some_and(|identity| {
            identity.pid == 0
                || identity.created_at == 0
                || record.snapshot.pid.is_some_and(|pid| pid != identity.pid)
        });
        if invalid_identity || (requires_identity && record.process_identity.is_none()) {
            settle_abandoned_session(
                shared,
                &mut record,
                log_path.as_deref(),
                &mut logs,
                &mut next_sequence,
                true,
            );
            changed = true;
        } else {
            let observed = match record.process_identity.as_ref() {
                Some(identity) => probe(identity),
                None => ProcessProbe::Exited(None),
            };
            match observed {
                ProcessProbe::Running(_) | ProcessProbe::Unknown(_) => preserve_active = true,
                ProcessProbe::Exited(_) | ProcessProbe::Reused => {
                    settle_abandoned_session(
                        shared,
                        &mut record,
                        log_path.as_deref(),
                        &mut logs,
                        &mut next_sequence,
                        false,
                    );
                    changed = true;
                }
            }
        }
    }
    if !active || !preserve_active {
        let _ = fs::remove_file(argfile_path_for_job(
            &shared.shared_root,
            &record.snapshot.job_id,
        ));
    }
    if !active && record.process_identity.take().is_some() {
        changed = true;
    }

    if changed {
        let _ = persist_session_record(shared, &record);
        let _ = write_diagnosis_artifact(shared, &record.snapshot);
    }
    logs = logs
        .into_iter()
        .rev()
        .take(MAX_LOG_LINES)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let mut state = shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.snapshot = Some(record.snapshot);
    state.logs = logs.into();
    state.next_sequence = next_sequence;
    state.process_identity = record.process_identity;
    state.game_directory = record.game_directory.map(PathBuf::from);
    state.stop_sender = None;
}

fn settle_abandoned_session(
    shared: &GameShared,
    record: &mut PersistedGameSession,
    log_path: Option<&Path>,
    logs: &mut Vec<GameLogEntry>,
    next_sequence: &mut u64,
    invalid_identity: bool,
) {
    let ended_at = now_millis();
    let previous_status = record.snapshot.status.as_str();
    let (status, log_line, error, message) = if invalid_identity {
        (
            "abnormal_exit",
            "持久化记录缺少可验证的进程身份，已释放实例状态且未结束未知进程",
            Some("无法验证原 Minecraft 进程身份，未尝试结束任何进程".to_string()),
            "无法确认 Minecraft 进程身份",
        )
    } else if previous_status == "stopping" {
        (
            "stopped",
            "启动器重启后确认游戏进程已结束",
            None,
            "游戏已被用户停止",
        )
    } else if previous_status == "running" {
        (
            "abnormal_exit",
            "启动器重启后未找到原游戏进程，无法取得退出码",
            Some("启动器重启后原游戏进程已不在运行".to_string()),
            "无法确认 Minecraft 进程的退出状态",
        )
    } else {
        (
            "failed",
            "启动器重启，未完成的启动任务已取消",
            Some("启动器在游戏进程启动前退出".to_string()),
            "启动任务因启动器重启而中断",
        )
    };
    record.snapshot.status = status.to_string();
    record.snapshot.message = message.to_string();
    record.snapshot.error = error.clone();
    record.snapshot.exit_code = None;
    record.snapshot.ended_at = Some(ended_at);
    record.snapshot.duration_ms = Some(
        record
            .snapshot
            .started_at
            .map(|started| ended_at.saturating_sub(started))
            .unwrap_or(0),
    );
    record.snapshot.updated_at = ended_at;
    record.process_identity = None;
    let entry = GameLogEntry {
        job_id: record.snapshot.job_id.clone(),
        sequence: *next_sequence,
        timestamp: ended_at,
        stream: "launcher".to_string(),
        line: log_line.to_string(),
    };
    *next_sequence = next_sequence.saturating_add(1);
    if let Some(path) = log_path {
        let _ = persist_log_entry(path, &entry);
    }
    logs.push(entry);
    let mut diagnosis = diagnose_terminal_session(
        status,
        record.snapshot.exit_code,
        error.as_deref(),
        record.snapshot.started_at.unwrap_or(0),
        record.game_directory.as_deref().map(Path::new),
        log_path,
        &shared.storage_root,
        &record.snapshot.job_id,
        &[],
    );
    if invalid_identity {
        diagnosis.code = "process_identity_invalid".to_string();
        diagnosis.title = "无法确认游戏进程身份".to_string();
        diagnosis.summary =
            "持久化记录缺少有效 PID、创建时间或对应的进程 ID。LUMEN 已释放实例状态，且没有结束任何未经验证的进程。"
                .to_string();
        diagnosis.crash_report_path = None;
    } else if status == "failed" {
        diagnosis.code = "launcher_restarted".to_string();
        diagnosis.title = "启动任务因启动器重启而中断".to_string();
        diagnosis.summary = "启动器在原游戏进程创建前退出，本次启动任务没有继续执行。".to_string();
        diagnosis.crash_report_path = None;
    } else if status == "abnormal_exit" && diagnosis.code == "non_zero_exit" {
        diagnosis.code = "process_lost".to_string();
        diagnosis.title = "重启后未找到游戏进程".to_string();
        diagnosis.summary =
            "启动器重启后无法找到原 Minecraft 进程，因此不能取得其退出码。".to_string();
    }
    record.snapshot.diagnosis = Some(diagnosis);
}

#[allow(clippy::too_many_arguments)]
fn diagnose_terminal_session(
    status: &str,
    exit_code: Option<i32>,
    error: Option<&str>,
    started_at: u64,
    game_directory: Option<&Path>,
    session_log_path: Option<&Path>,
    storage_root: &Path,
    job_id: &str,
    secrets: &[String],
) -> GameDiagnosis {
    let should_archive = matches!(status, "abnormal_exit" | "failed");
    let archive_directory =
        should_archive.then(|| storage_root.join(DIAGNOSTICS_DIRECTORY).join(job_id));
    let mut crash_report_path = None;
    let mut evidence = String::new();

    if let Some(directory) = archive_directory.as_deref() {
        let _ = fs::create_dir_all(directory);
        if let Some(log_path) = session_log_path {
            if let Some(text) =
                copy_sanitized_artifact(log_path, &directory.join("session.jsonl"), secrets, true)
            {
                evidence.push_str(&text);
                evidence.push('\n');
            }
        }
        if let Some(game_directory) = game_directory {
            let (report_path, collected_evidence) =
                collect_crash_artifacts(game_directory, directory, started_at, secrets);
            crash_report_path = report_path;
            evidence.push_str(&collected_evidence);
        }
    }

    let archive_path = archive_directory
        .as_ref()
        .map(|path| path.display().to_string());
    if status == "stopped" {
        return GameDiagnosis {
            code: "user_stopped".to_string(),
            title: "游戏已由用户停止".to_string(),
            summary: "退出请求由 LUMEN 发出，本次运行不会继续。".to_string(),
            archive_path: None,
            crash_report_path: None,
        };
    }
    if status == "normal_exit" {
        return GameDiagnosis {
            code: "clean_exit".to_string(),
            title: "进程正常退出".to_string(),
            summary: "Minecraft 返回退出码 0，未发现需要处理的启动器侧异常。".to_string(),
            archive_path: None,
            crash_report_path: None,
        };
    }
    if status == "failed" {
        let detail = error
            .map(|message| sanitize_redacted_text(message, secrets))
            .filter(|message| !message.trim().is_empty())
            .unwrap_or_else(|| "启动请求未能完成。".to_string());
        return GameDiagnosis {
            code: "launch_failed".to_string(),
            title: "启动任务失败".to_string(),
            summary: detail,
            archive_path,
            crash_report_path: None,
        };
    }

    let (code, title, mut summary, suggestion) = classify_abnormal_exit(&evidence, exit_code);
    if crash_report_path.is_none() && archive_path.is_some() {
        summary.push_str(" 已归档本次会话日志和可用的 Minecraft 日志。");
    }
    if let Some(suggestion) = suggestion {
        summary.push(' ');
        summary.push_str(suggestion);
    }
    GameDiagnosis {
        code: code.to_string(),
        title: title.to_string(),
        summary,
        archive_path,
        crash_report_path,
    }
}

fn classify_abnormal_exit(
    evidence: &str,
    exit_code: Option<i32>,
) -> (&'static str, &'static str, String, Option<&'static str>) {
    let lower = evidence.to_ascii_lowercase();
    if lower.contains("java.lang.outofmemoryerror")
        || lower.contains("out of memory")
        || lower.contains("could not reserve enough space for object heap")
    {
        return (
            "out_of_memory",
            "Java 内存不足",
            "游戏进程因 Java 堆内存或本机内存不足而退出。".to_string(),
            Some("可尝试降低实例内存分配、关闭其他程序，或减少同时加载的 Mod。"),
        );
    }
    if lower.contains("exception_access_violation")
        || lower.contains("glfw error")
        || lower.contains("opengl error")
        || lower.contains("wgl:")
        || lower.contains("lwjgl") && (lower.contains("fatal error") || lower.contains("exception"))
        || lower.contains("nvoglv64")
        || lower.contains("atig6txx")
    {
        return (
            "graphics_driver",
            "图形渲染或驱动异常",
            "崩溃日志包含 OpenGL、GLFW 或显卡驱动相关错误。".to_string(),
            Some("请先更新显卡驱动，再检查实例是否启用了不兼容的光影或渲染 Mod。"),
        );
    }
    if lower.contains("modloadingexception")
        || lower.contains("mixinexception")
        || lower.contains("failed to load mods")
        || lower.contains("mod loading has failed")
    {
        return (
            "mod_loader",
            "Mod 或加载器加载失败",
            "诊断证据显示 Mod 加载器、Mixin 或某个 Mod 在启动阶段失败。".to_string(),
            Some("请检查加载器版本与 Mod 版本是否匹配，并查看归档日志中的首个 Caused by。"),
        );
    }
    if lower.contains("unsupportedclassversionerror")
        || lower.contains("noclassdeffounderror")
        || lower.contains("classnotfoundexception")
    {
        return (
            "runtime_compatibility",
            "Java 或依赖版本不兼容",
            "崩溃日志包含类缺失或 Java 版本不兼容错误。".to_string(),
            Some("请确认实例绑定的 Java 主版本与 Minecraft、加载器要求一致。"),
        );
    }
    if lower.contains("java.lang.") || lower.contains("exception") || lower.contains("caused by:") {
        return (
            "java_exception",
            "Java 进程抛出异常",
            "Minecraft 在运行期间抛出了 Java 异常并异常退出。".to_string(),
            Some("请查看归档日志和崩溃报告中的首个异常堆栈。"),
        );
    }
    let detail = exit_code
        .map(|code| format!("Minecraft 返回非零退出码 {code}。"))
        .unwrap_or_else(|| "Minecraft 被系统终止，未能取得退出码。".to_string());
    (
        "non_zero_exit",
        "游戏进程异常退出",
        detail,
        Some("未在本次日志中命中已知崩溃特征，请查看归档证据。"),
    )
}

fn collect_crash_artifacts(
    game_directory: &Path,
    archive_directory: &Path,
    started_at: u64,
    secrets: &[String],
) -> (Option<String>, String) {
    let cutoff = started_at.saturating_sub(CRASH_TIMESTAMP_GRACE_MS);
    let crash_source = game_directory.join(CRASH_REPORTS_DIRECTORY);
    let mut crash_files = collect_fresh_files(&crash_source, cutoff, true);
    crash_files.sort_by_key(|item| std::cmp::Reverse(item.0));
    crash_files.truncate(MAX_ARCHIVED_CRASH_REPORTS);

    let crash_destination = archive_directory.join(CRASH_REPORTS_DIRECTORY);
    let mut evidence = String::new();
    let mut collected_report = None;
    for (_, path) in crash_files {
        let Some(file_name) = path.file_name() else {
            continue;
        };
        let destination = crash_destination.join(file_name);
        if let Some(text) = copy_sanitized_artifact(&path, &destination, secrets, false) {
            if collected_report.is_none() {
                collected_report = Some(destination.display().to_string());
            }
            evidence.push_str(&text);
            evidence.push('\n');
        }
    }

    let logs_source = game_directory.join("logs");
    let log_destination = archive_directory.join("logs");
    for file_name in ["latest.log", "debug.log", "fml-client-latest.log"] {
        let source = logs_source.join(file_name);
        if !file_is_fresh(&source, cutoff) {
            continue;
        }
        if let Some(text) =
            copy_sanitized_artifact(&source, &log_destination.join(file_name), secrets, false)
        {
            evidence.push_str(&text);
            evidence.push('\n');
        }
    }
    (collected_report, evidence)
}

fn collect_fresh_files(directory: &Path, cutoff: u64, text_only: bool) -> Vec<(u64, PathBuf)> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file()
                || (text_only
                    && !path
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("txt")))
            {
                return None;
            }
            let modified = modified_millis(&path)?;
            (modified >= cutoff).then_some((modified, path))
        })
        .collect()
}

fn file_is_fresh(path: &Path, cutoff: u64) -> bool {
    path.is_file() && modified_millis(path).is_some_and(|modified| modified >= cutoff)
}

fn modified_millis(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_millis() as u64)
}

fn copy_sanitized_artifact(
    source: &Path,
    destination: &Path,
    secrets: &[String],
    session_log: bool,
) -> Option<String> {
    let metadata = fs::metadata(source).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_ARCHIVED_FILE_BYTES {
        return None;
    }
    let bytes = fs::read(source).ok()?;
    let sanitized = if session_log {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        sanitize_redacted_text(&String::from_utf8_lossy(&bytes), secrets)
    };
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).ok()?;
    }
    fs::write(destination, sanitized.as_bytes()).ok()?;
    Some(sanitized)
}

fn sanitize_redacted_text(text: &str, secrets: &[String]) -> String {
    let mut sanitized = sanitize_text(text, secrets);
    for pattern in [
        r#"(?i)((?:--)?accesstoken(?:=|\s+))([^\s"]+)"#,
        r#"(?i)("accesstoken"\s*:\s*")([^"]+)"#,
        r"(?i)(token:)[^:\s]+:[^\s]+",
    ] {
        let regex = Regex::new(pattern).expect("valid redaction pattern");
        sanitized = regex.replace_all(&sanitized, "${1}[已脱敏]").into_owned();
    }
    sanitized
}

fn write_diagnosis_artifact(
    shared: &GameShared,
    snapshot: &GameLaunchSnapshot,
) -> Result<(), String> {
    let Some(directory) = snapshot
        .diagnosis
        .as_ref()
        .and_then(|diagnosis| diagnosis.archive_path.as_deref())
        .map(PathBuf::from)
    else {
        return Ok(());
    };
    if !directory.starts_with(shared.storage_root.join(DIAGNOSTICS_DIRECTORY)) {
        return Err("拒绝写入游戏状态目录之外的诊断归档".to_string());
    }
    write_atomic_json(&directory.join("diagnosis.json"), snapshot)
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
    jvm_arguments: Vec<String>,
    main_class: String,
    game_arguments: Vec<String>,
    working_directory: PathBuf,
    memory: Option<MemoryResolution>,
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

    let failed_tasks = verify_plan_tasks(
        shared,
        app,
        job_id,
        &preparation.plan,
        "正在重新校验安装文件 SHA-1",
        8.0,
        28.0,
        true,
    )
    .await?;
    let plan_for_checks = preparation.plan.clone();
    let resource_checks = build_resource_checks(&plan_for_checks, &preparation.asset_index)?;
    let native_check = verify_materialized_files(
        plan_for_checks.clone(),
        resource_checks.clone(),
        preparation.installed_native_files,
    )
    .await;
    let mut materialize_required = native_check.is_err();
    let mut native_count = native_check.ok().flatten();

    if !failed_tasks.is_empty() || materialize_required {
        append_log(
            shared,
            app,
            job_id,
            "launcher",
            &if failed_tasks.is_empty() {
                "发现原生库或旧版资源目录结构异常，正在复用现有安装器重建".to_string()
            } else {
                format!(
                    "发现 {} 个待修复依赖文件或目录结构异常，正在复用下载器自动补齐",
                    failed_tasks.len()
                )
            },
            secrets,
        );
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let progress_shared = shared.clone();
        let progress_app = app.cloned();
        let progress_job = job_id.to_string();
        let repair_progress = Arc::new(move |progress: LaunchRepairProgress| {
            let ratio = if progress.total > 0 {
                progress.completed as f64 / progress.total as f64
            } else {
                1.0
            };
            update_snapshot(
                &progress_shared,
                progress_app.as_ref(),
                &progress_job,
                |snapshot| {
                    snapshot.status = "validating".to_string();
                    snapshot.message = progress.message.clone();
                    snapshot.progress = snapshot.progress.max(12.0 + ratio * 28.0);
                },
            );
        });
        let repaired_native_count = repair_launch_files(
            &preparation.plan,
            job_id,
            failed_tasks.clone(),
            materialize_required,
            cancel_flag,
            repair_progress,
        )
        .await?;
        if let Some(count) = repaired_native_count {
            native_count = Some(count);
            materialize_required = false;
        }
        let canonical_shared_root = shared
            .shared_root
            .canonicalize()
            .map_err(|error| format!("无法解析共享 Vanilla 目录：{error}"))?;
        validate_plan_paths(
            &preparation.plan,
            &canonical_shared_root,
            &resolve_game_directory(instance)?,
            &preparation.plan.version_json_instance_path,
        )?;
        let remaining_failures = verify_plan_tasks(
            shared,
            app,
            job_id,
            &preparation.plan,
            "正在复验自动修复的安装文件",
            40.0,
            6.0,
            false,
        )
        .await?;
        if !remaining_failures.is_empty() {
            return Err(format!(
                "自动修复后仍有 {} 个安装文件未通过校验",
                remaining_failures.len()
            ));
        }
        native_count =
            verify_materialized_files(preparation.plan.clone(), resource_checks, native_count)
                .await?;
        if materialize_required {
            return Err("启动前文件修复未完成原生库或资源写入".to_string());
        }
        append_log(
            shared,
            app,
            job_id,
            "launcher",
            "启动前自动修复完成，全部安装文件已重新通过校验",
            secrets,
        );
    }

    update_snapshot(shared, app, job_id, |snapshot| {
        snapshot.message = format!(
            "完整性与 SHA-1 校验通过 · 原生文件 {} 个",
            native_count.unwrap_or(0)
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

#[allow(clippy::too_many_arguments)]
async fn verify_plan_tasks(
    shared: &Arc<GameShared>,
    app: Option<&AppHandle>,
    job_id: &str,
    plan: &InstallPlan,
    label: &str,
    base_progress: f64,
    progress_span: f64,
    treat_unchecked_as_failure: bool,
) -> Result<Vec<FileTask>, String> {
    let tasks = plan.tasks.clone();
    let total_tasks = tasks.len().max(1) as f64;
    let report_interval = (tasks.len() / 20).max(1);
    let mut completed_tasks = 0_usize;
    let mut last_reported = 0_usize;
    let mut failed = Vec::new();
    let mut pending = stream::iter(tasks.into_iter().map(|task| async move {
        if treat_unchecked_as_failure && task.sha1.trim().is_empty() && !task.url.trim().is_empty()
        {
            return Ok((task, true));
        }
        let verification = tokio::task::spawn_blocking(move || {
            let result = verify_file_task(&task);
            (task, result.is_err())
        })
        .await
        .map_err(|error| format!("校验后台任务失败：{error}"))?;
        Ok::<_, String>(verification)
    }))
    .buffer_unordered(VALIDATION_CONCURRENCY);
    while let Some(result) = pending.next().await {
        let (task, needs_repair) = result?;
        if needs_repair {
            failed.push(task);
        }
        completed_tasks += 1;
        if completed_tasks == plan.tasks.len()
            || completed_tasks.saturating_sub(last_reported) >= report_interval
        {
            last_reported = completed_tasks;
            let ratio = completed_tasks as f64 / total_tasks;
            let progress = base_progress + ratio * progress_span;
            let message = if failed.is_empty() {
                format!("{label} · {completed_tasks}/{}", plan.tasks.len())
            } else {
                format!(
                    "{label} · {completed_tasks}/{} · {} 个需修复",
                    plan.tasks.len(),
                    failed.len()
                )
            };
            update_snapshot(shared, app, job_id, |snapshot| {
                snapshot.message = message;
                snapshot.progress = snapshot.progress.max(progress);
            });
        }
    }
    Ok(failed)
}

async fn verify_materialized_files(
    plan: InstallPlan,
    resource_checks: Vec<(PathBuf, String)>,
    installed_native_files: Option<u64>,
) -> Result<Option<u64>, String> {
    tokio::task::spawn_blocking(move || {
        verify_client_copy(&plan)?;
        verify_resources(&resource_checks)?;
        verify_natives(&plan, installed_native_files)
    })
    .await
    .map_err(|error| format!("校验原生库与资源后台任务失败：{error}"))?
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
            DownloadError::TimedOut(message) => {
                format!("下载 Mojang 日志配置超时：{message}")
            }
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

fn planned_path_within(path: &Path, root: &Path, label: &str) -> Result<(), String> {
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
        || !path.starts_with(root)
    {
        return Err(format!("{label}路径越出实例或共享目录：{}", path.display()));
    }
    let mut ancestor = path;
    while !ancestor.exists() {
        ancestor = ancestor
            .parent()
            .ok_or_else(|| format!("{label}路径没有可用父目录：{}", path.display()))?;
    }
    let canonical_ancestor = ancestor
        .canonicalize()
        .map_err(|error| format!("无法解析{label}路径 {}：{error}", ancestor.display()))?;
    if !canonical_ancestor.starts_with(root) {
        return Err(format!("{label}路径越出实例或共享目录：{}", path.display()));
    }
    Ok(())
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
    planned_path_within(&plan.client_shared_path, shared_root, "共享客户端 JAR")?;
    planned_path_within(&plan.client_instance_path, game_root, "实例客户端 JAR")?;
    planned_path_within(&plan.natives_directory, game_root, "原生库目录")?;
    let planned_json =
        canonical_within(&plan.version_json_instance_path, game_root, "计划版本 JSON")?;
    let expected_json = canonical_within(version_json_path, game_root, "实例版本 JSON")?;
    if planned_json != expected_json {
        return Err("版本 JSON 路径与官方安装计划不一致".to_string());
    }
    for task in &plan.tasks {
        planned_path_within(&task.destination, shared_root, "共享依赖文件")?;
    }
    for archive in &plan.native_archives {
        planned_path_within(&archive.archive_path, shared_root, "原生库压缩包")?;
    }
    for copy in &plan.resource_copies {
        if copy.destination_root.starts_with(shared_root) {
            planned_path_within(&copy.destination_root, shared_root, "共享虚拟资源目录")?;
        } else {
            planned_path_within(&copy.destination_root, game_root, "实例资源目录")?;
        }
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
            safe_join(&copy.destination_root, &copy.logical_name)?,
            expected_hash,
        ));
    }
    Ok(checks)
}

fn verify_resources(checks: &[(PathBuf, String)]) -> Result<(), String> {
    for (destination, expected_hash) in checks {
        verify_file(destination, expected_hash, 0, "旧版资源文件")?;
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
    if actual.len() != expected.len() {
        let mut unexpected = actual
            .keys()
            .filter(|relative| !expected.contains_key(*relative))
            .map(|relative| relative.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        unexpected.sort();
        let detail = if unexpected.is_empty() {
            "文件数量不一致".to_string()
        } else {
            format!(
                "包含非预期文件：{}",
                unexpected
                    .into_iter()
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        return Err(format!("实例原生库目录校验失败：{detail}"));
    }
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
    java: JavaInfo,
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
    let game_assets = if preparation.asset_index.virtual_assets {
        shared_assets
            .join("virtual")
            .join(storage_segment(&preparation.asset_index.id))
    } else if preparation.asset_index.map_to_resources {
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
    let mod_count = count_active_mods(&instance.mod_loader, &game_directory);
    let JvmArgumentBuild {
        arguments: jvm_arguments,
        memory,
    } = build_jvm_arguments(
        &plan.resolved_json,
        target,
        &values,
        instance.memory_mb,
        mod_count,
        java,
        preparation.logging_config.as_ref(),
    )?;
    let game_arguments = build_game_arguments(&plan.resolved_json, target, &values)?;
    let mut arguments = jvm_arguments.clone();
    arguments.push(main_class.to_string());
    arguments.extend(game_arguments.iter().cloned());
    Ok(LaunchSpec {
        executable: java_executable,
        arguments,
        jvm_arguments,
        main_class: main_class.to_string(),
        game_arguments,
        working_directory: PathBuf::from(path_for_command(&game_directory)),
        memory: Some(memory),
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

struct JvmArgumentBuild {
    arguments: Vec<String>,
    memory: MemoryResolution,
}

fn build_jvm_arguments(
    raw: &Value,
    target: &TargetPlatform,
    values: &HashMap<String, String>,
    memory_mb: u32,
    mod_count: usize,
    java: JavaInfo,
    logging_config: Option<&LoggingConfig>,
) -> Result<JvmArgumentBuild, String> {
    let snapshot = MemorySnapshot::sample()?;
    build_jvm_arguments_with_snapshot(
        raw,
        target,
        values,
        memory_mb,
        mod_count,
        java,
        snapshot,
        logging_config,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_jvm_arguments_with_snapshot(
    raw: &Value,
    target: &TargetPlatform,
    values: &HashMap<String, String>,
    memory_mb: u32,
    mod_count: usize,
    java: JavaInfo,
    snapshot: MemorySnapshot,
    logging_config: Option<&LoggingConfig>,
) -> Result<JvmArgumentBuild, String> {
    let templated = if let Some(entries) = raw
        .get("arguments")
        .and_then(|arguments| arguments.get("jvm"))
        .and_then(Value::as_array)
    {
        evaluate_argument_entries(entries, target, values)?
    } else {
        Vec::new()
    };
    let (resolution, native) =
        resolve_jvm_memory(&templated, memory_mb, mod_count, java, snapshot)?;

    let preserve_native_heap = memory_mb == 0 && resolution.source == MemorySource::NativeJvmArgs;
    let preserve_native_gc =
        memory_mb == 0 && native.has_gc_policy() && resolution.gc_args == native.gc_arguments;

    let mut arguments = Vec::with_capacity(templated.len() + resolution.gc_args.len() + 4);
    if !preserve_native_heap {
        arguments.push(format!("-Xmx{}M", resolution.heap_mib));
    }
    if !preserve_native_gc {
        arguments.extend(resolution.gc_args.iter().cloned());
    }
    let mut iter = templated.into_iter();
    while let Some(argument) = iter.next() {
        if !preserve_native_heap && is_upper_heap_argument(&argument) {
            continue;
        }
        if !preserve_native_gc && is_gc_argument(&argument) {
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
    Ok(JvmArgumentBuild {
        arguments,
        memory: resolution,
    })
}

fn resolve_jvm_memory(
    templated: &[String],
    memory_mb: u32,
    mod_count: usize,
    java: JavaInfo,
    snapshot: MemorySnapshot,
) -> Result<(MemoryResolution, NativeJvmPolicy), String> {
    let native = analyze_native_jvm_args(templated, snapshot);
    let resolution = resolve_memory(
        memory_mb,
        snapshot,
        mod_count,
        java,
        &native,
        GcPreset::Auto,
    );
    if !resolution.errors.is_empty() {
        return Err(resolution.errors.join("；"));
    }
    Ok((resolution, native))
}

fn preview_native_jvm_policy(
    preparation: &LaunchPreparation,
    snapshot: MemorySnapshot,
) -> Result<NativeJvmPolicy, String> {
    let identity = GameIdentity {
        uuid: String::new(),
        name: String::new(),
        access_token: String::new(),
        xuid: String::new(),
        user_type: String::new(),
        client_id: String::new(),
    };
    let empty = Path::new("");
    let mut values = placeholder_values(
        &preparation.plan,
        &identity,
        empty,
        empty,
        empty,
        empty,
        "",
        ";",
    );
    if let Some(logging) = &preparation.logging_config {
        values.insert("path".to_string(), path_for_command(&logging.path));
    }
    let arguments = preparation
        .plan
        .resolved_json
        .get("arguments")
        .and_then(|arguments| arguments.get("jvm"))
        .and_then(Value::as_array)
        .map(|entries| evaluate_argument_entries(entries, &TargetPlatform::current(), &values))
        .transpose()?
        .unwrap_or_default();
    Ok(analyze_native_jvm_args(&arguments, snapshot))
}

fn preview_java_info(
    java: &JavaManager,
    custom_path: &str,
    required_major: Option<u32>,
    component: Option<String>,
) -> Result<JavaInfo, String> {
    let custom_path = custom_path.trim();
    if !custom_path.is_empty() {
        let runtime = JavaManager::inspect_executable(Path::new(custom_path))
            .map_err(|error| format!("预览所用的自定义 Java 路径不可用：{error}"))?;
        return Ok(JavaInfo {
            major_version: runtime.major_version,
            is_64_bit: runtime.architecture == "x64",
        });
    }
    if let Some(required) = required_major {
        if let Some(runtime) = java.detect_matching(required, component.as_deref())? {
            return Ok(JavaInfo {
                major_version: runtime.major_version,
                is_64_bit: runtime.architecture == "x64",
            });
        }
        return Ok(JavaInfo {
            major_version: required,
            is_64_bit: true,
        });
    }
    Ok(JavaInfo {
        major_version: 21,
        is_64_bit: true,
    })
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

struct ProcessArguments {
    arguments: Vec<String>,
    argfile_path: Option<PathBuf>,
}

fn prepare_process_arguments(
    shared_root: &Path,
    job_id: &str,
    launch: &LaunchSpec,
    java_major_version: u32,
    secrets: &[String],
) -> Result<ProcessArguments, String> {
    let executable = launch.executable.to_string_lossy();
    if !cfg!(windows)
        || windows_command_line_units(&executable, &launch.arguments) <= WINDOWS_COMMAND_LINE_LIMIT
    {
        return Ok(ProcessArguments {
            arguments: launch.arguments.clone(),
            argfile_path: None,
        });
    }
    if java_major_version < 9 {
        return Err(format!(
            "Windows 启动命令行超过 {WINDOWS_COMMAND_LINE_LIMIT} 字符限制，当前 Java {java_major_version} 不支持 @argfile；请改用 Java 9 或更新版本，或缩短依赖路径"
        ));
    }
    if launch.jvm_arguments.iter().any(|argument| {
        secrets
            .iter()
            .any(|secret| !secret.is_empty() && argument.contains(secret))
    }) {
        return Err("JVM 参数中包含认证凭据，为避免写入临时文件，已拒绝生成 @argfile".to_string());
    }

    let argfile_path = argfile_path_for_job(shared_root, job_id);
    let argfile_argument = format!("@{}", path_for_command(&argfile_path));
    let mut arguments = Vec::with_capacity(launch.game_arguments.len() + 2);
    arguments.push(argfile_argument);
    arguments.push(launch.main_class.clone());
    arguments.extend(launch.game_arguments.iter().cloned());
    let direct_units = windows_command_line_units(&executable, &arguments);
    if direct_units > WINDOWS_COMMAND_LINE_LIMIT {
        return Err(format!(
            "即使使用 Java @argfile，Minecraft 主类与游戏参数仍超过 Windows {WINDOWS_COMMAND_LINE_LIMIT} 字符限制"
        ));
    }

    let text = format_java_argfile(&launch.jvm_arguments)?;
    let bytes = encode_java_argfile(&text, java_major_version)?;
    write_atomic_bytes(&argfile_path, &bytes)?;
    Ok(ProcessArguments {
        arguments,
        argfile_path: Some(argfile_path),
    })
}

fn argfile_path_for_job(shared_root: &Path, job_id: &str) -> PathBuf {
    shared_root
        .join(LAUNCH_ARGUMENT_DIRECTORY)
        .join(format!("{job_id}.args"))
}

fn windows_command_line_units(executable: &str, arguments: &[String]) -> usize {
    let mut units = windows_quoted_argument_units(executable);
    for argument in arguments {
        units = units
            .saturating_add(1)
            .saturating_add(windows_quoted_argument_units(argument));
    }
    units
}

fn windows_quoted_argument_units(argument: &str) -> usize {
    let needs_quotes = argument.is_empty()
        || argument.encode_utf16().any(|unit| {
            unit == u16::from(b' ') || unit == u16::from(b'\t') || unit == u16::from(b'"')
        });
    if !needs_quotes {
        return argument.encode_utf16().count();
    }
    let mut units = 2_usize;
    let mut backslashes = 0_usize;
    for unit in argument.encode_utf16() {
        if unit == u16::from(b'\\') {
            backslashes += 1;
        } else if unit == u16::from(b'"') {
            units = units
                .saturating_add(backslashes.saturating_mul(2))
                .saturating_add(2);
            backslashes = 0;
        } else {
            units = units.saturating_add(backslashes).saturating_add(1);
            backslashes = 0;
        }
    }
    units.saturating_add(backslashes.saturating_mul(2))
}

fn format_java_argfile(arguments: &[String]) -> Result<String, String> {
    let mut text = String::new();
    for argument in arguments {
        if argument
            .chars()
            .any(|character| matches!(character, '\0' | '\r' | '\n'))
        {
            return Err("JVM 参数包含无法安全写入 @argfile 的控制字符".to_string());
        }
        text.push('"');
        for character in argument.chars() {
            match character {
                '\\' => text.push_str("\\\\"),
                '"' => text.push_str("\\\""),
                _ => text.push(character),
            }
        }
        text.push_str("\"\r\n");
    }
    Ok(text)
}

fn encode_java_argfile(text: &str, java_major_version: u32) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    if java_major_version < 18 {
        const CP_ACP: u32 = 0;
        const WC_NO_BEST_FIT_CHARS: u32 = 0x0000_0400;
        let wide = text.encode_utf16().collect::<Vec<_>>();
        let mut used_default = 0_i32;
        let required = unsafe {
            WideCharToMultiByte(
                CP_ACP,
                WC_NO_BEST_FIT_CHARS,
                wide.as_ptr(),
                wide.len() as i32,
                std::ptr::null_mut(),
                0,
                std::ptr::null(),
                &mut used_default,
            )
        };
        if required <= 0 {
            return Err("无法按 Windows 系统编码生成 Java @argfile".to_string());
        }
        let mut bytes = vec![0_u8; required as usize];
        let mut used_default = 0_i32;
        let written = unsafe {
            WideCharToMultiByte(
                CP_ACP,
                WC_NO_BEST_FIT_CHARS,
                wide.as_ptr(),
                wide.len() as i32,
                bytes.as_mut_ptr(),
                bytes.len() as i32,
                std::ptr::null(),
                &mut used_default,
            )
        };
        if written <= 0 || used_default != 0 {
            return Err(
                "JVM 参数包含当前系统代码页无法表示的字符，无法安全生成 Java 9–17 @argfile"
                    .to_string(),
            );
        }
        bytes.truncate(written as usize);
        return Ok(bytes);
    }
    let _ = java_major_version;
    Ok(text.as_bytes().to_vec())
}

#[allow(clippy::too_many_arguments)]
async fn spawn_tracked_process(
    shared: Arc<GameShared>,
    app: Option<AppHandle>,
    job_id: String,
    instance_id: String,
    instance_name: String,
    version_id: String,
    command: Command,
    secrets: Arc<Vec<String>>,
    argfile_path: Option<PathBuf>,
    game_directory: PathBuf,
) -> Result<GameLaunchSnapshot, String> {
    spawn_tracked_process_with_persistence(
        shared,
        app,
        job_id,
        instance_id,
        instance_name,
        version_id,
        command,
        secrets,
        argfile_path,
        game_directory,
        persist_session_record,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn spawn_tracked_process_with_persistence<F>(
    shared: Arc<GameShared>,
    app: Option<AppHandle>,
    job_id: String,
    instance_id: String,
    instance_name: String,
    version_id: String,
    mut command: Command,
    secrets: Arc<Vec<String>>,
    argfile_path: Option<PathBuf>,
    game_directory: PathBuf,
    persist_before_resume: F,
) -> Result<GameLaunchSnapshot, String>
where
    F: FnOnce(&GameShared, &PersistedGameSession) -> Result<(), String>,
{
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            if let Some(path) = argfile_path.as_deref() {
                let _ = fs::remove_file(path);
            }
            return Err(format!("无法启动 Java 进程：{error}"));
        }
    };
    let pid = child.id();
    let (process_identity, attached_process) = match attach_spawned_process(pid) {
        Ok(attachment) => attachment,
        Err(error) => {
            let cleanup_error = terminate_spawned_process(child, None).await.err();
            if let Some(path) = argfile_path.as_deref() {
                let _ = fs::remove_file(path);
            }
            return Err(join_cleanup_error(
                format!("无法验证新启动的游戏进程：{error}"),
                cleanup_error,
            ));
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let started_at = now_millis();
    let (stop_sender, stop_receiver) = oneshot::channel();
    let (previous_snapshot, previous_process_identity, previous_game_directory) = {
        let state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            state.snapshot.clone(),
            state.process_identity.clone(),
            state.game_directory.clone(),
        )
    };
    let session_log_path = shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.session_log_path.clone());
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
        diagnosis: None,
        session_log_path,
        updated_at: started_at,
    };
    let persist_result = {
        let mut state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.snapshot = Some(snapshot.clone());
        state.process_identity = process_identity.clone();
        state.game_directory = Some(game_directory.clone());
        let result = persisted_session_from_state(&state)
            .ok_or_else(|| "生成游戏会话记录失败".to_string())
            .and_then(|record| persist_before_resume(&shared, &record));
        if result.is_ok() {
            state.stop_sender = Some(stop_sender);
        } else {
            state.snapshot = previous_snapshot.clone();
            state.process_identity = previous_process_identity.clone();
            state.game_directory = previous_game_directory.clone();
        }
        result
    };
    if let Err(error) = persist_result {
        let cleanup_error = terminate_spawned_process(child, attached_process)
            .await
            .err();
        if let Some(path) = argfile_path.as_deref() {
            let _ = fs::remove_file(path);
        }
        return Err(join_cleanup_error(
            format!("保存游戏会话失败：{error}"),
            cleanup_error,
        ));
    }
    if let Err(error) = resume_spawned_process(attached_process.as_ref()) {
        {
            let mut state = shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.snapshot = previous_snapshot;
            state.stop_sender = None;
            state.process_identity = previous_process_identity;
            state.game_directory = previous_game_directory;
            let _ = persist_state_record(&shared, &state);
        }
        let cleanup_error = terminate_spawned_process(child, attached_process)
            .await
            .err();
        if let Some(path) = argfile_path.as_deref() {
            let _ = fs::remove_file(path);
        }
        return Err(join_cleanup_error(
            format!("恢复新启动的游戏进程失败：{error}"),
            cleanup_error,
        ));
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
            argfile_path,
            game_directory.clone(),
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
    fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;

    fn GetLastError() -> u32;

    fn CloseHandle(handle: *mut c_void) -> i32;

    fn GetProcessTimes(
        process: *mut c_void,
        creation_time: *mut FileTime,
        exit_time: *mut FileTime,
        kernel_time: *mut FileTime,
        user_time: *mut FileTime,
    ) -> i32;

    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;

    fn GetExitCodeProcess(process: *mut c_void, exit_code: *mut u32) -> i32;

    fn TerminateProcess(process: *mut c_void, exit_code: u32) -> i32;

    fn WideCharToMultiByte(
        code_page: u32,
        flags: u32,
        wide_char_str: *const u16,
        wide_char: i32,
        multi_byte_str: *mut u8,
        multi_byte: i32,
        default_char: *const u8,
        used_default_char: *mut i32,
    ) -> i32;

    fn MultiByteToWideChar(
        code_page: u32,
        flags: u32,
        multi_byte_str: *const u8,
        multi_byte: i32,
        wide_char_str: *mut u16,
        wide_char: i32,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtResumeProcess(process_handle: *mut c_void) -> i32;
}

#[cfg(windows)]
#[repr(C)]
#[derive(Default)]
struct FileTime {
    low_date_time: u32,
    high_date_time: u32,
}

#[cfg(windows)]
const PROCESS_TERMINATE: u32 = 0x0001;
#[cfg(windows)]
const PROCESS_SUSPEND_RESUME: u32 = 0x0800;
#[cfg(windows)]
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
#[cfg(windows)]
const PROCESS_SYNCHRONIZE: u32 = 0x0010_0000;
#[cfg(windows)]
const ERROR_ACCESS_DENIED: u32 = 5;
#[cfg(windows)]
const ERROR_INVALID_PARAMETER: u32 = 87;
#[cfg(windows)]
const WAIT_OBJECT_0: u32 = 0;
#[cfg(windows)]
const WAIT_TIMEOUT: u32 = 0x102;
#[cfg(windows)]
const WAIT_FAILED: u32 = 0xFFFF_FFFF;
#[cfg(windows)]
const RECOVERY_PROCESS_ACCESS: u32 = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
#[cfg(windows)]
const TERMINATE_PROCESS_ACCESS: u32 = RECOVERY_PROCESS_ACCESS | PROCESS_TERMINATE;
#[cfg(windows)]
const LAUNCH_PROCESS_ACCESS: u32 =
    TERMINATE_PROCESS_ACCESS | PROCESS_SUSPEND_RESUME | PROCESS_QUERY_LIMITED_INFORMATION;

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProcessOpenError {
    Exited,
    AccessDenied,
    Other(u32),
}

#[cfg(windows)]
fn classify_process_open_error(code: u32) -> ProcessOpenError {
    match code {
        ERROR_INVALID_PARAMETER => ProcessOpenError::Exited,
        ERROR_ACCESS_DENIED => ProcessOpenError::AccessDenied,
        other => ProcessOpenError::Other(other),
    }
}

#[derive(Debug)]
enum ProcessProbe {
    Running(AttachedProcess),
    Exited(Option<ProcessExit>),
    Reused,
    Unknown(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TerminateOutcome {
    Requested,
    AlreadyExitedOrReused,
    PermissionDenied,
    Failed(String),
}

#[cfg(windows)]
#[derive(Debug)]
struct AttachedProcess {
    handle: *mut c_void,
}

#[cfg(windows)]
unsafe impl Send for AttachedProcess {}

#[cfg(windows)]
impl Drop for AttachedProcess {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
fn last_windows_error() -> u32 {
    unsafe { GetLastError() }
}

#[cfg(windows)]
fn open_process_handle(pid: u32, desired_access: u32) -> Result<AttachedProcess, ProcessOpenError> {
    let handle = unsafe { OpenProcess(desired_access, 0, pid) };
    if handle.is_null() {
        return Err(classify_process_open_error(last_windows_error()));
    }
    Ok(AttachedProcess { handle })
}

#[cfg(windows)]
#[allow(dead_code)]
fn process_creation_time(pid: u32) -> Option<u64> {
    open_process_handle(pid, PROCESS_QUERY_LIMITED_INFORMATION)
        .ok()?
        .creation_time()
        .ok()
}

#[cfg(not(windows))]
fn process_creation_time(_pid: u32) -> Option<u64> {
    None
}

#[cfg(windows)]
impl AttachedProcess {
    fn resume(&self) -> Result<(), String> {
        let status = unsafe { NtResumeProcess(self.handle) };
        if status >= 0 {
            Ok(())
        } else {
            Err(format!(
                "系统拒绝恢复游戏进程（NTSTATUS 0x{:08X}）",
                status as u32
            ))
        }
    }

    fn creation_time(&self) -> Result<u64, u32> {
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user = FileTime::default();
        let success = unsafe {
            GetProcessTimes(
                self.handle,
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        };
        if success == 0 {
            return Err(last_windows_error());
        }
        Ok(((creation.high_date_time as u64) << 32) | creation.low_date_time as u64)
    }

    fn has_exited(&self) -> Result<bool, String> {
        let result = unsafe { WaitForSingleObject(self.handle, 0) };
        if result == WAIT_TIMEOUT {
            Ok(false)
        } else if result == WAIT_OBJECT_0 {
            Ok(true)
        } else if result == WAIT_FAILED {
            Err(format!(
                "等待原游戏进程失败（Windows 错误码 {}）",
                last_windows_error()
            ))
        } else {
            Err(format!("等待原游戏进程失败（系统状态 {result}）"))
        }
    }

    fn terminate(&self) -> Result<(), u32> {
        let result = unsafe { TerminateProcess(self.handle, 1) };
        if result == 0 {
            Err(last_windows_error())
        } else {
            Ok(())
        }
    }

    fn exit_info(&self) -> Result<ProcessExit, String> {
        let mut code = 0_u32;
        let result = unsafe { GetExitCodeProcess(self.handle, &mut code) };
        if result == 0 {
            return Err("无法读取恢复进程的退出码".to_string());
        }
        Ok(ProcessExit {
            code: Some(code as i32),
            success: code == 0,
        })
    }
}

#[cfg(windows)]
fn attach_spawned_process(
    pid: Option<u32>,
) -> Result<(Option<ProcessIdentity>, Option<AttachedProcess>), String> {
    let pid = pid.ok_or_else(|| "系统没有返回新进程 PID".to_string())?;
    let process = open_process_handle(pid, LAUNCH_PROCESS_ACCESS).map_err(|error| match error {
        ProcessOpenError::Exited => "新进程在身份校验前已退出".to_string(),
        ProcessOpenError::AccessDenied => {
            "系统拒绝获取新进程的控制句柄，无法安全恢复或清理该进程".to_string()
        }
        ProcessOpenError::Other(code) => {
            format!("无法获取新进程的控制句柄（Windows 错误码 {code}）")
        }
    })?;
    let created_at = process
        .creation_time()
        .map_err(|code| format!("无法读取新进程创建时间（Windows 错误码 {code}）"))?;
    if created_at == 0 {
        return Err("新进程创建时间为空，无法建立可验证的进程身份".to_string());
    }
    Ok((Some(ProcessIdentity { pid, created_at }), Some(process)))
}

#[cfg(not(windows))]
fn attach_spawned_process(
    pid: Option<u32>,
) -> Result<(Option<ProcessIdentity>, Option<AttachedProcess>), String> {
    Ok((
        pid.and_then(|pid| {
            process_creation_time(pid).map(|created_at| ProcessIdentity { pid, created_at })
        }),
        None,
    ))
}

#[cfg(windows)]
fn resume_spawned_process(process: Option<&AttachedProcess>) -> Result<(), String> {
    process
        .ok_or_else(|| "缺少新进程的控制句柄，无法安全恢复运行".to_string())?
        .resume()
}

#[cfg(not(windows))]
fn resume_spawned_process(_process: Option<&AttachedProcess>) -> Result<(), String> {
    Ok(())
}

fn join_cleanup_error(primary: String, cleanup: Option<String>) -> String {
    match cleanup {
        Some(error) => format!("{primary}；新进程清理失败：{error}"),
        None => primary,
    }
}

async fn terminate_spawned_process(
    mut child: Child,
    process: Option<AttachedProcess>,
) -> Result<(), String> {
    let mut termination_error = None;
    let terminated_by_handle = match process.as_ref() {
        Some(process) => match process.terminate() {
            Ok(()) => true,
            Err(code) => {
                termination_error = Some(format!("TerminateProcess 失败（Windows 错误码 {code}）"));
                false
            }
        },
        None => false,
    };
    drop(process);
    if !terminated_by_handle {
        if let Err(error) = child.start_kill() {
            let message = format!("无法请求终止新进程：{error}");
            return Err(match termination_error {
                Some(previous) => format!("{previous}；{message}"),
                None => message,
            });
        }
    }
    match tokio::time::timeout(STOP_GRACE, child.wait()).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(format!("等待新进程退出失败：{error}")),
        Err(_) => {
            let _ = child.start_kill();
            match tokio::time::timeout(STOP_GRACE, child.wait()).await {
                Ok(Ok(_)) => Ok(()),
                Ok(Err(error)) => Err(format!("等待新进程退出失败：{error}")),
                Err(_) => Err("终止新进程后等待其退出超时".to_string()),
            }
        }
    }
}

#[cfg(windows)]
fn probe_attached_process(identity: &ProcessIdentity) -> ProcessProbe {
    if identity.pid == 0 || identity.created_at == 0 {
        return ProcessProbe::Unknown(
            "持久化记录缺少可验证的进程身份，无法确认原游戏进程状态".to_string(),
        );
    }
    let process = match open_process_handle(identity.pid, RECOVERY_PROCESS_ACCESS) {
        Ok(process) => process,
        Err(ProcessOpenError::Exited) => return ProcessProbe::Exited(None),
        Err(ProcessOpenError::AccessDenied) => {
            return ProcessProbe::Unknown(
                "暂时无法查询 Minecraft 进程状态：系统拒绝访问（该进程可能由管理员启动）。LUMEN 将保持实例锁定并持续重试；如需停止，请在任务管理器中结束对应 Java 进程。"
                    .to_string(),
            )
        }
        Err(ProcessOpenError::Other(code)) => {
            return ProcessProbe::Unknown(format!(
                "暂时无法查询 Minecraft 进程状态（Windows 错误码 {code}）。LUMEN 将保持实例锁定并持续重试"
            ))
        }
    };
    let created_at = match process.creation_time() {
        Ok(created_at) => created_at,
        Err(code) if code == ERROR_ACCESS_DENIED => {
            return ProcessProbe::Unknown(
                "暂时无法读取 Minecraft 进程创建时间：系统拒绝访问。LUMEN 将保持实例锁定并持续重试"
                    .to_string(),
            )
        }
        Err(code) => {
            return ProcessProbe::Unknown(format!(
                "暂时无法读取 Minecraft 进程创建时间（Windows 错误码 {code}）。LUMEN 将保持实例锁定并持续重试"
            ))
        }
    };
    if created_at != identity.created_at {
        return ProcessProbe::Reused;
    }
    match process.has_exited() {
        Ok(true) => ProcessProbe::Exited(process.exit_info().ok()),
        Ok(false) => ProcessProbe::Running(process),
        Err(error) => ProcessProbe::Unknown(format!(
            "暂时无法确认 Minecraft 进程状态：{error}。LUMEN 将保持实例锁定并持续重试"
        )),
    }
}

#[cfg(windows)]
fn terminate_recovered_process(identity: &ProcessIdentity) -> TerminateOutcome {
    if identity.pid == 0 || identity.created_at == 0 {
        return TerminateOutcome::Failed(
            "持久化记录缺少可验证的进程身份，无法安全结束原游戏进程".to_string(),
        );
    }
    let process = match open_process_handle(identity.pid, TERMINATE_PROCESS_ACCESS) {
        Ok(process) => process,
        Err(ProcessOpenError::Exited) => return TerminateOutcome::AlreadyExitedOrReused,
        Err(ProcessOpenError::AccessDenied) => return TerminateOutcome::PermissionDenied,
        Err(ProcessOpenError::Other(code)) => {
            return TerminateOutcome::Failed(format!(
                "无法申请结束 Minecraft 进程（Windows 错误码 {code}）"
            ))
        }
    };
    let created_at = match process.creation_time() {
        Ok(created_at) => created_at,
        Err(code) if code == ERROR_ACCESS_DENIED => return TerminateOutcome::PermissionDenied,
        Err(code) => {
            return TerminateOutcome::Failed(format!(
                "无法校验 Minecraft 进程创建时间（Windows 错误码 {code}）"
            ))
        }
    };
    if created_at != identity.created_at {
        return TerminateOutcome::AlreadyExitedOrReused;
    }
    match process.has_exited() {
        Ok(true) => return TerminateOutcome::AlreadyExitedOrReused,
        Ok(false) => {}
        Err(error) => {
            return TerminateOutcome::Failed(format!("无法确认 Minecraft 进程状态：{error}"))
        }
    }
    match process.terminate() {
        Ok(()) => TerminateOutcome::Requested,
        Err(code) if code == ERROR_ACCESS_DENIED => TerminateOutcome::PermissionDenied,
        Err(code) => TerminateOutcome::Failed(format!(
            "系统拒绝结束 Minecraft 进程（Windows 错误码 {code}）"
        )),
    }
}

#[cfg(not(windows))]
#[derive(Debug)]
struct AttachedProcess;

#[cfg(not(windows))]
impl AttachedProcess {
    fn has_exited(&self) -> Result<bool, String> {
        Ok(true)
    }

    fn terminate(&self) -> Result<(), u32> {
        Err(1)
    }

    fn exit_info(&self) -> Result<ProcessExit, String> {
        Err("当前平台不支持恢复外部游戏进程".to_string())
    }
}

#[cfg(not(windows))]
fn probe_attached_process(identity: &ProcessIdentity) -> ProcessProbe {
    if identity.pid == 0 || identity.created_at == 0 {
        ProcessProbe::Unknown("持久化记录缺少可验证的进程身份，无法确认原游戏进程状态".to_string())
    } else {
        ProcessProbe::Exited(None)
    }
}

#[cfg(not(windows))]
fn terminate_recovered_process(_identity: &ProcessIdentity) -> TerminateOutcome {
    TerminateOutcome::Failed("当前平台不支持恢复外部游戏进程".to_string())
}

#[derive(Debug, Clone, Copy)]
struct ProcessExit {
    code: Option<i32>,
    success: bool,
}

fn start_recovery_monitor(shared: Arc<GameShared>, app: Option<AppHandle>) {
    start_recovery_monitor_with_probe(
        shared,
        app,
        probe_attached_process,
        terminate_recovered_process,
    );
}

fn start_recovery_monitor_with_probe<P, T>(
    shared: Arc<GameShared>,
    app: Option<AppHandle>,
    probe: P,
    terminate: T,
) where
    P: FnMut(&ProcessIdentity) -> ProcessProbe + Send + 'static,
    T: FnMut(&ProcessIdentity) -> TerminateOutcome + Send + 'static,
{
    let (snapshot, identity, game_directory) = {
        let state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (
            state.snapshot.clone(),
            state.process_identity.clone(),
            state.game_directory.clone(),
        )
    };
    let Some(snapshot) = snapshot else {
        return;
    };
    if !is_active_status(&snapshot.status) {
        return;
    }
    let Some(identity) = identity else {
        return;
    };
    let Some(game_directory) = game_directory else {
        return;
    };
    let (stop_sender, stop_receiver) = oneshot::channel();
    let started_at = snapshot.started_at.unwrap_or(snapshot.updated_at);
    let job_id = snapshot.job_id.clone();
    let stop_requested = {
        let mut state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.stop_sender = Some(stop_sender);
        state
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.job_id == job_id && snapshot.status == "stopping")
    };
    let monitor_shared = shared.clone();
    tauri::async_runtime::spawn(async move {
        monitor_attached_process(
            monitor_shared,
            app,
            probe,
            terminate,
            identity,
            stop_receiver,
            job_id,
            started_at,
            stop_requested,
            game_directory,
        )
        .await;
    });
}

fn report_recovery_problem(
    shared: &Arc<GameShared>,
    app: Option<&AppHandle>,
    job_id: &str,
    reported_problem: &mut Option<String>,
    message: String,
) {
    if reported_problem.as_deref() == Some(message.as_str()) {
        return;
    }
    append_log(shared, app, job_id, "launcher", &message, &[]);
    let snapshot_message = message.clone();
    update_snapshot(shared, app, job_id, |snapshot| {
        snapshot.message = snapshot_message;
    });
    *reported_problem = Some(message);
}

#[allow(clippy::too_many_arguments)]
async fn monitor_attached_process<P, T>(
    shared: Arc<GameShared>,
    app: Option<AppHandle>,
    mut probe: P,
    mut terminate: T,
    identity: ProcessIdentity,
    mut stop_receiver: oneshot::Receiver<()>,
    job_id: String,
    started_at: u64,
    mut stop_requested: bool,
    game_directory: PathBuf,
) where
    P: FnMut(&ProcessIdentity) -> ProcessProbe,
    T: FnMut(&ProcessIdentity) -> TerminateOutcome,
{
    let secrets = Arc::new(Vec::<String>::new());
    let mut attached: Option<AttachedProcess> = None;
    let mut announced_stop = false;
    let mut termination_attempted_at: Option<Instant> = None;
    let mut termination_notice_sent = false;
    let mut reported_problem: Option<String> = None;
    let mut stop_failure_message: Option<String> = None;
    let exit = loop {
        if stop_requested && !announced_stop {
            announced_stop = true;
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
        }

        if attached.is_none() {
            match probe(&identity) {
                ProcessProbe::Running(process) => {
                    attached = Some(process);
                    if stop_failure_message.is_none() && reported_problem.take().is_some() {
                        let message = if stop_requested {
                            "已重新连接 Minecraft 进程，正在等待其退出"
                        } else {
                            "已重新连接 Minecraft 进程，正在继续监控运行状态"
                        };
                        append_log(
                            &shared,
                            app.as_ref(),
                            &job_id,
                            "launcher",
                            message,
                            &secrets,
                        );
                        update_snapshot(&shared, app.as_ref(), &job_id, |snapshot| {
                            snapshot.message = message.to_string();
                        });
                    }
                }
                ProcessProbe::Exited(exit) => {
                    if !stop_requested && stop_receiver.try_recv().is_ok() {
                        stop_requested = true;
                    }
                    break exit.ok_or_else(|| "原游戏进程已结束，无法读取退出码".to_string());
                }
                ProcessProbe::Reused => {
                    if !stop_requested && stop_receiver.try_recv().is_ok() {
                        stop_requested = true;
                    }
                    break Err("PID 已被其他进程复用，原游戏进程已结束".to_string());
                }
                ProcessProbe::Unknown(error) => {
                    if stop_failure_message.is_none() {
                        report_recovery_problem(
                            &shared,
                            app.as_ref(),
                            &job_id,
                            &mut reported_problem,
                            error,
                        );
                    }
                }
            }
        }

        if let Some(process) = attached.as_ref() {
            match process.has_exited() {
                Ok(true) => {
                    if !stop_requested && stop_receiver.try_recv().is_ok() {
                        stop_requested = true;
                    }
                    break process.exit_info();
                }
                Ok(false) => {}
                Err(error) => {
                    attached = None;
                    if stop_failure_message.is_none() {
                        report_recovery_problem(
                            &shared,
                            app.as_ref(),
                            &job_id,
                            &mut reported_problem,
                            format!(
                                "暂时无法确认 Minecraft 进程状态：{error}。LUMEN 将保持实例锁定并持续重试"
                            ),
                        );
                    }
                }
            }
        }

        if stop_requested
            && termination_attempted_at
                .is_none_or(|attempted_at| attempted_at.elapsed() >= STOP_GRACE)
        {
            termination_attempted_at = Some(Instant::now());
            match terminate(&identity) {
                TerminateOutcome::Requested => {
                    let recovered_from_failure = stop_failure_message.take().is_some();
                    if !termination_notice_sent || recovered_from_failure {
                        termination_notice_sent = true;
                        append_log(
                            &shared,
                            app.as_ref(),
                            &job_id,
                            "launcher",
                            "已向系统申请结束 Minecraft 进程，正在等待确认退出",
                            &secrets,
                        );
                        update_snapshot(&shared, app.as_ref(), &job_id, |snapshot| {
                            snapshot.status = "stopping".to_string();
                            snapshot.message =
                                "已请求系统结束 Minecraft 进程，正在等待退出确认…".to_string();
                        });
                    }
                    reported_problem = None;
                }
                TerminateOutcome::AlreadyExitedOrReused => {
                    attached = None;
                }
                TerminateOutcome::PermissionDenied => {
                    let message = STOP_ACCESS_DENIED_MESSAGE.to_string();
                    stop_failure_message = Some(message.clone());
                    report_recovery_problem(
                        &shared,
                        app.as_ref(),
                        &job_id,
                        &mut reported_problem,
                        message,
                    );
                }
                TerminateOutcome::Failed(error) => {
                    let message = format!(
                        "无法结束 Minecraft 进程：{error}。请在任务管理器中确认并结束对应 Java 进程；LUMEN 将保持“正在停止”并继续重试。"
                    );
                    stop_failure_message = Some(message.clone());
                    report_recovery_problem(
                        &shared,
                        app.as_ref(),
                        &job_id,
                        &mut reported_problem,
                        message,
                    );
                }
            }
        }

        let delay = if attached.is_some() {
            Duration::from_millis(100)
        } else {
            RECOVERY_RETRY_INTERVAL
        };
        if !stop_requested {
            tokio::select! {
                result = &mut stop_receiver => {
                    if result.is_ok() {
                        stop_requested = true;
                    }
                }
                _ = tokio::time::sleep(delay) => {}
            }
        } else {
            tokio::time::sleep(delay).await;
        }
    };
    if !stop_requested && stop_receiver.try_recv().is_ok() {
        stop_requested = true;
    }
    let _ = fs::remove_file(argfile_path_for_job(&shared.shared_root, &job_id));
    finish_monitored_process(
        &shared,
        app.as_ref(),
        &job_id,
        started_at,
        exit,
        stop_requested,
        &secrets,
        &game_directory,
    );
}

#[allow(clippy::too_many_arguments)]
fn finish_monitored_process(
    shared: &Arc<GameShared>,
    app: Option<&AppHandle>,
    job_id: &str,
    started_at: u64,
    exit: Result<ProcessExit, String>,
    stop_requested: bool,
    secrets: &[String],
    game_directory: &Path,
) {
    let ended_at = now_millis();
    let duration_ms = ended_at.saturating_sub(started_at);
    let exit_code = exit.as_ref().ok().and_then(|value| value.code);
    let (status, message, log_line, error) = if stop_requested {
        (
            "stopped",
            "游戏已被用户停止".to_string(),
            "Minecraft 进程已由用户停止".to_string(),
            None,
        )
    } else {
        match &exit {
            Ok(value) if value.success => (
                "normal_exit",
                "Minecraft 已正常退出".to_string(),
                "Minecraft 已正常退出（退出码 0）".to_string(),
                None,
            ),
            Ok(value) => {
                let code_text = value
                    .code
                    .map(|code| format!("退出码 {code}"))
                    .unwrap_or_else(|| "进程被系统终止".to_string());
                (
                    "abnormal_exit",
                    format!("Minecraft 异常退出（{code_text}）"),
                    format!("Minecraft 异常退出：{code_text}"),
                    Some("Minecraft 游戏进程异常退出".to_string()),
                )
            }
            Err(error) => {
                let detail = format!("无法读取 Minecraft 进程退出状态：{error}");
                (
                    "abnormal_exit",
                    "无法读取 Minecraft 退出状态".to_string(),
                    detail,
                    Some("无法读取 Minecraft 进程退出状态".to_string()),
                )
            }
        }
    };
    append_log(shared, app, job_id, "launcher", &log_line, secrets);
    let log_path = shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.session_log_path.clone())
        .map(PathBuf::from);
    let diagnosis = diagnose_terminal_session(
        status,
        exit_code,
        error.as_deref(),
        started_at,
        Some(game_directory),
        log_path.as_deref(),
        &shared.storage_root,
        job_id,
        secrets,
    );
    update_snapshot(shared, app, job_id, |snapshot| {
        snapshot.status = status.to_string();
        snapshot.message = message;
        snapshot.exit_code = exit_code;
        snapshot.ended_at = Some(ended_at);
        snapshot.duration_ms = Some(duration_ms);
        snapshot.error = error;
        snapshot.diagnosis = Some(diagnosis);
    });
    let mut state = shared
        .state
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    state.stop_sender = None;
    state.process_identity = None;
    let _ = persist_state_record(shared, &state);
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
    argfile_path: Option<PathBuf>,
    game_directory: PathBuf,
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
    if let Some(path) = argfile_path {
        let _ = fs::remove_file(path);
    }
    finish_monitored_process(
        &shared,
        app.as_ref(),
        &job_id,
        started_at,
        exit.map(|status| ProcessExit {
            code: status.code(),
            success: status.success(),
        }),
        stop_requested,
        &secrets,
        &game_directory,
    );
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
    use crate::instances::InstanceInput;
    use crate::vanilla::download::sha1_bytes;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
    use std::thread;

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

    fn java_info(major_version: u32) -> JavaInfo {
        JavaInfo {
            major_version,
            is_64_bit: true,
        }
    }

    fn memory_snapshot(total_mb: u64, available_mb: u64) -> MemorySnapshot {
        MemorySnapshot {
            total_mb,
            available_mb,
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
        let built =
            build_jvm_arguments(&raw, &target, &values, 4096, 0, java_info(21), None).unwrap();
        let arguments = built.arguments;
        assert!(arguments.contains(&"-Xmx4096M".to_string()));
        assert!(!arguments
            .iter()
            .any(|argument| argument.starts_with("-Xms")));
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
        let arguments = build_jvm_arguments(
            &raw,
            &target,
            &values_with_path,
            4096,
            0,
            java_info(21),
            Some(&logging),
        )
        .unwrap()
        .arguments;
        assert!(arguments.contains(&"-Dlog4j.configurationFile=C:\\logs\\client.xml".to_string()));
    }

    #[test]
    fn safe_native_heap_and_gc_policy_are_preserved_without_launcher_duplicates() {
        let target = windows_target();
        let values = placeholder_map();
        let raw = json!({
            "arguments": {
                "jvm": [
                    "-Xmx4G",
                    "-Xms2G",
                    "-XX:+UseZGC",
                    "-Dpreserved=true"
                ]
            }
        });
        let built = build_jvm_arguments_with_snapshot(
            &raw,
            &target,
            &values,
            0,
            0,
            java_info(21),
            memory_snapshot(32768, 16384),
            None,
        )
        .unwrap();

        assert_eq!(built.memory.heap_mib, 4096);
        assert_eq!(built.memory.source, MemorySource::NativeJvmArgs);
        assert_eq!(
            built
                .arguments
                .iter()
                .filter(|argument| argument.starts_with("-Xmx"))
                .count(),
            1
        );
        assert!(built.arguments.contains(&"-Xms2G".to_string()));
        assert!(built.arguments.contains(&"-XX:+UseZGC".to_string()));
        assert!(!built.arguments.contains(&"-XX:+UseG1GC".to_string()));
    }

    #[test]
    fn unsafe_native_heap_is_replaced_with_a_guard_while_other_heap_flags_remain() {
        let target = windows_target();
        let values = placeholder_map();
        let raw = json!({
            "arguments": {
                "jvm": [
                    "-Xmx8G",
                    "-XX:MaxHeapSize=8G",
                    "-Xms1G",
                    "-Dpreserved=true"
                ]
            }
        });
        let built = build_jvm_arguments_with_snapshot(
            &raw,
            &target,
            &values,
            0,
            0,
            java_info(21),
            memory_snapshot(8192, 4096),
            None,
        )
        .unwrap();

        assert_eq!(built.memory.source, MemorySource::Automatic);
        assert_eq!(built.memory.heap_mib, 2304);
        assert!(built.arguments.contains(&"-Xmx2304M".to_string()));
        assert_eq!(
            built
                .arguments
                .iter()
                .filter(|argument| is_upper_heap_argument(argument))
                .count(),
            1
        );
        assert!(built.arguments.contains(&"-Xms1G".to_string()));
        assert!(built.arguments.contains(&"-Dpreserved=true".to_string()));
    }

    #[test]
    fn manual_instance_memory_replaces_native_upper_bounds_without_removing_initial_heap() {
        let target = windows_target();
        let values = placeholder_map();
        let raw = json!({
            "arguments": {
                "jvm": [
                    "-Xmx4G",
                    "-XX:MaxRAMPercentage=25",
                    "-Xms2G",
                    "-Dpreserved=true"
                ]
            }
        });
        let built = build_jvm_arguments_with_snapshot(
            &raw,
            &target,
            &values,
            8192,
            0,
            java_info(21),
            memory_snapshot(32768, 16384),
            None,
        )
        .unwrap();

        assert_eq!(built.memory.source, MemorySource::InstanceOverride);
        assert!(built.arguments.contains(&"-Xmx8192M".to_string()));
        assert_eq!(
            built
                .arguments
                .iter()
                .filter(|argument| is_upper_heap_argument(argument))
                .count(),
            1
        );
        assert!(built.arguments.contains(&"-Xms2G".to_string()));
        assert!(built.arguments.contains(&"-Dpreserved=true".to_string()));
    }

    #[test]
    fn native_max_heap_size_and_initial_heap_are_not_treated_as_unknown_arguments() {
        let target = windows_target();
        let values = placeholder_map();
        let raw = json!({
            "arguments": {
                "jvm": [
                    "-XX:MaxHeapSize=4G",
                    "-XX:InitialHeapSize=1G"
                ]
            }
        });
        let built = build_jvm_arguments_with_snapshot(
            &raw,
            &target,
            &values,
            0,
            0,
            java_info(21),
            memory_snapshot(32768, 16384),
            None,
        )
        .unwrap();

        assert_eq!(built.memory.heap_mib, 4096);
        assert_eq!(built.memory.source, MemorySource::NativeJvmArgs);
        assert!(!built
            .arguments
            .iter()
            .any(|argument| argument.starts_with("-Xmx")));
        assert!(built.arguments.contains(&"-XX:MaxHeapSize=4G".to_string()));
        assert!(built
            .arguments
            .contains(&"-XX:InitialHeapSize=1G".to_string()));
    }

    #[test]
    fn modern_minecraft_ergonomic_heap_policy_is_kept_without_an_injected_xmx() {
        let target = windows_target();
        let values = placeholder_map();
        let raw = json!({
            "arguments": {
                "jvm": [
                    "-XX:ErgoHeapSizeLimit=4G",
                    "-XX:MaxRAMPercentage=25"
                ]
            }
        });
        let built = build_jvm_arguments_with_snapshot(
            &raw,
            &target,
            &values,
            0,
            0,
            JavaInfo {
                major_version: 25,
                is_64_bit: true,
            },
            memory_snapshot(32768, 16384),
            None,
        )
        .unwrap();

        assert_eq!(built.memory.heap_mib, 4096);
        assert_eq!(built.memory.source, MemorySource::NativeJvmArgs);
        assert!(!built
            .arguments
            .iter()
            .any(|argument| argument.starts_with("-Xmx")));
        assert!(built
            .arguments
            .contains(&"-XX:ErgoHeapSizeLimit=4G".to_string()));
        assert!(built
            .arguments
            .contains(&"-XX:MaxRAMPercentage=25".to_string()));
    }

    #[tokio::test]
    async fn memory_preview_for_a_new_instance_uses_the_shared_resolver() {
        let temp = TempRoot::new("memory-preview-new-instance");
        let game = GameManager::new(temp.path.clone());
        let java = JavaManager::new(temp.path.clone());
        let input = MemoryPreviewInput {
            memory_mb: 0,
            minecraft_version: "26.4.1".to_string(),
            mod_loader: "vanilla".to_string(),
            mod_loader_version: String::new(),
            java_path: String::new(),
        };

        let resolution = game
            .preview_memory(None, &input, &java)
            .await
            .expect("new instance preview should return a resolution");

        assert_eq!(resolution.source, MemorySource::Automatic);
        assert_eq!(resolution.mod_count, 0);
        assert_eq!(resolution.gc_args, vec!["-XX:+UseG1GC".to_string()]);
        assert!(resolution
            .warnings
            .iter()
            .any(|warning| warning.contains("新实例尚未安装")));
    }

    #[test]
    fn java_argfile_quotes_paths_and_escapes_special_characters() {
        let text = format_java_argfile(&[
            r"-Dpath=C:\Users\Test User\minecraft".to_string(),
            "-Dquote=a\"b".to_string(),
        ])
        .unwrap();
        let lines = text.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], r#""-Dpath=C:\\Users\\Test User\\minecraft""#);
        assert_eq!(lines[1], r#""-Dquote=a\"b""#);
    }

    #[cfg(windows)]
    #[test]
    fn long_java_21_command_uses_argfile_without_writing_access_token() {
        let temp = TempRoot::new("argfile");
        let token = "argfile-secret-token";
        let classpath = "a".repeat(WINDOWS_COMMAND_LINE_LIMIT + 100);
        let jvm_arguments = vec![
            "-Xmx2G".to_string(),
            "-cp".to_string(),
            classpath,
            "-Djava.library.path=C:\\natives".to_string(),
        ];
        let game_arguments = vec![
            "--accessToken".to_string(),
            token.to_string(),
            "--clientId".to_string(),
            String::new(),
        ];
        let mut arguments = jvm_arguments.clone();
        arguments.push("example.Main".to_string());
        arguments.extend(game_arguments.iter().cloned());
        let launch = LaunchSpec {
            executable: PathBuf::from(r"C:\Program Files\Java\bin\java.exe"),
            arguments,
            jvm_arguments,
            main_class: "example.Main".to_string(),
            game_arguments,
            working_directory: temp.path.clone(),
            memory: None,
        };
        let prepared =
            prepare_process_arguments(&temp.path, "job-argfile", &launch, 21, &[token.to_string()])
                .expect("long Java 21 command should use @argfile");
        let argfile = prepared.argfile_path.expect("argfile path");
        assert!(prepared.arguments[0].starts_with('@'));
        assert_eq!(prepared.arguments[1], "example.Main");
        assert!(prepared.arguments.contains(&token.to_string()));
        let contents = fs::read_to_string(&argfile).unwrap();
        assert!(contents.contains("-cp"));
        assert!(!contents.contains(token));
        assert!(argfile.is_file());
    }

    #[cfg(windows)]
    #[test]
    fn long_java_8_command_reports_actionable_limit_error() {
        let temp = TempRoot::new("argfile-java8");
        let jvm_arguments = vec![
            "-cp".to_string(),
            "a".repeat(WINDOWS_COMMAND_LINE_LIMIT + 100),
        ];
        let mut arguments = jvm_arguments.clone();
        arguments.push("example.Main".to_string());
        let launch = LaunchSpec {
            executable: PathBuf::from("java.exe"),
            arguments,
            jvm_arguments,
            main_class: "example.Main".to_string(),
            game_arguments: Vec::new(),
            working_directory: temp.path.clone(),
            memory: None,
        };
        let error = prepare_process_arguments(&temp.path, "job-java8", &launch, 8, &[])
            .err()
            .expect("Java 8 cannot use @argfile");
        assert!(error.contains("Java 8"), "{error}");
        assert!(error.contains("@argfile"), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn windows_command_line_limit_reserves_the_terminating_nul() {
        let temp = TempRoot::new("argfile-boundary");
        let executable = "java.exe";
        let fixed_units = windows_command_line_units(executable, &["M".to_string()]);
        let exact_argument_length = WINDOWS_COMMAND_LINE_LIMIT - fixed_units - 1;
        let exact_argument = "a".repeat(exact_argument_length);
        let exact_launch = LaunchSpec {
            executable: PathBuf::from(executable),
            arguments: vec![exact_argument.clone(), "M".to_string()],
            jvm_arguments: vec![exact_argument.clone()],
            main_class: "M".to_string(),
            game_arguments: Vec::new(),
            working_directory: temp.path.clone(),
            memory: None,
        };
        assert_eq!(
            windows_command_line_units(executable, &exact_launch.arguments),
            WINDOWS_COMMAND_LINE_LIMIT
        );
        let direct = prepare_process_arguments(&temp.path, "job-boundary", &exact_launch, 21, &[])
            .expect("the maximum command line excluding the terminating NUL should be direct");
        assert!(direct.argfile_path.is_none());
        assert_eq!(direct.arguments, exact_launch.arguments);

        let over_argument = "a".repeat(exact_argument_length + 1);
        let over_launch = LaunchSpec {
            executable: PathBuf::from(executable),
            arguments: vec![over_argument.clone(), "M".to_string()],
            jvm_arguments: vec![over_argument],
            main_class: "M".to_string(),
            game_arguments: Vec::new(),
            working_directory: temp.path.clone(),
            memory: None,
        };
        assert_eq!(
            windows_command_line_units(executable, &over_launch.arguments),
            WINDOWS_COMMAND_LINE_LIMIT + 1
        );
        let argfile =
            prepare_process_arguments(&temp.path, "job-boundary-over", &over_launch, 21, &[])
                .expect("one UTF-16 unit over the argument limit should use @argfile");
        assert!(argfile.argfile_path.is_some());
        let error =
            prepare_process_arguments(&temp.path, "job-boundary-over-java8", &over_launch, 8, &[])
                .err()
                .expect("Java 8 cannot pass a command line including the terminating NUL");
        assert!(error.contains("@argfile"), "{error}");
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

    fn serve_bytes_once(body: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let deadline = Instant::now() + Duration::from_secs(60);
            while Instant::now() < deadline {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
                        let mut request = Vec::new();
                        let mut buffer = [0_u8; 1024];
                        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                            match stream.read(&mut buffer) {
                                Ok(0) | Err(_) => break,
                                Ok(read) => request.extend_from_slice(&buffer[..read]),
                            }
                        }
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                        return;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => return,
                }
            }
        });
        format!("http://{address}/lib-1.jar")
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
        let native_rel = "example/native/1/native-1-natives-windows.jar";
        let native_archive_path = shared_root.join("libraries").join(native_rel);
        fs::create_dir_all(native_archive_path.parent().unwrap()).unwrap();
        let native_file_bytes = b"native-dll-fixture";
        {
            let mut writer = zip::ZipWriter::new(fs::File::create(&native_archive_path).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("META-INF/MANIFEST.MF", options).unwrap();
            writer.write_all(b"manifest").unwrap();
            writer.start_file("example.dll", options).unwrap();
            writer.write_all(native_file_bytes).unwrap();
            writer.finish().unwrap();
        }
        let native_archive_hash = sha1_bytes(&fs::read(&native_archive_path).unwrap());
        let native_archive_size = fs::metadata(&native_archive_path).unwrap().len();
        write_file(&natives_directory.join("example.dll"), native_file_bytes);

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
                },
                {
                    "name": "example:native:1:natives-windows",
                    "downloads": {
                        "artifact": {
                            "path": native_rel,
                            "sha1": native_archive_hash,
                            "size": native_archive_size,
                            "url": ""
                        }
                    },
                    "extract": {
                        "exclude": ["META-INF/"]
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
                "nativeFiles": 1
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
    async fn launch_preparation_repairs_library_client_native_and_resource_files() {
        let fixture = create_install_fixture("1.5.2");
        let manager = GameManager::new(fixture.app_data.clone());
        let job_id = "game-test";
        let storage = storage_segment("1.5.2");
        let version_json_path = fixture
            .game_directory
            .join("versions")
            .join(&storage)
            .join(format!("{storage}.json"));
        let library_url = serve_bytes_once(b"library-fixture".to_vec());
        let mut version_json: Value =
            serde_json::from_slice(&fs::read(&version_json_path).unwrap()).unwrap();
        version_json["libraries"][0]["downloads"]["artifact"]["url"] = json!(library_url);
        fs::write(
            &version_json_path,
            serde_json::to_vec_pretty(&version_json).unwrap(),
        )
        .unwrap();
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
                diagnosis: None,
                session_log_path: None,
                updated_at: 0,
            });
        }
        let good = prepare_launch(
            &manager.shared,
            None,
            job_id,
            &fixture.instance,
            std::slice::from_ref(&fixture.token),
        )
        .await
        .expect("valid installation");
        assert_eq!(good.plan.version_id, "1.5.2");

        let library = fixture
            .shared_root
            .join("libraries")
            .join("example/lib/1/lib-1.jar");
        fs::write(&library, b"corrupted").unwrap();
        let client_copy = fixture
            .game_directory
            .join("versions")
            .join(&storage)
            .join(format!("{storage}.jar"));
        fs::remove_file(&client_copy).unwrap();
        let resource_copy = fixture.game_directory.join("resources").join("test.txt");
        fs::remove_file(&resource_copy).unwrap();
        let natives_directory = fixture
            .game_directory
            .join("versions")
            .join(&storage)
            .join("natives");
        fs::write(natives_directory.join("example.dll"), b"corrupted-native").unwrap();
        fs::write(natives_directory.join("stale.dll"), b"unexpected").unwrap();

        let repaired = prepare_launch(
            &manager.shared,
            None,
            job_id,
            &fixture.instance,
            std::slice::from_ref(&fixture.token),
        )
        .await
        .expect("launch preparation should repair missing and corrupted files");
        assert_eq!(repaired.plan.version_id, "1.5.2");
        assert_eq!(fs::read(&library).unwrap(), b"library-fixture");
        assert_eq!(fs::read(&client_copy).unwrap(), b"client-jar-fixture");
        assert_eq!(fs::read(&resource_copy).unwrap(), b"legacy-resource");
        assert_eq!(
            fs::read(natives_directory.join("example.dll")).unwrap(),
            b"native-dll-fixture"
        );
        assert!(!natives_directory.join("stale.dll").exists());
    }

    #[tokio::test]
    async fn launch_preparation_replaces_files_blocking_native_and_legacy_resource_roots() {
        let fixture = create_install_fixture("1.5.2");
        let manager = GameManager::new(fixture.app_data.clone());
        let storage = storage_segment("1.5.2");
        let natives_directory = fixture
            .game_directory
            .join("versions")
            .join(&storage)
            .join("natives");
        fs::remove_dir_all(&natives_directory).unwrap();
        fs::write(&natives_directory, b"unexpected-root-file").unwrap();
        let resources_directory = fixture.game_directory.join("resources");
        fs::remove_dir_all(&resources_directory).unwrap();
        fs::write(&resources_directory, b"unexpected-root-file").unwrap();

        let repaired = prepare_launch(
            &manager.shared,
            None,
            "game-root-file-test",
            &fixture.instance,
            std::slice::from_ref(&fixture.token),
        )
        .await
        .expect("file-blocked native and legacy resource roots should be rebuilt");

        assert_eq!(repaired.plan.version_id, "1.5.2");
        assert_eq!(
            fs::read(natives_directory.join("example.dll")).unwrap(),
            b"native-dll-fixture"
        );
        assert_eq!(
            fs::read(resources_directory.join("test.txt")).unwrap(),
            b"legacy-resource"
        );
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
            std::slice::from_ref(&fixture.token),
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
            std::slice::from_ref(&fixture.token),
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
            java_info(21),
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
            std::slice::from_ref(&fixture.token),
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
            java_info(21),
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
            std::slice::from_ref(&fixture.token),
        )
        .await
        .err()
        .expect("tampered Forge client library must fail");
        assert!(error.contains("离线依赖"), "{error}");
        assert!(error.contains("没有下载地址"), "{error}");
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
            java_info(21),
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

    #[test]
    fn native_verification_rejects_unexpected_files() {
        let fixture = create_install_fixture("1.5.2");
        let preparation = load_launch_preparation(
            &fixture.shared_root,
            &fixture.instance_directory,
            &fixture.game_directory,
            "1.5.2",
        )
        .expect("load preparation");
        let unexpected = preparation.plan.natives_directory.join("stale.dll");
        fs::write(&unexpected, b"unexpected").unwrap();
        let error = verify_natives(&preparation.plan, Some(1))
            .expect_err("unexpected native files must be rejected");
        assert!(error.contains("非预期文件"), "{error}");
        assert!(error.contains("stale.dll"), "{error}");
    }

    #[tokio::test]
    async fn virtual_assets_repair_and_launch_use_the_shared_index_directory() {
        let fixture = create_install_fixture("1.5.2");
        let manager = GameManager::new(fixture.app_data.clone());
        let asset_index_path = fixture
            .shared_root
            .join("assets")
            .join("indexes")
            .join("legacy.json");
        let mut asset_index: Value =
            serde_json::from_slice(&fs::read(&asset_index_path).unwrap()).unwrap();
        asset_index["map_to_resources"] = json!(false);
        asset_index["virtual"] = json!(true);
        let asset_index_bytes = serde_json::to_vec(&asset_index).unwrap();
        fs::write(&asset_index_path, &asset_index_bytes).unwrap();
        let storage = storage_segment("1.5.2");
        let version_json_path = fixture
            .game_directory
            .join("versions")
            .join(&storage)
            .join(format!("{storage}.json"));
        let mut version_json: Value =
            serde_json::from_slice(&fs::read(&version_json_path).unwrap()).unwrap();
        version_json["assetIndex"]["sha1"] = json!(sha1_bytes(&asset_index_bytes));
        version_json["assetIndex"]["size"] = json!(asset_index_bytes.len());
        fs::write(
            &version_json_path,
            serde_json::to_vec_pretty(&version_json).unwrap(),
        )
        .unwrap();

        let virtual_root = fixture
            .shared_root
            .join("assets")
            .join("virtual")
            .join("legacy");
        fs::create_dir_all(virtual_root.parent().unwrap()).unwrap();
        fs::write(&virtual_root, b"unexpected-root-file").unwrap();
        let preparation = prepare_launch(
            &manager.shared,
            None,
            "game-virtual-test",
            &fixture.instance,
            std::slice::from_ref(&fixture.token),
        )
        .await
        .expect("virtual resources should be repaired");
        assert_eq!(
            fs::read(virtual_root.join("test.txt")).unwrap(),
            b"legacy-resource"
        );
        let spec = build_launch_spec(
            &fixture.shared_root,
            &fixture.instance,
            &preparation,
            PathBuf::from("java.exe"),
            &identity(&fixture.token),
            &windows_target(),
            java_info(21),
        )
        .expect("build virtual asset launch spec");
        let assets_index = spec
            .arguments
            .iter()
            .position(|argument| argument == "--assetsDir")
            .expect("assetsDir");
        assert_eq!(
            PathBuf::from(&spec.arguments[assets_index + 1])
                .canonicalize()
                .unwrap(),
            virtual_root.canonicalize().unwrap()
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn process_monitor_captures_logs_exit_codes_and_redacts_tokens() {
        let temp = TempRoot::new("process");
        let shared = Arc::new(GameShared {
            shared_root: temp.path.clone(),
            storage_root: temp.path.join("game"),
            state: Mutex::new(GameState {
                snapshot: None,
                logs: VecDeque::new(),
                next_sequence: 0,
                stop_sender: None,
                process_identity: None,
                game_directory: None,
                operations: Vec::new(),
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
            None,
            temp.path.clone(),
        )
        .await
        .expect("spawn test process");
        assert_eq!(running.status, "running");
        let terminal = loop {
            let terminal = {
                let state = shared
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state
                    .snapshot
                    .as_ref()
                    .filter(|snapshot| !is_active_status(&snapshot.status))
                    .cloned()
            };
            if let Some(snapshot) = terminal {
                break snapshot;
            }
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
            storage_root: temp.path.join("game"),
            state: Mutex::new(GameState {
                snapshot: None,
                logs: VecDeque::new(),
                next_sequence: 0,
                stop_sender: None,
                process_identity: None,
                game_directory: None,
                operations: Vec::new(),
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
            None,
            temp.path.clone(),
        )
        .await
        .expect("spawn normal process");
        let normal = loop {
            let normal = {
                let state = shared
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state
                    .snapshot
                    .as_ref()
                    .filter(|snapshot| !is_active_status(&snapshot.status))
                    .cloned()
            };
            if let Some(snapshot) = normal {
                break snapshot;
            }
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
            None,
            temp.path.clone(),
        )
        .await
        .expect("spawn stoppable process");
        assert!(manager.stop().expect("request stop"));
        let stopped = loop {
            let stopped = {
                let state = shared
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state
                    .snapshot
                    .as_ref()
                    .filter(|snapshot| !is_active_status(&snapshot.status))
                    .cloned()
            };
            if let Some(snapshot) = stopped {
                break snapshot;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        };
        assert_eq!(stopped.status, "stopped");
        assert!(stopped.ended_at.is_some());
        assert!(stopped.duration_ms.is_some());
    }

    #[test]
    fn persisted_terminal_session_and_sanitized_logs_survive_restart() {
        let temp = TempRoot::new("persist-terminal");
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-persist-terminal";
        let log_path = log_path_for_job(&manager.shared.storage_root, job_id);
        prepare_log_storage(&manager.shared.storage_root, &log_path);
        let timestamp = now_millis();
        {
            let mut state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.snapshot = Some(GameLaunchSnapshot {
                job_id: job_id.to_string(),
                instance_id: "instance".to_string(),
                instance_name: "Persisted".to_string(),
                version_id: "1.21.1".to_string(),
                status: "normal_exit".to_string(),
                message: "Minecraft 已正常退出".to_string(),
                progress: 100.0,
                pid: None,
                started_at: Some(timestamp - 500),
                ended_at: Some(timestamp),
                duration_ms: Some(500),
                exit_code: Some(0),
                error: None,
                diagnosis: Some(GameDiagnosis {
                    code: "clean_exit".to_string(),
                    title: "进程正常退出".to_string(),
                    summary: "退出码 0".to_string(),
                    archive_path: None,
                    crash_report_path: None,
                }),
                session_log_path: Some(log_path.display().to_string()),
                updated_at: timestamp,
            });
            state.next_sequence = 0;
        }
        append_log(
            &manager.shared,
            None,
            job_id,
            "stdout",
            "session-secret-token",
            &["session-secret-token".to_string()],
        );
        append_log(&manager.shared, None, job_id, "launcher", "普通日志", &[]);
        {
            let state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            persist_state_record(&manager.shared, &state).expect("persist terminal session");
        }

        let recovered = GameManager::new(temp.path.clone());
        let snapshot = recovered.snapshot().expect("restored snapshot");
        assert_eq!(snapshot.status, "normal_exit");
        assert_eq!(snapshot.exit_code, Some(0));
        assert!(snapshot.diagnosis.is_some());
        let logs = recovered.recent_logs();
        assert_eq!(logs.len(), 2);
        assert!(logs.iter().any(|entry| entry.line == "[已脱敏]"));
        assert!(logs.iter().any(|entry| entry.line == "普通日志"));
        let persisted_log = fs::read_to_string(&log_path).expect("persisted log");
        assert!(!persisted_log.contains("session-secret-token"));
        assert!(persisted_log.contains("[已脱敏]"));
    }

    #[test]
    fn active_instance_rejects_mutating_operations_until_stopped() {
        let temp = TempRoot::new("active-guard");
        let manager = GameManager::new(temp.path.clone());
        {
            let mut state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.snapshot = Some(GameLaunchSnapshot {
                job_id: "job-active".to_string(),
                instance_id: "instance-a".to_string(),
                instance_name: "Active".to_string(),
                version_id: "1.21.1".to_string(),
                status: "running".to_string(),
                message: "running".to_string(),
                progress: 100.0,
                pid: Some(1234),
                started_at: Some(now_millis()),
                ended_at: None,
                duration_ms: None,
                exit_code: None,
                error: None,
                diagnosis: None,
                session_log_path: None,
                updated_at: now_millis(),
            });
        }
        assert!(manager
            .ensure_instance_idle("instance-a", "删除实例")
            .is_err());
        assert!(manager
            .reserve_instance_operation("instance-a", "更新整合包")
            .is_err());
        assert!(manager
            .ensure_instance_idle("instance-b", "删除实例")
            .is_ok());
        {
            let mut state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.snapshot.as_mut().unwrap().status = "stopped".to_string();
        }
        assert!(manager
            .ensure_instance_idle("instance-a", "删除实例")
            .is_ok());
        assert!(manager
            .reserve_instance_operation("instance-a", "更新整合包")
            .is_ok());
    }

    fn create_test_instance(root: &TempRoot, instances: &InstanceManager, name: &str) -> String {
        instances
            .create_instance(InstanceInput {
                name: name.to_string(),
                minecraft_version: "1.21.1".to_string(),
                memory_mb: 2048,
                java_path: String::new(),
                mod_loader: "vanilla".to_string(),
                mod_loader_version: String::new(),
            })
            .expect("create test instance")
            .instances
            .into_iter()
            .find(|instance| instance.name == name)
            .unwrap_or_else(|| {
                panic!(
                    "test instance {} missing under {}",
                    name,
                    root.path.display()
                )
            })
            .id
    }

    #[test]
    fn launch_reservation_blocks_instance_mutation_before_identity_request() {
        let temp = TempRoot::new("launch-reservation");
        let instances = InstanceManager::new(temp.path.clone());
        let instance_id = create_test_instance(&temp, &instances, "Reserved");
        let manager = GameManager::new(temp.path.clone());

        let reservation = manager
            .begin_launch_without_events(&instances, &instance_id)
            .expect("reserve launch");
        assert_eq!(
            manager.snapshot().expect("reserved launch snapshot").status,
            "validating"
        );
        assert!(manager
            .reserve_instance_operation(&instance_id, "修改实例配置")
            .is_err());
        assert!(manager
            .ensure_instance_idle(&instance_id, "删除实例")
            .is_err());
        assert!(manager
            .reserve_runtime_operation("删除 Java Runtime")
            .is_err());

        drop(reservation);
        let failed = manager.snapshot().expect("failed reservation snapshot");
        assert_eq!(failed.status, "failed");
        assert!(failed
            .error
            .as_deref()
            .is_some_and(|error| error.contains("取消或中断")));
        assert!(manager
            .ensure_instance_idle(&instance_id, "删除实例")
            .is_ok());
    }

    #[test]
    fn instance_operation_reservation_is_atomic_and_released_on_drop() {
        let temp = TempRoot::new("operation-reservation");
        let instances = InstanceManager::new(temp.path.clone());
        let first = create_test_instance(&temp, &instances, "First");
        let second = create_test_instance(&temp, &instances, "Second");
        let manager = GameManager::new(temp.path.clone());

        let operation = manager
            .reserve_instance_operation(&first, "更新整合包")
            .expect("reserve update");
        assert!(manager
            .reserve_instance_operation(&first, "删除 Mod")
            .is_err());
        assert!(manager
            .begin_launch_without_events(&instances, &first)
            .is_err());
        let other = manager
            .reserve_instance_operation(&second, "修改实例配置")
            .expect("unrelated instance remains available");
        drop(other);
        drop(operation);

        let reservation = manager
            .begin_launch_without_events(&instances, &first)
            .expect("launch can be reserved after operation");
        let error = manager.fail_launch(reservation, "模拟启动准备失败");
        assert_eq!(error, "模拟启动准备失败");
        assert_eq!(manager.snapshot().unwrap().status, "failed");
        assert!(manager
            .reserve_instance_operation(&first, "修改实例配置")
            .is_ok());
    }

    #[test]
    fn concurrent_instance_commands_allow_exactly_one_reservation() {
        let temp = TempRoot::new("concurrent-operation-reservation");
        let instances = InstanceManager::new(temp.path.clone());
        let instance_id = create_test_instance(&temp, &instances, "Concurrent");
        let manager = GameManager::new(temp.path.clone());
        let start = std::sync::Barrier::new(2);
        let finish = std::sync::Barrier::new(2);
        let reserved = AtomicUsize::new(0);
        let rejected = AtomicUsize::new(0);

        std::thread::scope(|scope| {
            for action in ["修改实例配置", "更新整合包"] {
                let start = &start;
                let finish = &finish;
                let reserved = &reserved;
                let rejected = &rejected;
                let manager = &manager;
                let instance_id = &instance_id;
                scope.spawn(move || {
                    start.wait();
                    match manager.reserve_instance_operation(instance_id, action) {
                        Ok(guard) => {
                            reserved.fetch_add(1, Ordering::SeqCst);
                            finish.wait();
                            drop(guard);
                        }
                        Err(error) => {
                            assert!(
                                error.contains("实例正在"),
                                "unexpected reservation error: {error}"
                            );
                            rejected.fetch_add(1, Ordering::SeqCst);
                            finish.wait();
                        }
                    }
                });
            }
        });

        assert_eq!(reserved.load(Ordering::SeqCst), 1);
        assert_eq!(rejected.load(Ordering::SeqCst), 1);
        assert!(manager
            .reserve_instance_operation(&instance_id, "删除 Mod")
            .is_ok());
    }

    #[test]
    fn runtime_reservation_blocks_all_launches_and_releases_after_drop() {
        let temp = TempRoot::new("runtime-reservation");
        let instances = InstanceManager::new(temp.path.clone());
        let first = create_test_instance(&temp, &instances, "First Runtime");
        let second = create_test_instance(&temp, &instances, "Second Runtime");
        let manager = GameManager::new(temp.path.clone());

        let runtime = manager
            .reserve_runtime_operation("删除 Java Runtime")
            .expect("reserve runtime maintenance");
        assert!(manager
            .reserve_runtime_operation("安装 Java Runtime")
            .is_err());
        assert!(manager
            .begin_launch_without_events(&instances, &first)
            .is_err());
        assert!(manager
            .reserve_instance_operation(&second, "修改实例配置")
            .is_err());
        drop(runtime);

        assert!(manager
            .begin_launch_without_events(&instances, &first)
            .is_ok());
    }

    #[test]
    fn restart_distinguishes_interrupted_start_and_lost_process() {
        for (label, status, expected_code) in [
            ("preparing", "preparing", "launcher_restarted"),
            ("running", "running", "process_lost"),
        ] {
            let temp = TempRoot::new(&format!("restart-code-{label}"));
            let manager = GameManager::new(temp.path.clone());
            let job_id = format!("game-{label}");
            let log_path = log_path_for_job(&manager.shared.storage_root, &job_id);
            prepare_log_storage(&manager.shared.storage_root, &log_path);
            let timestamp = now_millis();
            {
                let mut state = manager
                    .shared
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state.snapshot = Some(GameLaunchSnapshot {
                    job_id: job_id.clone(),
                    instance_id: "instance".to_string(),
                    instance_name: "Restart".to_string(),
                    version_id: "1.21.1".to_string(),
                    status: status.to_string(),
                    message: "active".to_string(),
                    progress: 50.0,
                    pid: (status == "running").then_some(u32::MAX),
                    started_at: (status == "running").then_some(timestamp),
                    ended_at: None,
                    duration_ms: None,
                    exit_code: None,
                    error: None,
                    diagnosis: None,
                    session_log_path: Some(log_path.display().to_string()),
                    updated_at: timestamp,
                });
                state.process_identity = (status == "running").then_some(ProcessIdentity {
                    pid: u32::MAX,
                    created_at: 1,
                });
                state.game_directory = Some(temp.path.clone());
            }
            {
                let state = manager
                    .shared
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                persist_state_record(&manager.shared, &state).expect("persist interrupted session");
            }
            drop(manager);

            let recovered = GameManager::new(temp.path.clone());
            let snapshot = recovered.snapshot().expect("recovered snapshot");
            assert_eq!(
                snapshot
                    .diagnosis
                    .as_ref()
                    .map(|diagnosis| diagnosis.code.as_str()),
                Some(expected_code)
            );
            if expected_code == "launcher_restarted" {
                assert_eq!(snapshot.status, "failed");
            } else {
                assert_eq!(snapshot.status, "abnormal_exit");
            }
        }
    }

    #[test]
    fn restart_marks_missing_process_and_archives_diagnosed_crash_report() {
        let temp = TempRoot::new("recover-crash");
        let game_directory = temp.path.join("game-dir");
        let crash_directory = game_directory.join("crash-reports");
        fs::create_dir_all(&crash_directory).unwrap();
        fs::write(
            crash_directory.join("crash-2026-12-21.txt"),
            concat!(
                "---- Minecraft Crash Report ----\n",
                "java.lang.OutOfMemoryError: Java heap space\n",
                "accessToken=json-secret-value\n",
                "\"accessToken\":\"json-secret-value\"\n",
                "token:legacy-secret:uuid-value\n"
            ),
        )
        .unwrap();
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-recover-crash";
        let log_path = log_path_for_job(&manager.shared.storage_root, job_id);
        prepare_log_storage(&manager.shared.storage_root, &log_path);
        let started_at = now_millis().saturating_sub(1_000);
        {
            let mut state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.snapshot = Some(GameLaunchSnapshot {
                job_id: job_id.to_string(),
                instance_id: "instance".to_string(),
                instance_name: "Crash".to_string(),
                version_id: "1.20.1".to_string(),
                status: "running".to_string(),
                message: "Minecraft 运行中".to_string(),
                progress: 100.0,
                pid: Some(u32::MAX),
                started_at: Some(started_at),
                ended_at: None,
                duration_ms: None,
                exit_code: None,
                error: None,
                diagnosis: None,
                session_log_path: Some(log_path.display().to_string()),
                updated_at: started_at,
            });
            state.process_identity = Some(ProcessIdentity {
                pid: u32::MAX,
                created_at: 1,
            });
            state.game_directory = Some(game_directory.clone());
            state.next_sequence = 0;
        }
        append_log(
            &manager.shared,
            None,
            job_id,
            "stdout",
            "persisted line",
            &[],
        );
        {
            let state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            persist_state_record(&manager.shared, &state).expect("persist running session");
        }

        let recovered = GameManager::new(temp.path.clone());
        let snapshot = recovered.snapshot().expect("recovered snapshot");
        assert_eq!(snapshot.status, "abnormal_exit");
        assert!(snapshot.exit_code.is_none());
        let diagnosis = snapshot.diagnosis.expect("diagnosis");
        assert_eq!(diagnosis.code, "out_of_memory");
        let crash_report = diagnosis.crash_report_path.expect("crash report copy");
        let archived = fs::read_to_string(&crash_report).expect("archived report");
        assert!(archived.contains("[已脱敏]"));
        assert!(!archived.contains("json-secret-value"));
        assert!(!archived.contains("legacy-secret"));
        assert!(!archived.contains("uuid-value"));
        let archive = diagnosis.archive_path.expect("archive directory");
        assert!(PathBuf::from(archive).join("diagnosis.json").is_file());
        assert!(PathBuf::from(&crash_report).is_file());
        assert!(!argfile_path_for_job(&recovered.shared.shared_root, job_id).exists());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn restarted_manager_reattaches_and_safely_stops_existing_process() {
        let temp = TempRoot::new("reattach");
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command.spawn().expect("spawn external process");
        let pid = child.id().expect("child pid");
        let created_at = process_creation_time(pid).expect("process creation time");
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-reattach";
        let log_path = log_path_for_job(&manager.shared.storage_root, job_id);
        prepare_log_storage(&manager.shared.storage_root, &log_path);
        let started_at = now_millis();
        {
            let mut state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.snapshot = Some(GameLaunchSnapshot {
                job_id: job_id.to_string(),
                instance_id: "instance".to_string(),
                instance_name: "Reattach".to_string(),
                version_id: "1.21.1".to_string(),
                status: "running".to_string(),
                message: "Minecraft 运行中".to_string(),
                progress: 100.0,
                pid: Some(pid),
                started_at: Some(started_at),
                ended_at: None,
                duration_ms: None,
                exit_code: None,
                error: None,
                diagnosis: None,
                session_log_path: Some(log_path.display().to_string()),
                updated_at: started_at,
            });
            state.process_identity = Some(ProcessIdentity { pid, created_at });
            state.game_directory = Some(temp.path.clone());
            state.next_sequence = 0;
        }
        append_log(
            &manager.shared,
            None,
            job_id,
            "stdout",
            "before restart",
            &[],
        );
        {
            let state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            persist_state_record(&manager.shared, &state).expect("persist live session");
        }
        drop(manager);

        let recovered = GameManager::new(temp.path.clone());
        assert_eq!(
            recovered.snapshot().expect("restored running").status,
            "running"
        );
        recovered.start_recovery_monitor_without_events();
        assert!(recovered.stop().expect("request recovered stop"));
        let deadline = Instant::now() + Duration::from_secs(10);
        let terminal = loop {
            let snapshot = recovered.snapshot().expect("recovered snapshot");
            if !is_active_status(&snapshot.status) {
                break snapshot;
            }
            assert!(Instant::now() < deadline, "恢复进程停止超时");
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        assert_eq!(terminal.status, "stopped");
        assert_eq!(
            terminal
                .diagnosis
                .as_ref()
                .map(|diagnosis| diagnosis.code.as_str()),
            Some("user_stopped")
        );
        assert!(recovered
            .recent_logs()
            .iter()
            .any(|entry| { entry.line.contains("Minecraft 进程已由用户停止") }));
    }

    #[test]
    fn recovery_monitor_starts_without_caller_tokio_runtime() {
        let temp = TempRoot::new("recover-outside-runtime");
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-outside-runtime";
        let argfile = prepare_active_recovery_session(&manager, job_id, 424_242, 99);
        let probe_count = Arc::new(AtomicUsize::new(0));
        let confirmed = Arc::new(AtomicBool::new(false));
        let probe_counter = probe_count.clone();
        let confirmed_probe = confirmed.clone();
        let shared = manager.shared.clone();
        let start = std::thread::spawn(move || {
            start_recovery_monitor_with_probe(
                shared,
                None,
                move |_| {
                    probe_counter.fetch_add(1, Ordering::Relaxed);
                    if confirmed_probe.load(Ordering::Relaxed) {
                        ProcessProbe::Exited(Some(ProcessExit {
                            code: Some(0),
                            success: true,
                        }))
                    } else {
                        ProcessProbe::Unknown("等待进程".to_string())
                    }
                },
                |_| TerminateOutcome::AlreadyExitedOrReused,
            );
        });
        start
            .join()
            .expect("恢复监控应可在没有调用方 Tokio 运行时的上下文中启动");

        wait_until_blocking(
            || probe_count.load(Ordering::Relaxed) >= 1,
            "恢复监控未在无 Tokio 调用上下文中启动",
        );
        confirmed.store(true, Ordering::Relaxed);
        wait_until_blocking(
            || {
                manager
                    .snapshot()
                    .is_some_and(|snapshot| !is_active_status(&snapshot.status))
                    && manager
                        .shared
                        .state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .process_identity
                        .is_none()
            },
            "恢复监控未在确认退出后收尾",
        );
        let terminal = manager.snapshot().expect("terminal snapshot");
        assert_eq!(terminal.status, "normal_exit");
        assert_eq!(terminal.exit_code, Some(0));
        assert!(!argfile.exists());
    }

    #[test]
    fn restore_loads_logs_from_equivalent_managed_path_spelling() {
        let temp = TempRoot::new("restore-log-alias");
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-log-alias";
        prepare_active_recovery_session(&manager, job_id, 424_242, 99);
        append_log(&manager.shared, None, job_id, "stdout", "first", &[]);
        append_log(&manager.shared, None, job_id, "stdout", "second", &[]);
        let logs_dir = manager.shared.storage_root.join(LOGS_DIRECTORY);
        let log_path = logs_dir.join(format!("{job_id}.jsonl"));
        let alias_dir = manager.shared.storage_root.join("alias");
        fs::create_dir_all(&alias_dir).unwrap();
        let recorded_alias = alias_dir
            .join("..")
            .join(LOGS_DIRECTORY)
            .join(format!("{job_id}.jsonl"));
        assert!(!recorded_alias.starts_with(&logs_dir));
        let record = {
            let mut state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let snapshot = state.snapshot.as_mut().expect("active snapshot");
            snapshot.session_log_path = Some(recorded_alias.display().to_string());
            snapshot.status = "stopped".to_string();
            snapshot.ended_at = Some(now_millis());
            state.process_identity = None;
            persisted_session_from_state(&state).expect("persisted session")
        };
        persist_session_record(&manager.shared, &record).unwrap();
        drop(manager);

        let restored = GameManager::new(temp.path.clone());
        let logs = restored.recent_logs();
        assert_eq!(logs.len(), 2);
        assert_eq!(logs[0].line, "first");
        assert_eq!(logs[1].line, "second");
        let appended = append_log(&restored.shared, None, job_id, "launcher", "third", &[]);
        assert_eq!(appended.sequence, 2);
        let persisted = fs::read_to_string(&log_path).unwrap();
        let entries = persisted
            .lines()
            .map(|line| serde_json::from_str::<GameLogEntry>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries.last().unwrap().sequence, 2);
    }

    fn prepare_active_recovery_session(
        manager: &GameManager,
        job_id: &str,
        pid: u32,
        created_at: u64,
    ) -> PathBuf {
        let game_directory = manager.shared.storage_root.join("game-dir");
        fs::create_dir_all(&game_directory).unwrap();
        let log_path = log_path_for_job(&manager.shared.storage_root, job_id);
        prepare_log_storage(&manager.shared.storage_root, &log_path);
        let started_at = now_millis();
        let argfile = argfile_path_for_job(&manager.shared.shared_root, job_id);
        fs::create_dir_all(argfile.parent().unwrap()).unwrap();
        fs::write(&argfile, b"-Xmx2G").unwrap();
        let mut state = manager
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.snapshot = Some(GameLaunchSnapshot {
            job_id: job_id.to_string(),
            instance_id: "instance".to_string(),
            instance_name: "Recovery".to_string(),
            version_id: "1.21.1".to_string(),
            status: "running".to_string(),
            message: "Minecraft 运行中".to_string(),
            progress: 100.0,
            pid: Some(pid),
            started_at: Some(started_at),
            ended_at: None,
            duration_ms: None,
            exit_code: None,
            error: None,
            diagnosis: None,
            session_log_path: Some(log_path.display().to_string()),
            updated_at: started_at,
        });
        state.process_identity = Some(ProcessIdentity { pid, created_at });
        state.game_directory = Some(game_directory);
        state.next_sequence = 0;
        persist_state_record(&manager.shared, &state).expect("persist active recovery session");
        argfile
    }

    async fn wait_until(mut condition: impl FnMut() -> bool, label: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "{label}");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    fn wait_until_blocking(mut condition: impl FnMut() -> bool, label: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "{label}");
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    #[test]
    fn restore_releases_missing_or_corrupt_process_identity_without_probing() {
        for (label, status, identity) in [
            ("missing-running", "running", None),
            ("missing-stopping", "stopping", None),
            (
                "zero-pid",
                "running",
                Some(ProcessIdentity {
                    pid: 0,
                    created_at: 99,
                }),
            ),
            (
                "zero-creation-time",
                "running",
                Some(ProcessIdentity {
                    pid: 424_242,
                    created_at: 0,
                }),
            ),
            (
                "pid-mismatch",
                "running",
                Some(ProcessIdentity {
                    pid: 424_243,
                    created_at: 99,
                }),
            ),
        ] {
            let temp = TempRoot::new(&format!("invalid-identity-{label}"));
            let manager = GameManager::new(temp.path.clone());
            let job_id = format!("game-invalid-{label}");
            let argfile = prepare_active_recovery_session(&manager, &job_id, 424_242, 99);
            {
                let mut state = manager
                    .shared
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state
                    .snapshot
                    .as_mut()
                    .expect("active recovery snapshot")
                    .status = status.to_string();
                state.process_identity = identity;
                persist_state_record(&manager.shared, &state).expect("persist invalid identity");
            }

            restore_persisted_session_with_probe(&manager.shared, |_| -> ProcessProbe {
                panic!("missing or corrupt identity must not be probed or terminated")
            });

            let snapshot = manager.snapshot().expect("settled snapshot");
            assert_eq!(snapshot.status, "abnormal_exit", "{label}");
            assert!(snapshot.ended_at.is_some(), "{label}");
            assert!(snapshot
                .error
                .as_deref()
                .is_some_and(|error| error.contains("未尝试结束")));
            assert_eq!(
                snapshot
                    .diagnosis
                    .as_ref()
                    .map(|diagnosis| diagnosis.code.as_str()),
                Some("process_identity_invalid"),
                "{label}"
            );
            assert!(!argfile.exists(), "{label} should remove stale argfile");
            assert!(
                !manager.has_active_process(),
                "{label} should release the instance"
            );
            assert!(manager
                .reserve_instance_operation("instance", "删除实例")
                .is_ok());
            assert!(manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .process_identity
                .is_none());
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn spawned_process_stays_suspended_until_session_is_persisted() {
        let temp = TempRoot::new("persist-then-resume");
        let marker = temp.path.join("resumed.marker");
        let marker_literal = marker.display().to_string().replace('\'', "''");
        let script = format!("[System.IO.File]::WriteAllText('{marker_literal}', 'resumed')");
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let shared = Arc::new(GameShared {
            shared_root: temp.path.clone(),
            storage_root: temp.path.join("game"),
            state: Mutex::new(GameState {
                snapshot: None,
                logs: VecDeque::new(),
                next_sequence: 0,
                stop_sender: None,
                process_identity: None,
                game_directory: None,
                operations: Vec::new(),
            }),
        });
        let mut persisted_before_resume = false;
        let running = spawn_tracked_process_with_persistence(
            shared.clone(),
            None,
            "job-persist-resume".to_string(),
            "instance".to_string(),
            "Instance".to_string(),
            "1.21.1".to_string(),
            command,
            Arc::new(Vec::new()),
            None,
            temp.path.clone(),
            |shared, record| {
                assert!(!marker.exists(), "子进程在会话落盘前已经恢复执行");
                persist_session_record(shared, record)?;
                persisted_before_resume = true;
                Ok(())
            },
        )
        .await
        .expect("persist session and resume process");

        assert!(persisted_before_resume);
        assert_eq!(running.status, "running");
        wait_until(|| marker.is_file(), "恢复后的子进程没有执行").await;
        wait_until(
            || {
                shared
                    .state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| !is_active_status(&snapshot.status))
            },
            "恢复后的子进程没有正常结束",
        )
        .await;
        let snapshot = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .snapshot
            .clone()
            .expect("terminal snapshot");
        assert_eq!(snapshot.status, "normal_exit");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn session_persistence_failure_terminates_suspended_child_and_releases_state() {
        let temp = TempRoot::new("persist-failure-cleanup");
        let marker = temp.path.join("should-not-run.marker");
        let argfile = temp.path.join("launch.args");
        fs::write(&argfile, b"-Xmx2G").unwrap();
        let marker_literal = marker.display().to_string().replace('\'', "''");
        let script = format!("[System.IO.File]::WriteAllText('{marker_literal}', 'unexpected')");
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let shared = Arc::new(GameShared {
            shared_root: temp.path.clone(),
            storage_root: temp.path.join("game"),
            state: Mutex::new(GameState {
                snapshot: None,
                logs: VecDeque::new(),
                next_sequence: 0,
                stop_sender: None,
                process_identity: None,
                game_directory: None,
                operations: Vec::new(),
            }),
        });
        let mut observed_identity = None;
        let error = spawn_tracked_process_with_persistence(
            shared.clone(),
            None,
            "job-persist-failure".to_string(),
            "instance".to_string(),
            "Instance".to_string(),
            "1.21.1".to_string(),
            command,
            Arc::new(Vec::new()),
            Some(argfile.clone()),
            temp.path.clone(),
            |_shared, record| {
                assert!(!marker.exists(), "子进程在故障注入前已经恢复执行");
                observed_identity = record.process_identity.clone();
                Err("注入的会话保存失败".to_string())
            },
        )
        .await
        .expect_err("injected persistence failure must fail the launch");

        assert!(error.contains("保存游戏会话失败"));
        assert!(error.contains("注入的会话保存失败"));
        assert!(!marker.exists(), "保存失败后挂起子进程不应被恢复");
        assert!(!argfile.exists(), "保存失败后应删除 Java argfile");
        let identity = observed_identity.expect("spawned process identity");
        assert!(
            matches!(probe_attached_process(&identity), ProcessProbe::Exited(_)),
            "保存失败后子进程必须已经终止并被回收"
        );
        let state = shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(state.snapshot.is_none());
        assert!(state.stop_sender.is_none());
        assert!(state.process_identity.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn recovery_probe_excludes_terminate_and_classifies_access_errors() {
        assert_eq!(
            RECOVERY_PROCESS_ACCESS,
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE
        );
        assert_eq!(RECOVERY_PROCESS_ACCESS & PROCESS_TERMINATE, 0);
        assert_eq!(
            classify_process_open_error(ERROR_ACCESS_DENIED),
            ProcessOpenError::AccessDenied
        );
        assert_eq!(
            classify_process_open_error(ERROR_INVALID_PARAMETER),
            ProcessOpenError::Exited
        );
        assert_eq!(
            classify_process_open_error(321),
            ProcessOpenError::Other(321)
        );
    }

    #[test]
    fn unknown_process_probe_keeps_recovered_session_active_and_identity() {
        let temp = TempRoot::new("recover-access-denied");
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-access-denied";
        let argfile = prepare_active_recovery_session(&manager, job_id, 424_242, 99);

        restore_persisted_session_with_probe(&manager.shared, |_| {
            ProcessProbe::Unknown("ACCESS_DENIED".to_string())
        });

        let snapshot = manager.snapshot().expect("recovered snapshot");
        assert_eq!(snapshot.status, "running");
        assert!(snapshot.ended_at.is_none());
        assert!(snapshot.diagnosis.is_none());
        assert!(argfile.exists());
        assert!(manager.has_active_process());
        assert!(manager
            .ensure_instance_idle("instance", "删除实例")
            .is_err());
        {
            let state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            assert_eq!(
                state.process_identity,
                Some(ProcessIdentity {
                    pid: 424_242,
                    created_at: 99,
                })
            );
        }
        let persisted = fs::read_to_string(manager.shared.storage_root.join(SESSION_FILE)).unwrap();
        let persisted: PersistedGameSession = serde_json::from_str(&persisted).unwrap();
        assert_eq!(persisted.snapshot.status, "running");
        assert!(persisted.process_identity.is_some());
    }

    #[test]
    fn reused_pid_probe_settles_recovered_session_as_lost() {
        let temp = TempRoot::new("recover-reused");
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-reused";
        let argfile = prepare_active_recovery_session(&manager, job_id, 424_242, 99);

        restore_persisted_session_with_probe(&manager.shared, |_| ProcessProbe::Reused);

        let snapshot = manager.snapshot().expect("recovered snapshot");
        assert_eq!(snapshot.status, "abnormal_exit");
        assert_eq!(
            snapshot
                .diagnosis
                .as_ref()
                .map(|diagnosis| diagnosis.code.as_str()),
            Some("process_lost")
        );
        assert!(!argfile.exists());
        assert!(manager.ensure_instance_idle("instance", "删除实例").is_ok());
        let state = manager
            .shared
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(state.process_identity.is_none());
    }

    #[tokio::test]
    async fn recovery_monitor_retries_unknown_process_until_confirmed_exit() {
        let temp = TempRoot::new("recover-retry");
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-retrying";
        let argfile = prepare_active_recovery_session(&manager, job_id, 424_242, 99);
        let confirmed = Arc::new(AtomicBool::new(false));
        let probe_count = Arc::new(AtomicUsize::new(0));
        let terminate_count = Arc::new(AtomicUsize::new(0));
        let confirmed_probe = confirmed.clone();
        let probe_counter = probe_count.clone();
        let terminate_counter = terminate_count.clone();

        start_recovery_monitor_with_probe(
            manager.shared.clone(),
            None,
            move |_| {
                probe_counter.fetch_add(1, Ordering::Relaxed);
                if confirmed_probe.load(Ordering::Relaxed) {
                    ProcessProbe::Exited(Some(ProcessExit {
                        code: Some(0),
                        success: true,
                    }))
                } else {
                    ProcessProbe::Unknown("系统拒绝访问".to_string())
                }
            },
            move |_| {
                terminate_counter.fetch_add(1, Ordering::Relaxed);
                TerminateOutcome::Requested
            },
        );

        wait_until(
            || {
                probe_count.load(Ordering::Relaxed) >= 2
                    && manager
                        .recent_logs()
                        .iter()
                        .any(|entry| entry.line.contains("系统拒绝访问"))
            },
            "恢复监控未持续重试未知进程状态",
        )
        .await;
        let active = manager.snapshot().expect("active snapshot");
        assert_eq!(active.status, "running");
        assert!(argfile.exists());
        assert_eq!(terminate_count.load(Ordering::Relaxed), 0);
        assert!(manager
            .ensure_instance_idle("instance", "删除实例")
            .is_err());

        confirmed.store(true, Ordering::Relaxed);
        wait_until(
            || {
                manager
                    .snapshot()
                    .is_some_and(|snapshot| !is_active_status(&snapshot.status))
                    && manager
                        .shared
                        .state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .process_identity
                        .is_none()
                    && !argfile.exists()
            },
            "恢复监控未在确认退出后收尾",
        )
        .await;
        let terminal = manager.snapshot().expect("terminal snapshot");
        assert_eq!(terminal.status, "normal_exit");
        assert_eq!(terminal.exit_code, Some(0));
        assert_eq!(
            terminal
                .diagnosis
                .as_ref()
                .map(|diagnosis| diagnosis.code.as_str()),
            Some("clean_exit")
        );
    }

    #[tokio::test]
    async fn recovery_stop_keeps_stopping_when_termination_access_is_denied() {
        let temp = TempRoot::new("recover-stop-denied");
        let manager = GameManager::new(temp.path.clone());
        let job_id = "game-stop-denied";
        let argfile = prepare_active_recovery_session(&manager, job_id, 424_242, 99);
        let confirmed = Arc::new(AtomicBool::new(false));
        let probe_count = Arc::new(AtomicUsize::new(0));
        let terminate_count = Arc::new(AtomicUsize::new(0));
        let confirmed_probe = confirmed.clone();
        let probe_counter = probe_count.clone();
        let terminate_counter = terminate_count.clone();

        start_recovery_monitor_with_probe(
            manager.shared.clone(),
            None,
            move |_| {
                probe_counter.fetch_add(1, Ordering::Relaxed);
                if confirmed_probe.load(Ordering::Relaxed) {
                    ProcessProbe::Exited(None)
                } else {
                    ProcessProbe::Unknown("系统拒绝访问".to_string())
                }
            },
            move |_| {
                terminate_counter.fetch_add(1, Ordering::Relaxed);
                TerminateOutcome::PermissionDenied
            },
        );

        wait_until(
            || {
                manager
                    .recent_logs()
                    .iter()
                    .any(|entry| entry.line.contains("系统拒绝访问"))
            },
            "恢复监控未报告未知进程状态",
        )
        .await;
        assert!(manager.stop().expect("request stop"));
        wait_until(
            || {
                terminate_count.load(Ordering::Relaxed) >= 1
                    && manager.snapshot().is_some_and(|snapshot| {
                        snapshot.status == "stopping"
                            && snapshot.message.contains("权限不足")
                            && snapshot.message.contains("任务管理器")
                    })
            },
            "停止权限失败未显示可操作提示",
        )
        .await;
        let probes_before_wait = probe_count.load(Ordering::Relaxed);
        wait_until(
            || probe_count.load(Ordering::Relaxed) > probes_before_wait,
            "未知状态在停止期间未继续重试",
        )
        .await;
        let stopping = manager.snapshot().expect("stopping snapshot");
        assert_eq!(stopping.status, "stopping");
        assert!(stopping.message.contains("权限不足"));
        assert!(argfile.exists());
        {
            let state = manager
                .shared
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            assert!(state.process_identity.is_some());
        }

        confirmed.store(true, Ordering::Relaxed);
        wait_until(
            || {
                manager
                    .snapshot()
                    .is_some_and(|snapshot| !is_active_status(&snapshot.status))
                    && manager
                        .shared
                        .state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .process_identity
                        .is_none()
                    && !argfile.exists()
            },
            "停止请求未在确认退出后收尾",
        )
        .await;
        let terminal = manager.snapshot().expect("terminal snapshot");
        assert_eq!(terminal.status, "stopped");
        assert_eq!(
            terminal
                .diagnosis
                .as_ref()
                .map(|diagnosis| diagnosis.code.as_str()),
            Some("user_stopped")
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn recovered_stop_rejects_reused_pid_and_terminates_verified_process() {
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command.creation_flags(CREATE_NO_WINDOW);
        let mut child = command.spawn().expect("spawn external process");
        let pid = child.id().expect("child pid");
        let created_at = process_creation_time(pid).expect("process creation time");
        let identity = ProcessIdentity { pid, created_at };
        let reused_identity = ProcessIdentity {
            pid,
            created_at: created_at.wrapping_add(1),
        };

        assert!(matches!(
            probe_attached_process(&identity),
            ProcessProbe::Running(_)
        ));
        assert!(matches!(
            probe_attached_process(&reused_identity),
            ProcessProbe::Reused
        ));
        assert_eq!(
            terminate_recovered_process(&reused_identity),
            TerminateOutcome::AlreadyExitedOrReused
        );
        assert!(child.try_wait().expect("query external process").is_none());
        assert_eq!(
            terminate_recovered_process(&identity),
            TerminateOutcome::Requested
        );
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait())
            .await
            .expect("terminated process wait timed out");
    }
}
