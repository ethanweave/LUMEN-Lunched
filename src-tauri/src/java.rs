use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use zip::ZipArchive;

const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const DOWNLOAD_ATTEMPTS: usize = 3;
const MAX_RUNTIME_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 50_000;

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

#[derive(Clone)]
pub struct JavaManager {
    managed_root: PathBuf,
    client: Client,
    operation_lock: Arc<tokio::sync::Mutex<()>>,
}

impl JavaManager {
    pub fn new(app_data_root: PathBuf) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .timeout(Duration::from_secs(600))
            .redirect(reqwest::redirect::Policy::limited(10))
            .user_agent(format!("LUMEN-Launcher/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            managed_root: app_data_root.join("shared").join("java"),
            client,
            operation_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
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

    pub fn inspect_executable(path: &Path) -> Result<ManagedJava, String> {
        let executable = resolve_java_executable(path)?;
        inspect_resolved_executable(&executable, false, "custom")
    }

    pub fn detect_matching(major_version: u32) -> Result<Option<ManagedJava>, String> {
        if major_version == 0 {
            return Err("Java 主版本要求无效".to_string());
        }
        for candidate in managed_executables_for_roots(&default_managed_roots()) {
            if let Ok(runtime) = inspect_resolved_executable(&candidate, true, "managed") {
                if runtime.major_version == major_version {
                    return Ok(Some(runtime));
                }
            }
        }
        for candidate in system_java_candidates() {
            if let Ok(mut runtime) = inspect_resolved_executable(&candidate, false, "system") {
                if runtime.major_version == major_version {
                    runtime.source = "system".to_string();
                    return Ok(Some(runtime));
                }
            }
        }
        Ok(None)
    }

    pub fn list_runtimes(&self) -> Vec<ManagedJava> {
        let mut result = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for candidate in managed_executables_for_roots(&[self.managed_root.clone()]) {
            if let Ok(runtime) = inspect_resolved_executable(&candidate, true, "managed") {
                if seen.insert(normalized_path_key(&runtime.executable)) {
                    result.push(runtime);
                }
            }
        }
        for candidate in system_java_candidates() {
            if let Ok(runtime) = inspect_resolved_executable(&candidate, false, "system") {
                if seen.insert(normalized_path_key(&runtime.executable)) {
                    result.push(runtime);
                }
            }
        }
        result.sort_by(|left, right| {
            right
                .major_version
                .cmp(&left.major_version)
                .then_with(|| left.executable.cmp(&right.executable))
        });
        result
    }

    pub async fn ensure_runtime(
        &self,
        version_json: &Value,
        version_id: &str,
        custom_path: &str,
        progress: JavaProgressCallback,
    ) -> Result<ManagedJava, String> {
        let _operation = self.operation_lock.lock().await;
        let required = Self::required_major(version_json, version_id);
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
            if runtime.major_version < required {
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

        if let Some(runtime) = self.find_matching_managed(required) {
            progress(JavaProgress {
                major_version: required,
                stage: "ready".to_string(),
                message: format!("已复用独立 Java {} 运行时", runtime.version),
                downloaded_bytes: 0,
                total_bytes: 0,
            });
            return Ok(runtime);
        }
        if let Ok(Some(runtime)) = Self::detect_matching(required) {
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

        self.install_managed_runtime(required, progress).await
    }

    fn find_matching_managed(&self, major_version: u32) -> Option<ManagedJava> {
        for candidate in managed_executables_for_roots(&[self.managed_root.clone()]) {
            if let Ok(runtime) = inspect_resolved_executable(&candidate, true, "managed") {
                if runtime.major_version == major_version {
                    return Some(runtime);
                }
            }
        }
        None
    }

    async fn install_managed_runtime(
        &self,
        major_version: u32,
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
        let package = self.fetch_adoptium_package(major_version).await?;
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
            )
            .await;
        let _ = fs::remove_dir_all(&staging);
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
    ) -> Result<ManagedJava, String> {
        self.download_package_with_retries(
            major_version,
            package,
            checksum,
            archive_path,
            progress,
        )
        .await?;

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
        tokio::task::spawn_blocking(move || {
            extract_zip_safely(&archive_for_extract, &extracted_for_task)
        })
        .await
        .map_err(|error| format!("Java Runtime 解压任务失败：{error}"))??;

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

        if target.exists() {
            remove_managed_directory(&self.managed_root, target)?;
        }
        fs::rename(&canonical_runtime_root, target)
            .map_err(|error| format!("提交 Java Runtime 到管理目录失败：{error}"))?;

        let installed_executable = target.join("bin").join(java_executable_name());
        let installed = match inspect_resolved_executable(&installed_executable, true, "downloaded")
        {
            Ok(runtime) if runtime.major_version == major_version => runtime,
            Ok(runtime) => {
                let _ = remove_managed_directory(&self.managed_root, target);
                return Err(format!(
                    "安装后的 Java Runtime 主版本不匹配：需要 {major_version}，实际 {}",
                    runtime.major_version
                ));
            }
            Err(error) => {
                let _ = remove_managed_directory(&self.managed_root, target);
                return Err(format!("安装后的 Java Runtime 无法运行：{error}"));
            }
        };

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

    async fn fetch_adoptium_package(&self, major_version: u32) -> Result<AdoptiumPackage, String> {
        let url = format!(
            "https://api.adoptium.net/v3/assets/latest/{major_version}/hotspot?architecture=x64&image_type=jre&os=windows&vendor=eclipse"
        );
        let mut last_error = String::new();
        for attempt in 0..DOWNLOAD_ATTEMPTS {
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
    ) -> Result<(), String> {
        let mut last_error = String::new();
        for attempt in 0..DOWNLOAD_ATTEMPTS {
            let _ = tokio::fs::remove_file(destination).await;
            match self
                .download_package_once(major_version, package, checksum, destination, progress)
                .await
            {
                Ok(()) => return Ok(()),
                Err(error) => {
                    last_error = error;
                    let _ = tokio::fs::remove_file(destination).await;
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
    ) -> Result<(), String> {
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
    Ok(ManagedJava {
        executable: executable.to_path_buf(),
        version: info.version,
        major_version: info.major_version,
        architecture: info.architecture,
        vendor: info.vendor,
        managed,
        source: source.to_string(),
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
        other if other.is_empty() => Err("Java Runtime 架构信息为空".to_string()),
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

fn default_managed_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(app_data) = std::env::var_os("APPDATA") {
        roots.push(
            PathBuf::from(app_data)
                .join("com.lumen.launcher")
                .join("shared")
                .join("java"),
        );
    }
    roots
}

fn managed_executables_for_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in roots {
        if !root.is_dir() {
            continue;
        }
        for executable in collect_java_executables(root, 4) {
            if seen.insert(normalized_path_key(&executable)) {
                candidates.push(executable);
            }
        }
    }
    candidates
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
    let value = path.to_string_lossy();
    if cfg!(windows) {
        value.to_ascii_lowercase()
    } else {
        value.into_owned()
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

fn extract_zip_safely(archive_path: &Path, target_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(target_dir)
        .map_err(|error| format!("创建 Java Runtime 解压目录失败：{error}"))?;
    let file = File::open(archive_path)
        .map_err(|error| format!("打开 Java Runtime 压缩包失败：{error}"))?;
    let mut archive =
        ZipArchive::new(file).map_err(|error| format!("解析 Java Runtime ZIP 失败：{error}"))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err("Java Runtime 压缩包条目数量异常".to_string());
    }
    let mut total_extracted = 0_u64;

    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取 Java Runtime 压缩条目失败：{error}"))?;
        let raw_name = entry.name().to_string();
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
}
