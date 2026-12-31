use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use sha1::{Digest, Sha1};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

pub const DOWNLOAD_ATTEMPTS: u32 = 3;
const STREAM_BATCH: usize = 64 * 1024;
const REQUEST_CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
const REQUEST_IDLE_TIMEOUT: Duration = Duration::from_secs(45);
const REQUEST_TOTAL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const CONTROL_POLL_INTERVAL: Duration = Duration::from_millis(60);
const EXTRACT_BUFFER_SIZE: usize = 64 * 1024;
static NEXT_STAGED_FILE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Library,
    Asset,
    Client,
}

#[derive(Debug, Clone)]
pub struct FileTask {
    pub kind: FileKind,
    pub label: String,
    pub url: String,
    pub sha1: String,
    pub size: u64,
    pub destination: PathBuf,
}

#[derive(Debug)]
pub enum DownloadError {
    Cancelled,
    Stopped,
    TimedOut(String),
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct DownloadControl {
    pub cancelled: Arc<AtomicBool>,
    pub stopped: Arc<AtomicBool>,
}

impl DownloadControl {
    pub fn new(cancelled: Arc<AtomicBool>) -> Self {
        Self {
            cancelled,
            stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub fn failure_kind(&self) -> Option<DownloadError> {
        if self.is_cancelled() {
            Some(DownloadError::Cancelled)
        } else if self.is_stopped() {
            Some(DownloadError::Stopped)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum TaskOutcome {
    Reused { bytes: u64 },
    Downloaded { bytes: u64 },
}

impl TaskOutcome {
    pub fn bytes(self) -> u64 {
        match self {
            Self::Reused { bytes } | Self::Downloaded { bytes } => bytes,
        }
    }
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

pub fn normalize_sha1(raw: &str) -> Result<String, String> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.len() != 40 || !normalized.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(format!("无效的 SHA-1 校验值：{raw}"));
    }
    Ok(normalized)
}

pub fn sha1_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

pub fn sha1_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("读取文件 {} 失败：{error}", path.display()))?;
    let mut hasher = Sha1::new();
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

pub async fn sha1_file_async(path: PathBuf) -> Result<String, String> {
    tokio::task::spawn_blocking(move || sha1_file(&path))
        .await
        .map_err(join_error)?
}

pub fn file_matches(path: &Path, expected_sha1: &str) -> bool {
    path.is_file()
        && sha1_file(path)
            .map(|actual| actual.eq_ignore_ascii_case(expected_sha1))
            .unwrap_or(false)
}

pub fn validate_segment(raw: &str, label: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err(format!("{label} 无效"));
    }
    if trimmed == "." || trimmed == ".." {
        return Err(format!("{label} 不允许使用相对路径标记"));
    }
    if !trimmed
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(format!("{label} 包含不安全的字符：{raw}"));
    }
    Ok(trimmed.to_string())
}

pub fn validate_version_id(raw: &str) -> Result<String, String> {
    if raw.trim().is_empty() || raw.chars().count() > 128 {
        return Err("Minecraft 版本 ID 为空或过长".to_string());
    }
    if raw == "." || raw == ".." {
        return Err("Minecraft 版本 ID 无效".to_string());
    }
    if raw.chars().any(|character| {
        character.is_control()
            || matches!(
                character,
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'
            )
    }) {
        return Err(format!("Minecraft 版本 ID 包含不安全字符：{raw}"));
    }
    Ok(raw.to_string())
}

pub fn storage_segment(raw: &str) -> String {
    if validate_segment(raw, "ID").is_ok() && raw == raw.trim() {
        return raw.to_string();
    }
    let sanitized: String = raw
        .trim()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let sanitized = sanitized.trim_matches(['.', '_']).to_string();
    let prefix = if sanitized.is_empty() {
        "version".to_string()
    } else {
        sanitized
    };
    let digest = sha1_bytes(raw.as_bytes());
    format!("{prefix}-{}", &digest[..10])
}

pub fn safe_relative_path(raw: &str) -> Result<PathBuf, String> {
    let normalized = raw.trim().replace('\\', "/");
    if normalized.is_empty() || normalized.len() > 1024 {
        return Err("路径为空或过长".to_string());
    }
    if normalized.starts_with('/') || normalized.starts_with("//") {
        return Err(format!("拒绝绝对路径：{raw}"));
    }
    let mut path = PathBuf::new();
    for component in normalized.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(format!("拒绝不安全路径：{raw}"));
        }
        if component.contains(':')
            || component.chars().any(|character| {
                character.is_control() || matches!(character, '<' | '>' | '"' | '|' | '?' | '*')
            })
        {
            return Err(format!("路径包含不安全字符：{raw}"));
        }
        path.push(component);
    }
    Ok(path)
}

pub fn safe_join(base: &Path, relative: &str) -> Result<PathBuf, String> {
    Ok(base.join(safe_relative_path(relative)?))
}

pub fn ensure_parent(path: &Path) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("路径没有父目录：{}", path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("创建目录 {} 失败：{error}", parent.display()))
}

fn staged_file_path(destination: &Path, extension: &str) -> PathBuf {
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("lumen-file");
    destination.with_file_name(format!(
        ".{file_name}.{}.{}.{}.{extension}",
        std::process::id(),
        now_millis(),
        NEXT_STAGED_FILE_ID.fetch_add(1, Ordering::Relaxed)
    ))
}

struct StagedDownloadGuard {
    path: PathBuf,
    armed: bool,
}

impl StagedDownloadGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StagedDownloadGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(windows)]
fn replace_file(staged: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(
            existing_file_name: *const u16,
            new_file_name: *const u16,
            flags: u32,
        ) -> i32;
    }

    let staged_wide = staged
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let destination_wide = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let result = unsafe {
        MoveFileExW(
            staged_wide.as_ptr(),
            destination_wide.as_ptr(),
            MOVEFILE_REPLACE_EXISTING,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_file(staged: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(staged, destination)
}

pub(crate) fn commit_staged_file(staged: &Path, destination: &Path) -> Result<(), String> {
    if let Err(error) = replace_file(staged, destination) {
        let _ = fs::remove_file(staged);
        return Err(format!("保存 {} 失败：{error}", destination.display()));
    }
    Ok(())
}

pub fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_parent(path)?;
    let temp_path = staged_file_path(path, "tmp");
    if let Err(error) = fs::write(&temp_path, bytes) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("写入 {} 失败：{error}", path.display()));
    }
    commit_staged_file(&temp_path, path)
}

pub fn write_atomic_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let mut bytes =
        serde_json::to_vec_pretty(value).map_err(|error| format!("序列化 JSON 失败：{error}"))?;
    bytes.push(b'\n');
    write_atomic_bytes(path, &bytes)
}

pub fn join_error(error: tokio::task::JoinError) -> String {
    format!("后台任务执行失败：{error}")
}

pub fn make_client() -> Result<Client, String> {
    Client::builder()
        .connect_timeout(REQUEST_CONNECT_TIMEOUT)
        .read_timeout(REQUEST_IDLE_TIMEOUT)
        .timeout(REQUEST_TOTAL_TIMEOUT)
        .user_agent(format!("LUMEN-Launcher/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|error| format!("初始化网络客户端失败：{error}"))
}

fn retry_delay(attempt: u32) -> Duration {
    Duration::from_millis(350_u64.saturating_mul(1_u64 << attempt.min(4)))
}

async fn wait_with_control(
    duration: Duration,
    cancelled: &AtomicBool,
    stopped: Option<&AtomicBool>,
) -> Result<(), DownloadError> {
    let deadline = tokio::time::Instant::now() + duration;
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        if stopped.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(DownloadError::Stopped);
        }
        let now = tokio::time::Instant::now();
        if now >= deadline {
            return Ok(());
        }
        tokio::time::sleep((deadline - now).min(Duration::from_millis(80))).await;
    }
}

async fn wait_for_control(cancelled: &AtomicBool, stopped: Option<&AtomicBool>) -> DownloadError {
    loop {
        if cancelled.load(Ordering::Relaxed) {
            return DownloadError::Cancelled;
        }
        if stopped.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return DownloadError::Stopped;
        }
        tokio::time::sleep(CONTROL_POLL_INTERVAL).await;
    }
}

fn request_error(context: &str, error: reqwest::Error) -> DownloadError {
    if error.is_timeout() {
        DownloadError::TimedOut(format!("{context}（请求超时）：{error}"))
    } else {
        DownloadError::Failed(format!("{context}：{error}"))
    }
}

pub async fn fetch_bytes_with_retry(
    client: &Client,
    url: &str,
    expected_sha1: Option<&str>,
    cancelled: &AtomicBool,
) -> Result<Vec<u8>, DownloadError> {
    let expected = match expected_sha1 {
        Some(value) => Some(normalize_sha1(value).map_err(DownloadError::Failed)?),
        None => None,
    };
    let mut last_error = None;

    for attempt in 0..DOWNLOAD_ATTEMPTS {
        if cancelled.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        let response = match tokio::select! {
            result = client.get(url).send() => result,
            control = wait_for_control(cancelled, None) => return Err(control),
        } {
            Ok(response) => response,
            Err(error) => {
                last_error = Some(request_error(&format!("请求 {url} 失败"), error));
                if attempt + 1 < DOWNLOAD_ATTEMPTS {
                    wait_with_control(retry_delay(attempt), cancelled, None).await?;
                }
                continue;
            }
        };
        if !response.status().is_success() {
            last_error = Some(DownloadError::Failed(format!(
                "请求 {url} 返回 HTTP {}",
                response.status()
            )));
            if attempt + 1 < DOWNLOAD_ATTEMPTS {
                wait_with_control(retry_delay(attempt), cancelled, None).await?;
            }
            continue;
        }

        let mut stream = response.bytes_stream();
        let mut bytes = Vec::new();
        let mut read_error = None;
        loop {
            let chunk = tokio::select! {
                chunk = stream.next() => chunk,
                control = wait_for_control(cancelled, None) => return Err(control),
            };
            if cancelled.load(Ordering::Relaxed) {
                return Err(DownloadError::Cancelled);
            }
            match chunk {
                Some(Ok(chunk)) => bytes.extend_from_slice(&chunk),
                Some(Err(error)) => {
                    read_error = Some(request_error(&format!("读取 {url} 响应失败"), error));
                    break;
                }
                None => break,
            }
        }
        if let Some(error) = read_error {
            last_error = Some(error);
            if attempt + 1 < DOWNLOAD_ATTEMPTS {
                wait_with_control(retry_delay(attempt), cancelled, None).await?;
            }
            continue;
        }

        if let Some(expected) = expected.as_deref() {
            let actual = sha1_bytes(&bytes);
            if actual != expected {
                last_error = Some(DownloadError::Failed(format!(
                    "SHA-1 不匹配：{url}（期望 {expected}，实际 {actual}）"
                )));
                if attempt + 1 < DOWNLOAD_ATTEMPTS {
                    wait_with_control(retry_delay(attempt), cancelled, None).await?;
                }
                continue;
            }
        }
        return Ok(bytes);
    }
    Err(last_error.unwrap_or_else(|| DownloadError::Failed(format!("下载 {url} 失败"))))
}

async fn download_once(
    client: &Client,
    task: &FileTask,
    part_path: &Path,
    control: &DownloadControl,
) -> Result<u64, DownloadError> {
    let response = match tokio::select! {
        result = client.get(&task.url).send() => result,
        control = wait_for_control(&control.cancelled, Some(&control.stopped)) => {
            return Err(control);
        }
    } {
        Ok(response) => response,
        Err(error) => {
            return Err(request_error(&format!("请求 {} 失败", task.label), error));
        }
    };
    if let Some(stop_error) = control.failure_kind() {
        return Err(stop_error);
    }

    if !response.status().is_success() {
        return Err(DownloadError::Failed(format!(
            "{} 返回 HTTP {}",
            task.label,
            response.status()
        )));
    }
    if response.status() == StatusCode::NO_CONTENT {
        return Err(DownloadError::Failed(format!("{} 返回空响应", task.label)));
    }
    if task.size > 0
        && response
            .content_length()
            .is_some_and(|length| length > task.size)
    {
        return Err(DownloadError::Failed(format!(
            "{} 的响应大小超过官方元数据声明值",
            task.label
        )));
    }

    ensure_parent(part_path).map_err(DownloadError::Failed)?;
    let mut file = tokio::fs::File::create(part_path)
        .await
        .map_err(|error| DownloadError::Failed(format!("创建临时文件失败：{error}")))?;
    let mut stream = response.bytes_stream();
    let mut hasher = Sha1::new();
    let mut total = 0_u64;
    let mut pending = Vec::with_capacity(STREAM_BATCH);

    loop {
        let chunk = tokio::select! {
            chunk = stream.next() => chunk,
            control = wait_for_control(&control.cancelled, Some(&control.stopped)) => {
                drop(file);
                let _ = tokio::fs::remove_file(part_path).await;
                return Err(control);
            }
        };
        if let Some(stop_error) = control.failure_kind() {
            drop(file);
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(stop_error);
        }
        let chunk = match chunk {
            Some(Ok(chunk)) => chunk,
            Some(Err(error)) => {
                drop(file);
                let _ = tokio::fs::remove_file(part_path).await;
                return Err(request_error(
                    &format!("读取 {} 下载流失败", task.label),
                    error,
                ));
            }
            None => break,
        };
        pending.extend_from_slice(&chunk);
        if pending.len() >= STREAM_BATCH {
            hasher.update(&pending);
            file.write_all(&pending).await.map_err(|error| {
                DownloadError::Failed(format!("写入 {} 失败：{error}", task.label))
            })?;
            total += pending.len() as u64;
            pending.clear();
        }
    }
    if !pending.is_empty() {
        hasher.update(&pending);
        file.write_all(&pending)
            .await
            .map_err(|error| DownloadError::Failed(format!("写入 {} 失败：{error}", task.label)))?;
        total += pending.len() as u64;
    }
    if let Some(stop_error) = control.failure_kind() {
        drop(file);
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(stop_error);
    }
    file.flush().await.map_err(|error| {
        DownloadError::Failed(format!("刷新 {} 临时文件失败：{error}", task.label))
    })?;
    file.sync_all().await.map_err(|error| {
        DownloadError::Failed(format!("同步 {} 临时文件失败：{error}", task.label))
    })?;
    drop(file);
    if let Some(stop_error) = control.failure_kind() {
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(stop_error);
    }

    if task.size > 0 && total != task.size {
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(DownloadError::Failed(format!(
            "{} 下载大小不匹配（期望 {} 字节，实际 {} 字节）",
            task.label, task.size, total
        )));
    }
    let actual = format!("{:x}", hasher.finalize());
    let expected = normalize_sha1(&task.sha1).map_err(DownloadError::Failed)?;
    if actual != expected {
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(DownloadError::Failed(format!(
            "{} 的 SHA-1 校验失败（期望 {}，实际 {}）",
            task.label, expected, actual
        )));
    }
    Ok(total)
}

pub async fn download_task(
    client: &Client,
    task: &FileTask,
    control: &DownloadControl,
) -> Result<TaskOutcome, DownloadError> {
    if let Some(stop_error) = control.failure_kind() {
        return Err(stop_error);
    }
    if task.url.trim().is_empty() {
        return Err(DownloadError::Failed(format!(
            "{} 缺少下载地址",
            task.label
        )));
    }
    let expected = normalize_sha1(&task.sha1).map_err(DownloadError::Failed)?;
    if task.destination.is_file() {
        let destination = task.destination.clone();
        let declared_size_matches = if task.size == 0 {
            true
        } else {
            tokio::fs::metadata(&destination)
                .await
                .map(|metadata| metadata.len() == task.size)
                .unwrap_or(false)
        };
        let actual = sha1_file_async(destination)
            .await
            .map_err(DownloadError::Failed)?;
        if declared_size_matches && actual == expected {
            return Ok(TaskOutcome::Reused { bytes: task.size });
        }
    }

    let parent = task
        .destination
        .parent()
        .ok_or_else(|| DownloadError::Failed("下载目标路径缺少父目录".to_string()))?;
    tokio::fs::create_dir_all(parent)
        .await
        .map_err(|error| DownloadError::Failed(format!("创建缓存目录失败：{error}")))?;
    let part_path = staged_file_path(&task.destination, "part");
    let mut staged_guard = StagedDownloadGuard::new(part_path.clone());

    let mut last_error = DownloadError::Failed("下载未开始".to_string());
    for attempt in 0..DOWNLOAD_ATTEMPTS {
        if let Some(stop_error) = control.failure_kind() {
            return Err(stop_error);
        }
        match download_once(client, task, &part_path, control).await {
            Ok(actual_bytes) => {
                if let Some(stop_error) = control.failure_kind() {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(stop_error);
                }
                commit_staged_file(&part_path, &task.destination).map_err(DownloadError::Failed)?;
                staged_guard.disarm();
                return Ok(TaskOutcome::Downloaded {
                    bytes: if task.size > 0 {
                        task.size
                    } else {
                        actual_bytes
                    },
                });
            }
            Err(DownloadError::Cancelled) => {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(DownloadError::Cancelled);
            }
            Err(DownloadError::Stopped) => {
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(DownloadError::Stopped);
            }
            Err(error @ (DownloadError::TimedOut(_) | DownloadError::Failed(_))) => {
                last_error = error;
                let _ = tokio::fs::remove_file(&part_path).await;
                if attempt + 1 < DOWNLOAD_ATTEMPTS {
                    wait_with_control(
                        retry_delay(attempt),
                        &control.cancelled,
                        Some(&control.stopped),
                    )
                    .await?;
                }
            }
        }
    }
    Err(last_error)
}

pub fn extract_archive(
    archive_path: &Path,
    target_dir: &Path,
    excludes: &[String],
    clear_target: bool,
) -> Result<usize, String> {
    extract_archive_with_checker(archive_path, target_dir, excludes, clear_target, || false)
        .map_err(|error| match error {
            ExtractFailure::Cancelled => "解压已取消".to_string(),
            ExtractFailure::Failed(message) => message,
        })
}

pub fn extract_archive_cancellable(
    archive_path: &Path,
    target_dir: &Path,
    excludes: &[String],
    clear_target: bool,
    cancelled: Option<&AtomicBool>,
) -> Result<usize, DownloadError> {
    extract_archive_with_checker(archive_path, target_dir, excludes, clear_target, || {
        cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed))
    })
    .map_err(|error| match error {
        ExtractFailure::Cancelled => DownloadError::Cancelled,
        ExtractFailure::Failed(message) => DownloadError::Failed(message),
    })
}

enum ExtractFailure {
    Cancelled,
    Failed(String),
}

fn extract_archive_with_checker<F>(
    archive_path: &Path,
    target_dir: &Path,
    excludes: &[String],
    clear_target: bool,
    mut is_cancelled: F,
) -> Result<usize, ExtractFailure>
where
    F: FnMut() -> bool,
{
    if is_cancelled() {
        return Err(ExtractFailure::Cancelled);
    }
    if clear_target && target_dir.exists() {
        fs::remove_dir_all(target_dir).map_err(|error| {
            ExtractFailure::Failed(format!("清理目录 {} 失败：{error}", target_dir.display()))
        })?;
    }
    fs::create_dir_all(target_dir).map_err(|error| {
        ExtractFailure::Failed(format!("创建目录 {} 失败：{error}", target_dir.display()))
    })?;
    let file = File::open(archive_path).map_err(|error| {
        ExtractFailure::Failed(format!("打开 {} 失败：{error}", archive_path.display()))
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| {
        ExtractFailure::Failed(format!(
            "解析原生库压缩包 {} 失败：{error}",
            archive_path.display()
        ))
    })?;
    archive.validate_header_consistency().map_err(|error| {
        ExtractFailure::Failed(format!(
            "原生库压缩包头信息不一致 {}：{error}",
            archive_path.display()
        ))
    })?;
    let mut extracted = 0_usize;

    for index in 0..archive.len() {
        if is_cancelled() {
            return Err(ExtractFailure::Cancelled);
        }
        let mut entry = archive
            .by_index(index)
            .map_err(|error| ExtractFailure::Failed(format!("读取压缩包条目失败：{error}")))?;
        let raw_name = entry
            .name()
            .map_err(|error| ExtractFailure::Failed(format!("读取压缩包条目名称失败：{error}")))?
            .replace('\\', "/");
        if raw_name.ends_with('/') {
            continue;
        }
        if excludes
            .iter()
            .any(|prefix| !prefix.is_empty() && raw_name.starts_with(prefix))
        {
            continue;
        }
        let relative = safe_relative_path(&raw_name).map_err(ExtractFailure::Failed)?;
        let destination = target_dir.join(relative);
        ensure_parent(&destination).map_err(ExtractFailure::Failed)?;
        let mut output = File::create(&destination).map_err(|error| {
            ExtractFailure::Failed(format!(
                "创建原生库文件 {} 失败：{error}",
                destination.display()
            ))
        })?;
        let mut buffer = [0_u8; EXTRACT_BUFFER_SIZE];
        loop {
            if is_cancelled() {
                drop(output);
                let _ = fs::remove_file(&destination);
                return Err(ExtractFailure::Cancelled);
            }
            let read = entry.read(&mut buffer).map_err(|error| {
                ExtractFailure::Failed(format!("解压 {} 失败：{error}", destination.display()))
            })?;
            if read == 0 {
                break;
            }
            output.write_all(&buffer[..read]).map_err(|error| {
                ExtractFailure::Failed(format!("写入 {} 失败：{error}", destination.display()))
            })?;
        }
        output.flush().map_err(|error| {
            ExtractFailure::Failed(format!("写入 {} 失败：{error}", destination.display()))
        })?;
        extracted += 1;
    }
    Ok(extracted)
}

fn copy_file_atomic_impl(
    source: &Path,
    destination: &Path,
    cancel: Option<&AtomicBool>,
) -> Result<(), String> {
    ensure_parent(destination)?;
    let temp = staged_file_path(destination, "tmp");
    let copy_result = if let Some(cancel) = cancel {
        (|| -> Result<(), String> {
            let mut input = File::open(source)
                .map_err(|error| format!("打开 {} 失败：{error}", source.display()))?;
            let mut output = File::create(&temp)
                .map_err(|error| format!("创建 {} 失败：{error}", temp.display()))?;
            let mut buffer = vec![0_u8; 1024 * 1024];
            loop {
                if cancel.load(Ordering::SeqCst) {
                    return Err("操作已取消".to_string());
                }
                let read = input
                    .read(&mut buffer)
                    .map_err(|error| format!("读取 {} 失败：{error}", source.display()))?;
                if read == 0 {
                    break;
                }
                output
                    .write_all(&buffer[..read])
                    .map_err(|error| format!("写入 {} 失败：{error}", temp.display()))?;
            }
            output
                .flush()
                .map_err(|error| format!("刷新 {} 失败：{error}", temp.display()))?;
            Ok(())
        })()
    } else {
        fs::copy(source, &temp)
            .map(|_| ())
            .map_err(|error| error.to_string())
    };
    if let Err(error) = copy_result {
        let _ = fs::remove_file(&temp);
        return Err(format!(
            "复制 {} 到 {} 失败：{error}",
            source.display(),
            destination.display()
        ));
    }
    commit_staged_file(&temp, destination)
}

pub(crate) fn copy_file_atomic_sync(source: &Path, destination: &Path) -> Result<(), String> {
    copy_file_atomic_impl(source, destination, None)
}

pub(crate) fn copy_file_atomic_cancellable_sync(
    source: &Path,
    destination: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    copy_file_atomic_impl(source, destination, Some(cancel))
}

pub async fn copy_file_atomic(source: PathBuf, destination: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || copy_file_atomic_sync(&source, &destination))
        .await
        .map_err(join_error)?
}

pub(crate) async fn copy_file_atomic_cancellable(
    source: PathBuf,
    destination: PathBuf,
    cancel: Arc<AtomicBool>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        copy_file_atomic_cancellable_sync(&source, &destination, cancel.as_ref())
    })
    .await
    .map_err(join_error)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn sha1_helpers_match_known_vector() {
        let value = sha1_bytes(b"abc");
        assert_eq!(value, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            normalize_sha1("A9993E364706816ABA3E25717850C26C9CD0D89D").unwrap(),
            value
        );
        assert!(normalize_sha1("not-a-sha1").is_err());
    }

    #[test]
    fn safe_paths_reject_traversal_and_absolute_paths() {
        assert_eq!(
            safe_relative_path("com/example/lib/1.0/lib-1.0.jar").unwrap(),
            PathBuf::from("com")
                .join("example")
                .join("lib")
                .join("1.0")
                .join("lib-1.0.jar")
        );
        for invalid in [
            "../escape.jar",
            "a/../../escape.jar",
            "/absolute.jar",
            "C:\\absolute.jar",
            "a\\..\\escape.jar",
            "a//b.jar",
            "a/./b.jar",
            "a/b:stream.jar",
        ] {
            assert!(
                safe_relative_path(invalid).is_err(),
                "should reject {invalid}"
            );
        }
        assert!(validate_segment("1.21.4", "版本").is_ok());
        assert!(validate_segment("../escape", "版本").is_err());
        assert!(validate_segment("natives/windows", "版本").is_err());
    }

    #[test]
    fn file_hash_detects_corruption() {
        let root = std::env::temp_dir().join(format!("lumen-download-test-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("file.bin");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(sha1_file(&path).unwrap(), sha1_bytes(b"abc"));
        assert!(file_matches(&path, &sha1_bytes(b"abc")));
        fs::write(&path, b"changed").unwrap();
        assert!(!file_matches(&path, &sha1_bytes(b"abc")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn atomic_file_helpers_replace_existing_files() {
        let root = std::env::temp_dir().join(format!("lumen-atomic-test-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();

        let bytes_path = root.join("bytes.bin");
        fs::write(&bytes_path, b"old-bytes").unwrap();
        write_atomic_bytes(&bytes_path, b"new-bytes").unwrap();
        assert_eq!(fs::read(&bytes_path).unwrap(), b"new-bytes");

        let source = root.join("source.bin");
        fs::write(&source, b"copied-bytes").unwrap();
        let copy_path = root.join("copy.bin");
        fs::write(&copy_path, b"old-copy").unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime
            .block_on(copy_file_atomic(source, copy_path.clone()))
            .unwrap();
        assert_eq!(fs::read(&copy_path).unwrap(), b"copied-bytes");

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn failed_atomic_replacement_preserves_existing_target() {
        let root = std::env::temp_dir().join(format!("lumen-atomic-failure-test-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let destination = root.join("target.bin");
        fs::write(&destination, b"original-bytes").unwrap();
        let staged = root.join("replacement.tmp");
        fs::write(&staged, b"new-bytes").unwrap();
        #[cfg(windows)]
        let destination_lock = {
            use std::os::windows::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&destination)
                .unwrap()
        };
        #[cfg(not(windows))]
        fs::remove_file(&staged).unwrap();

        let error = commit_staged_file(&staged, &destination)
            .expect_err("replacement failure must preserve the destination");
        assert!(error.contains("保存"));
        assert!(!staged.exists());
        #[cfg(windows)]
        drop(destination_lock);
        assert_eq!(fs::read(&destination).unwrap(), b"original-bytes");

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn download_retries_and_reuses_verified_file() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let body = b"vanilla-payload".to_vec();
        let server_body = body.clone();
        let server = thread::spawn(move || {
            for attempt in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buffer = [0_u8; 1024];
                loop {
                    let read = stream.read(&mut buffer).unwrap_or(0);
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..read]);
                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                if attempt == 0 {
                    stream
                        .write_all(
                            b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 4\r\nConnection: close\r\n\r\nfail",
                        )
                        .unwrap();
                } else {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        server_body.len()
                    );
                    stream.write_all(header.as_bytes()).unwrap();
                    stream.write_all(&server_body).unwrap();
                }
            }
        });

        let root = std::env::temp_dir().join(format!("lumen-download-retry-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let destination = root.join("payload.bin");
        fs::write(&destination, b"stale-download").unwrap();
        let task = FileTask {
            kind: FileKind::Asset,
            label: "测试资源".to_string(),
            url: format!("http://{address}/payload.bin"),
            sha1: sha1_bytes(&body),
            size: body.len() as u64,
            destination: destination.clone(),
        };
        let control = DownloadControl::new(Arc::new(AtomicBool::new(false)));
        let client = make_client().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let outcome = runtime
            .block_on(download_task(&client, &task, &control))
            .unwrap();
        assert!(matches!(outcome, TaskOutcome::Downloaded { .. }));
        assert_eq!(fs::read(&destination).unwrap(), body);
        server.join().unwrap();

        let reused = runtime
            .block_on(download_task(&client, &task, &control))
            .unwrap();
        assert!(matches!(reused, TaskOutcome::Reused { .. }));

        let cancelled_control = DownloadControl::new(Arc::new(AtomicBool::new(true)));
        assert!(matches!(
            runtime
                .block_on(download_task(&client, &task, &cancelled_control))
                .unwrap_err(),
            DownloadError::Cancelled
        ));
        let missing_task = FileTask {
            destination: root.join("missing.bin"),
            ..task
        };
        assert!(matches!(
            runtime
                .block_on(download_task(&client, &missing_task, &cancelled_control))
                .unwrap_err(),
            DownloadError::Cancelled
        ));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn download_rejects_content_that_exceeds_declared_size() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let body = b"three".to_vec();
        let server_body = body.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            loop {
                let read = stream.read(&mut buffer).unwrap_or(0);
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                server_body.len()
            );
            stream.write_all(header.as_bytes()).unwrap();
            stream.write_all(&server_body).unwrap();
        });

        let root = std::env::temp_dir().join(format!("lumen-download-size-test-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let task = FileTask {
            kind: FileKind::Library,
            label: "大小校验测试".to_string(),
            url: format!("http://{address}/payload.bin"),
            sha1: sha1_bytes(&body),
            size: 2,
            destination: root.join("payload.bin"),
        };
        let part_path = root.join("payload.bin.part");
        let control = DownloadControl::new(Arc::new(AtomicBool::new(false)));
        let client = make_client().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = runtime
            .block_on(download_once(&client, &task, &part_path, &control))
            .unwrap_err();
        assert!(matches!(error, DownloadError::Failed(message) if message.contains("大小")));
        assert!(!part_path.exists());
        server.join().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn zip_extraction_rejects_path_traversal_and_filters_excludes() {
        let root = std::env::temp_dir().join(format!("lumen-zip-test-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let safe_archive = root.join("safe.jar");
        {
            let file = File::create(&safe_archive).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("META-INF/MANIFEST.MF", options).unwrap();
            writer.write_all(b"manifest").unwrap();
            writer.start_file("windows/x64/lwjgl.dll", options).unwrap();
            writer.write_all(b"native").unwrap();
            writer.finish().unwrap();
        }
        let target = root.join("target");
        let count =
            extract_archive(&safe_archive, &target, &["META-INF/".to_string()], true).unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            fs::read(target.join("windows/x64/lwjgl.dll")).unwrap(),
            b"native"
        );
        assert!(!target.join("META-INF/MANIFEST.MF").exists());

        let bad_archive = root.join("bad.jar");
        {
            let file = File::create(&bad_archive).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("../escape.dll", options).unwrap();
            writer.write_all(b"bad").unwrap();
            writer.finish().unwrap();
        }
        let error = extract_archive(&bad_archive, &root.join("bad-target"), &[], true).unwrap_err();
        assert!(error.contains("拒绝不安全路径"));
        assert!(!root.join("escape.dll").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn zip_extraction_rejects_conflicting_local_and_central_names() {
        let root = std::env::temp_dir().join(format!("lumen-zip-header-test-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let archive = root.join("cloaked.jar");
        {
            let file = File::create(&archive).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            writer
                .start_file("cron_worker.sh", zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(b"payload").unwrap();
            writer.finish().unwrap();
        }

        let mut bytes = fs::read(&archive).unwrap();
        let central_header = bytes
            .windows(4)
            .position(|window| window == b"PK\x01\x02")
            .unwrap();
        let central_name = central_header + 46;
        assert_eq!(
            &bytes[central_name..central_name + "cron_worker.sh".len()],
            b"cron_worker.sh"
        );
        bytes[central_name..central_name + "doc_report.pdf".len()]
            .copy_from_slice(b"doc_report.pdf");
        fs::write(&archive, bytes).unwrap();

        let target = root.join("target");
        let error = extract_archive(&archive, &target, &[], true).unwrap_err();
        assert!(
            error.contains("header inconsistency"),
            "unexpected extraction error: {error}"
        );
        assert!(!target.join("cron_worker.sh").exists());
        assert!(!target.join("doc_report.pdf").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn download_cancellation_during_body_removes_staging_and_preserves_existing_file() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            loop {
                let read = stream.read(&mut buffer).unwrap_or(0);
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 128\r\nConnection: close\r\n\r\npartial",
                )
                .unwrap();
            stream.flush().unwrap();
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });

        let root = std::env::temp_dir().join(format!("lumen-download-cancel-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let destination = root.join("payload.bin");
        fs::write(&destination, b"existing-valid-content").unwrap();
        let task = FileTask {
            kind: FileKind::Asset,
            label: "取消下载测试".to_string(),
            url: format!("http://{address}/payload.bin"),
            sha1: sha1_bytes(&[b'x'; 128]),
            size: 128,
            destination: destination.clone(),
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let control = DownloadControl::new(cancelled.clone());
        let client = make_client().unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let root_for_watcher = root.clone();
        let cancel_for_watcher = cancelled.clone();
        let cancellations = runtime.spawn(async move {
            loop {
                let staged = fs::read_dir(&root_for_watcher)
                    .ok()
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .any(|entry| entry.file_name().to_string_lossy().ends_with(".part"));
                if staged {
                    cancel_for_watcher.store(true, Ordering::SeqCst);
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });

        let error = runtime
            .block_on(download_task(&client, &task, &control))
            .expect_err("active download should be cancelled");
        assert!(matches!(error, DownloadError::Cancelled));
        let _ = release_tx.send(());
        server.join().unwrap();
        runtime.block_on(cancellations).unwrap();

        assert_eq!(fs::read(&destination).unwrap(), b"existing-valid-content");
        let leftover = fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".part"));
        assert!(!leftover, "cancelled download left a .part staging file");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn response_body_timeout_is_distinct_from_ordinary_download_failure() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0_u8; 1024];
            loop {
                let read = stream.read(&mut buffer).unwrap_or(0);
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                if request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 128\r\nConnection: close\r\n\r\nx")
                .unwrap();
            stream.flush().unwrap();
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });

        let root = std::env::temp_dir().join(format!("lumen-download-timeout-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let part_path = root.join("payload.bin.part");
        let task = FileTask {
            kind: FileKind::Asset,
            label: "超时测试".to_string(),
            url: format!("http://{address}/payload.bin"),
            sha1: sha1_bytes(&[b'x'; 128]),
            size: 128,
            destination: root.join("payload.bin"),
        };
        let control = DownloadControl::new(Arc::new(AtomicBool::new(false)));
        let client = Client::builder()
            .read_timeout(Duration::from_millis(80))
            .build()
            .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = runtime
            .block_on(download_once(&client, &task, &part_path, &control))
            .expect_err("stalled response body should time out");
        assert!(matches!(error, DownloadError::TimedOut(message) if message.contains("超时")));
        assert!(!part_path.exists());
        let _ = release_tx.send(());
        server.join().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn archive_extraction_cancellation_stops_mid_entry_and_removes_partial_file() {
        let root = std::env::temp_dir().join(format!("lumen-zip-cancel-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        let archive_path = root.join("large.jar");
        {
            let file = File::create(&archive_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("windows/x64/large.dll", options).unwrap();
            writer.write_all(&vec![b'a'; 1024 * 1024]).unwrap();
            writer.finish().unwrap();
        }
        let staging = root.join("natives-staging");
        let checks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let checks_for_extract = checks.clone();
        let error = extract_archive_with_checker(&archive_path, &staging, &[], false, move || {
            checks_for_extract.fetch_add(1, Ordering::SeqCst) + 1 >= 4
        })
        .expect_err("extraction should stop after the first copied chunk");
        assert!(matches!(error, ExtractFailure::Cancelled));
        assert!(checks.load(Ordering::SeqCst) >= 4);
        assert!(!staging.join("windows/x64/large.dll").exists());
        let _ = fs::remove_dir_all(root);
    }
}
