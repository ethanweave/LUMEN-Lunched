use futures_util::StreamExt;
use reqwest::{Client, StatusCode};
use sha1::{Digest, Sha1};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

pub const DOWNLOAD_ATTEMPTS: u32 = 3;
const STREAM_BATCH: usize = 64 * 1024;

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

pub fn sha1_file_async(path: PathBuf) -> impl std::future::Future<Output = Result<String, String>> {
    async move {
        tokio::task::spawn_blocking(move || sha1_file(&path))
            .await
            .map_err(join_error)?
    }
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

pub fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    ensure_parent(path)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("lumen-file");
    let temp_path = path.with_file_name(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        now_millis()
    ));
    if let Err(error) = fs::write(&temp_path, bytes) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("写入 {} 失败：{error}", path.display()));
    }
    if path.exists() {
        if let Err(error) = fs::remove_file(path) {
            let _ = fs::remove_file(&temp_path);
            return Err(format!("替换 {} 失败：{error}", path.display()));
        }
    }
    if let Err(error) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("保存 {} 失败：{error}", path.display()));
    }
    Ok(())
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
        .connect_timeout(Duration::from_secs(25))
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
    let mut last_error = String::new();

    for attempt in 0..DOWNLOAD_ATTEMPTS {
        if cancelled.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
        let response = match client.get(url).send().await {
            Ok(response) => response,
            Err(error) => {
                last_error = format!("请求 {url} 失败：{error}");
                if attempt + 1 < DOWNLOAD_ATTEMPTS {
                    wait_with_control(retry_delay(attempt), cancelled, None).await?;
                }
                continue;
            }
        };
        if !response.status().is_success() {
            last_error = format!("请求 {url} 返回 HTTP {}", response.status());
            if attempt + 1 < DOWNLOAD_ATTEMPTS {
                wait_with_control(retry_delay(attempt), cancelled, None).await?;
            }
            continue;
        }

        let mut stream = response.bytes_stream();
        let mut bytes = Vec::new();
        let mut read_error = None;
        while let Some(chunk) = stream.next().await {
            if cancelled.load(Ordering::Relaxed) {
                return Err(DownloadError::Cancelled);
            }
            match chunk {
                Ok(chunk) => bytes.extend_from_slice(&chunk),
                Err(error) => {
                    read_error = Some(format!("读取 {url} 响应失败：{error}"));
                    break;
                }
            }
        }
        if let Some(error) = read_error {
            last_error = error;
            if attempt + 1 < DOWNLOAD_ATTEMPTS {
                wait_with_control(retry_delay(attempt), cancelled, None).await?;
            }
            continue;
        }

        if let Some(expected) = expected.as_deref() {
            let actual = sha1_bytes(&bytes);
            if actual != expected {
                last_error = format!("SHA-1 不匹配：{url}（期望 {expected}，实际 {actual}）");
                if attempt + 1 < DOWNLOAD_ATTEMPTS {
                    wait_with_control(retry_delay(attempt), cancelled, None).await?;
                }
                continue;
            }
        }
        return Ok(bytes);
    }
    Err(DownloadError::Failed(last_error))
}

async fn download_once(
    client: &Client,
    task: &FileTask,
    part_path: &Path,
    control: &DownloadControl,
) -> Result<u64, DownloadError> {
    let response = client
        .get(&task.url)
        .send()
        .await
        .map_err(|error| DownloadError::Failed(format!("请求 {} 失败：{error}", task.label)))?;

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

    ensure_parent(part_path).map_err(DownloadError::Failed)?;
    let mut file = tokio::fs::File::create(part_path)
        .await
        .map_err(|error| DownloadError::Failed(format!("创建临时文件失败：{error}")))?;
    let mut stream = response.bytes_stream();
    let mut hasher = Sha1::new();
    let mut total = 0_u64;
    let mut pending = Vec::with_capacity(STREAM_BATCH);

    while let Some(chunk) = stream.next().await {
        if let Some(stop_error) = control.failure_kind() {
            drop(file);
            let _ = tokio::fs::remove_file(part_path).await;
            return Err(stop_error);
        }
        let chunk = match chunk {
            Ok(chunk) => chunk,
            Err(error) => {
                drop(file);
                let _ = tokio::fs::remove_file(part_path).await;
                return Err(DownloadError::Failed(format!(
                    "读取 {} 下载流失败：{error}",
                    task.label
                )));
            }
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
    file.flush().await.map_err(|error| {
        DownloadError::Failed(format!("刷新 {} 临时文件失败：{error}", task.label))
    })?;
    file.sync_all().await.map_err(|error| {
        DownloadError::Failed(format!("同步 {} 临时文件失败：{error}", task.label))
    })?;
    drop(file);

    let actual = format!("{:x}", hasher.finalize());
    if actual != task.sha1 {
        let _ = tokio::fs::remove_file(part_path).await;
        return Err(DownloadError::Failed(format!(
            "{} 的 SHA-1 校验失败（期望 {}，实际 {}）",
            task.label, task.sha1, actual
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
    let expected = normalize_sha1(&task.sha1).map_err(DownloadError::Failed)?;
    if task.destination.is_file() {
        let destination = task.destination.clone();
        let actual = sha1_file_async(destination)
            .await
            .map_err(DownloadError::Failed)?;
        if actual == expected {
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
    let file_name = task
        .destination
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("download");
    let part_path = parent.join(format!(
        ".{file_name}.{}.{}.part",
        std::process::id(),
        now_millis()
    ));

    let mut last_error = String::new();
    for attempt in 0..DOWNLOAD_ATTEMPTS {
        if let Some(stop_error) = control.failure_kind() {
            return Err(stop_error);
        }
        match download_once(client, task, &part_path, control).await {
            Ok(actual_bytes) => {
                if task.destination.exists() {
                    if let Err(error) = tokio::fs::remove_file(&task.destination).await {
                        let _ = tokio::fs::remove_file(&part_path).await;
                        return Err(DownloadError::Failed(format!(
                            "替换 {} 失败：{error}",
                            task.destination.display()
                        )));
                    }
                }
                if let Err(error) = tokio::fs::rename(&part_path, &task.destination).await {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    return Err(DownloadError::Failed(format!(
                        "保存 {} 失败：{error}",
                        task.destination.display()
                    )));
                }
                return Ok(TaskOutcome::Downloaded {
                    bytes: if task.size > 0 {
                        task.size
                    } else {
                        actual_bytes
                    },
                });
            }
            Err(DownloadError::Cancelled) => return Err(DownloadError::Cancelled),
            Err(DownloadError::Stopped) => return Err(DownloadError::Stopped),
            Err(DownloadError::Failed(error)) => {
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
    Err(DownloadError::Failed(last_error))
}

pub fn extract_archive(
    archive_path: &Path,
    target_dir: &Path,
    excludes: &[String],
    clear_target: bool,
) -> Result<usize, String> {
    if clear_target && target_dir.exists() {
        fs::remove_dir_all(target_dir)
            .map_err(|error| format!("清理目录 {} 失败：{error}", target_dir.display()))?;
    }
    fs::create_dir_all(target_dir)
        .map_err(|error| format!("创建目录 {} 失败：{error}", target_dir.display()))?;
    let file = File::open(archive_path)
        .map_err(|error| format!("打开 {} 失败：{error}", archive_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| format!("解析原生库压缩包 {} 失败：{error}", archive_path.display()))?;
    let mut extracted = 0_usize;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取压缩包条目失败：{error}"))?;
        let raw_name = entry.name().replace('\\', "/");
        if raw_name.ends_with('/') {
            continue;
        }
        if excludes
            .iter()
            .any(|prefix| !prefix.is_empty() && raw_name.starts_with(prefix))
        {
            continue;
        }
        let relative = safe_relative_path(&raw_name)?;
        let destination = target_dir.join(relative);
        ensure_parent(&destination)?;
        let mut output = File::create(&destination)
            .map_err(|error| format!("创建原生库文件 {} 失败：{error}", destination.display()))?;
        io::copy(&mut entry, &mut output)
            .map_err(|error| format!("解压 {} 失败：{error}", destination.display()))?;
        output
            .flush()
            .map_err(|error| format!("写入 {} 失败：{error}", destination.display()))?;
        extracted += 1;
    }
    Ok(extracted)
}

pub async fn copy_file_atomic(source: PathBuf, destination: PathBuf) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        ensure_parent(&destination)?;
        let file_name = destination
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("copy");
        let temp = destination.with_file_name(format!(
            ".{file_name}.{}.{}.tmp",
            std::process::id(),
            now_millis()
        ));
        if let Err(error) = fs::copy(&source, &temp) {
            let _ = fs::remove_file(&temp);
            return Err(format!(
                "复制 {} 到 {} 失败：{error}",
                source.display(),
                destination.display()
            ));
        }
        if destination.exists() {
            if let Err(error) = fs::remove_file(&destination) {
                let _ = fs::remove_file(&temp);
                return Err(format!("替换 {} 失败：{error}", destination.display()));
            }
        }
        if let Err(error) = fs::rename(&temp, &destination) {
            let _ = fs::remove_file(&temp);
            return Err(format!("保存 {} 失败：{error}", destination.display()));
        }
        Ok(())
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
}
