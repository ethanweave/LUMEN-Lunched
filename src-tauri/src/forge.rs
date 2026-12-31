use crate::instances::InstanceManager;
use crate::java::JavaManager;
use crate::modloaders::{FabricInstallResult, FabricLoaderSummary, ModLoaderState};
use crate::vanilla::download::{
    fetch_bytes_with_retry, make_client, normalize_sha1, now_millis, safe_relative_path, sha1_file,
    storage_segment, validate_version_id, write_atomic_json, DownloadError,
};
use crate::vanilla::metadata::merge_version_values;
use crate::vanilla::VanillaManager;
use reqwest::Client;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const PROMOTIONS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const INSTALLER_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const INSTALLER_STOP_GRACE: Duration = Duration::from_secs(5);
const CANCELLATION_POLL_INTERVAL: Duration = Duration::from_millis(60);

pub struct ForgeManager {
    root: PathBuf,
    client: Client,
    lock: tokio::sync::Mutex<()>,
    install_cancel: Arc<AtomicBool>,
}

impl ForgeManager {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            client: make_client().unwrap_or_else(|_| Client::new()),
            lock: tokio::sync::Mutex::new(()),
            install_cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel_install(&self) -> bool {
        self.install_cancel.store(true, Ordering::SeqCst);
        true
    }

    pub async fn list_forge_versions(
        &self,
        minecraft: &str,
    ) -> Result<Vec<FabricLoaderSummary>, String> {
        let cancel = AtomicBool::new(false);
        self.list_forge_versions_cancellable(minecraft, &cancel)
            .await
    }

    async fn list_forge_versions_cancellable(
        &self,
        minecraft: &str,
        cancel: &AtomicBool,
    ) -> Result<Vec<FabricLoaderSummary>, String> {
        let minecraft = validate_version_id(minecraft)?;
        let metadata = fetch_bytes_with_retry(
            &self.client,
            &format!("{MAVEN}/maven-metadata.xml"),
            None,
            cancel,
        )
        .await
        .map_err(|error| forge_download_error("读取 Forge 版本失败", error))?;
        let metadata =
            String::from_utf8(metadata).map_err(|_| "Forge 版本列表格式无效".to_string())?;
        let promotions = fetch_bytes_with_retry(&self.client, PROMOTIONS, None, cancel)
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if cancel.load(Ordering::SeqCst) {
            return Err("Forge 安装已取消".to_string());
        }
        let recommended = promotions
            .as_ref()
            .and_then(|value| value.get("promos"))
            .and_then(|value| value.get(format!("{minecraft}-recommended")))
            .and_then(Value::as_str);
        let prefix = format!("{minecraft}-");
        let mut versions = Vec::new();
        for entry in metadata.split("<version>").skip(1) {
            let Some(full) = entry.split("</version>").next() else {
                continue;
            };
            let Some(version) = full.strip_prefix(&prefix) else {
                continue;
            };
            if !valid_version(version) {
                continue;
            }
            versions.push(FabricLoaderSummary {
                version: version.to_string(),
                stable: recommended.map_or(!version.contains("beta"), |value| value == version),
                minecraft_version: minecraft.clone(),
            });
        }
        if versions.is_empty() {
            return Err(format!("Minecraft {minecraft} 没有可用的 Forge 版本"));
        }
        Ok(versions)
    }

    pub fn loader_state(
        &self,
        instances: &InstanceManager,
        id: &str,
    ) -> Result<ModLoaderState, String> {
        let instance = instances.resolve_instance(id)?;
        let version = instance.mod_loader_version.trim();
        let directory = Path::new(&instance.game_directory)
            .join("modloaders")
            .join("forge")
            .join(storage_segment(version));
        let installed = !version.is_empty()
            && ["launch.json", "profile.json"].iter().all(|name| {
                fs::read(directory.join(name))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                    .is_some_and(|value| value.is_object())
            });
        Ok(ModLoaderState {
            loader: "forge".into(),
            requested_version: version.into(),
            installed_version: installed.then(|| version.to_string()),
            installed,
            launch_json_path: installed
                .then(|| directory.join("launch.json").display().to_string()),
        })
    }

    pub async fn install(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        java: &JavaManager,
        id: &str,
        version: Option<&str>,
    ) -> Result<FabricInstallResult, String> {
        self.run(Some(app), instances, vanilla, java, id, version, None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn install_with_cancel(
        &self,
        app: &AppHandle,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        java: &JavaManager,
        id: &str,
        version: Option<&str>,
        cancel: Arc<AtomicBool>,
    ) -> Result<FabricInstallResult, String> {
        self.run(
            Some(app),
            instances,
            vanilla,
            java,
            id,
            version,
            Some(cancel),
        )
        .await
    }

    #[cfg(test)]
    pub(crate) async fn install_without_events(
        &self,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        java: &JavaManager,
        id: &str,
        version: Option<&str>,
    ) -> Result<FabricInstallResult, String> {
        self.run(None, instances, vanilla, java, id, version, None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn run(
        &self,
        app: Option<&AppHandle>,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        java: &JavaManager,
        id: &str,
        requested: Option<&str>,
        external_cancel: Option<Arc<AtomicBool>>,
    ) -> Result<FabricInstallResult, String> {
        let _lock = self.lock.lock().await;
        let cancel = match external_cancel {
            Some(cancel) => cancel,
            None => {
                self.install_cancel.store(false, Ordering::SeqCst);
                self.install_cancel.clone()
            }
        };
        if cancel.load(Ordering::SeqCst) {
            return Err("Forge 安装已取消".to_string());
        }
        let instance = instances.resolve_instance(id)?;
        if instance.mod_loader != "forge" {
            return Err("实例未选择 Forge".into());
        }
        let minecraft = validate_version_id(&instance.minecraft_version)?;
        let versions = self
            .list_forge_versions_cancellable(&minecraft, &cancel)
            .await?;
        let selected = requested
            .filter(|value| !value.trim().is_empty())
            .and_then(|value| versions.iter().find(|entry| entry.version == value.trim()))
            .or_else(|| {
                if requested.is_none() {
                    versions
                        .iter()
                        .find(|entry| entry.stable)
                        .or_else(|| versions.first())
                } else {
                    None
                }
            })
            .ok_or_else(|| "所选 Forge 版本不适用于当前 Minecraft".to_string())?;
        let version = selected.version.clone();
        let emit = |stage: &str, message: &str, progress: f64| {
            if let Some(app) = app {
                let _ = app.emit("forge-install-progress", json!({"instanceId":id,"minecraftVersion":minecraft,"loaderVersion":version,"stage":stage,"message":message,"progress":progress,"error":null,"updatedAt":now_millis()}));
            }
        };
        emit("vanilla", "正在准备 Minecraft 基础文件…", 5.0);
        let record = match app {
            Some(app) => vanilla.install(app, instances, id, &minecraft).await?,
            None => {
                #[cfg(test)]
                {
                    vanilla
                        .install_without_events(instances, id, &minecraft)
                        .await?
                }
                #[cfg(not(test))]
                {
                    return Err("缺少应用上下文".into());
                }
            }
        };
        let base = fs::read(&record.installed.version_json)
            .map_err(|error| format!("读取 Minecraft 配置失败：{error}"))?;
        let base: Value = serde_json::from_slice(&base)
            .map_err(|error| format!("解析 Minecraft 配置失败：{error}"))?;
        let progress = Arc::new(|_: crate::java::JavaProgress| {});
        let runtime = java
            .ensure_runtime(&base, &minecraft, &instance.java_path, progress)
            .await?;
        let game = PathBuf::from(&instance.game_directory);
        let directory = game
            .join("modloaders")
            .join("forge")
            .join(storage_segment(&version));
        let work = self.root.join("shared").join("forge").join(format!(
            "install-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&work).map_err(|error| error.to_string())?;
        let result = async {
            let coordinate = format!("{minecraft}-{version}");
            let filename = format!("forge-{coordinate}-installer.jar");
            let url = format!("{MAVEN}/{coordinate}/{filename}");
            emit("downloading", "正在下载并校验 Forge 安装器…", 20.0);
            let checksum =
                fetch_bytes_with_retry(&self.client, &format!("{url}.sha1"), None, &cancel)
                    .await
                    .map_err(|error| forge_download_error("读取 Forge 校验值失败", error))?;
            let checksum = normalize_sha1(
                std::str::from_utf8(&checksum).map_err(|_| "Forge 校验值格式无效".to_string())?,
            )?;
            let installer = fetch_bytes_with_retry(&self.client, &url, Some(&checksum), &cancel)
                .await
                .map_err(|error| forge_download_error("下载 Forge 安装器失败", error))?;
            if cancel.load(Ordering::SeqCst) {
                return Err("Forge 安装已取消".to_string());
            }
            fs::write(work.join("installer.jar"), installer).map_err(|error| error.to_string())?;
            fs::write(work.join("launcher_profiles.json"), b"{\"profiles\":{}}")
                .map_err(|error| error.to_string())?;
            let storage = storage_segment(&minecraft);
            let version_dir = work.join("versions").join(&minecraft);
            fs::create_dir_all(&version_dir).map_err(|error| error.to_string())?;
            fs::copy(
                &record.installed.version_json,
                version_dir.join(format!("{minecraft}.json")),
            )
            .map_err(|error| error.to_string())?;
            fs::copy(
                game.join("versions")
                    .join(&storage)
                    .join(format!("{storage}.jar")),
                version_dir.join(format!("{minecraft}.jar")),
            )
            .map_err(|error| format!("准备客户端失败：{error}"))?;
            emit("installing", "正在运行 Forge 安装器…", 40.0);
            let mut installer_command = tokio::process::Command::new(&runtime.executable);
            installer_command
                .arg("-jar")
                .arg(work.join("installer.jar"))
                .arg("--installClient")
                .arg(&work)
                .current_dir(&work)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            wait_for_forge_installer(installer_command, &cancel, INSTALLER_TIMEOUT)
                .await
                .map_err(forge_installer_error)?;
            if cancel.load(Ordering::SeqCst) {
                return Err("Forge 安装已取消".to_string());
            }
            emit("merging", "正在整理 Forge 启动配置…", 80.0);
            let profile_id = format!("{minecraft}-forge-{version}");
            let profile_path = work
                .join("versions")
                .join(&profile_id)
                .join(format!("{profile_id}.json"));
            let profile: Value = serde_json::from_slice(
                &fs::read(profile_path).map_err(|error| format!("缺少 Forge 配置：{error}"))?,
            )
            .map_err(|error| format!("解析 Forge 配置失败：{error}"))?;
            if profile.get("inheritsFrom").and_then(Value::as_str) != Some(&minecraft) {
                return Err("Forge 继承版本不匹配".into());
            }
            let shared = self.root.join("shared").join("vanilla").join("libraries");
            let libraries = profile
                .get("libraries")
                .and_then(Value::as_array)
                .ok_or_else(|| "Forge 缺少 libraries".to_string())?;
            for library in libraries {
                let Some(artifact) = library.pointer("/downloads/artifact") else {
                    continue;
                };
                let path = safe_relative_path(
                    artifact
                        .get("path")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "Forge 库缺少路径".to_string())?,
                )?;
                let source = work.join("libraries").join(&path);
                let destination = shared.join(&path);
                let expected = normalize_sha1(
                    artifact
                        .get("sha1")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "Forge 库缺少校验值".to_string())?,
                )?;
                if destination.is_file()
                    && sha1_file(&destination).is_ok_and(|hash| hash == expected)
                {
                    continue;
                }
                if sha1_file(&source)? != expected {
                    return Err("Forge 库校验失败".into());
                }
                fs::create_dir_all(
                    destination
                        .parent()
                        .ok_or_else(|| "库路径无效".to_string())?,
                )
                .map_err(|error| error.to_string())?;
                fs::copy(source, destination).map_err(|error| error.to_string())?;
            }
            let mut merged = merge_version_values(base, profile.clone())?;
            merged["id"] = json!(minecraft);
            fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
            write_atomic_json(&directory.join("launch.json"), &merged)?;
            write_atomic_json(&directory.join("profile.json"), &profile)?;
            instances.set_mod_loader_version(id, "forge", &version)?;
            let main_class = merged["mainClass"].as_str().unwrap_or_default().to_string();
            Ok(FabricInstallResult {
                instance_id: id.into(),
                minecraft_version: minecraft.clone(),
                loader_version: version.clone(),
                profile_id,
                main_class,
                libraries: libraries.len(),
                launch_json_path: directory.join("launch.json").display().to_string(),
                installed_at: now_millis(),
                verified_at: now_millis(),
            })
        }
        .await;
        let _ = fs::remove_dir_all(&work);
        match &result {
            Ok(_) => emit("completed", "Forge 安装完成", 100.0),
            Err(_) => emit("failed", "Forge 安装失败", 0.0),
        }
        result
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ForgeInstallerWaitError {
    Cancelled,
    TimedOut,
    Failed(String),
}

enum InstallerWaitOutcome {
    Exited(std::io::Result<std::process::ExitStatus>),
    Cancelled,
    TimedOut,
}

async fn wait_for_forge_installer(
    mut command: tokio::process::Command,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<(), ForgeInstallerWaitError> {
    if cancel.load(Ordering::SeqCst) {
        return Err(ForgeInstallerWaitError::Cancelled);
    }
    command.kill_on_drop(true);
    let mut child = command.spawn().map_err(|error| {
        ForgeInstallerWaitError::Failed(format!("无法启动 Forge 安装器：{error}"))
    })?;
    let outcome = tokio::select! {
        result = child.wait() => InstallerWaitOutcome::Exited(result),
        _ = wait_for_installer_cancellation(cancel) => InstallerWaitOutcome::Cancelled,
        _ = tokio::time::sleep(timeout) => InstallerWaitOutcome::TimedOut,
    };
    match outcome {
        InstallerWaitOutcome::Exited(Ok(status)) if status.success() => Ok(()),
        InstallerWaitOutcome::Exited(Ok(status)) => Err(ForgeInstallerWaitError::Failed(format!(
            "Forge 安装器退出失败（{status}）"
        ))),
        InstallerWaitOutcome::Exited(Err(error)) => {
            let cleanup = terminate_installer_process(&mut child).await;
            Err(ForgeInstallerWaitError::Failed(match cleanup {
                Ok(()) => format!("等待 Forge 安装器失败：{error}"),
                Err(cleanup_error) => {
                    format!("等待 Forge 安装器失败：{error}；{cleanup_error}")
                }
            }))
        }
        InstallerWaitOutcome::Cancelled => {
            terminate_installer_process(&mut child)
                .await
                .map_err(|error| {
                    ForgeInstallerWaitError::Failed(format!("取消 Forge 安装器后清理失败：{error}"))
                })?;
            Err(ForgeInstallerWaitError::Cancelled)
        }
        InstallerWaitOutcome::TimedOut => {
            terminate_installer_process(&mut child)
                .await
                .map_err(|error| {
                    ForgeInstallerWaitError::Failed(format!("Forge 安装器超时后清理失败：{error}"))
                })?;
            Err(ForgeInstallerWaitError::TimedOut)
        }
    }
}

async fn wait_for_installer_cancellation(cancel: &AtomicBool) {
    loop {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        tokio::time::sleep(CANCELLATION_POLL_INTERVAL).await;
    }
}

async fn terminate_installer_process(child: &mut tokio::process::Child) -> Result<(), String> {
    child
        .start_kill()
        .map_err(|error| format!("无法终止 Forge 安装器进程：{error}"))?;
    match tokio::time::timeout(INSTALLER_STOP_GRACE, child.wait()).await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(format!("等待 Forge 安装器退出失败：{error}")),
        Err(_) => Err("终止 Forge 安装器后等待其退出超时".to_string()),
    }
}

fn forge_installer_error(error: ForgeInstallerWaitError) -> String {
    match error {
        ForgeInstallerWaitError::Cancelled => "Forge 安装器运行已取消".to_string(),
        ForgeInstallerWaitError::TimedOut => "Forge 安装器运行超时".to_string(),
        ForgeInstallerWaitError::Failed(message) => {
            format!("Forge 安装器运行失败：{message}")
        }
    }
}

fn forge_download_error(context: &str, error: DownloadError) -> String {
    match error {
        DownloadError::Cancelled | DownloadError::Stopped => {
            format!("{context}（已取消）")
        }
        DownloadError::TimedOut(message) => format!("{context}（超时）：{message}"),
        DownloadError::Failed(message) => format!("{context}：{message}"),
    }
}

fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+'))
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::ffi::c_void;
    use std::time::Instant;

    const SLEEPER_PID_FILE_ENV: &str = "LUMEN_FORGE_TEST_PID_FILE";
    const HELPER_MODE_ENV: &str = "LUMEN_FORGE_TEST_HELPER_MODE";

    fn helper_command(test_name: &str) -> tokio::process::Command {
        let executable = std::env::current_exe().expect("resolve test executable");
        let mut command = tokio::process::Command::new(executable);
        command
            .args(["--ignored", "--exact", test_name, "--nocapture"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn sleeper_command(pid_file: &Path) -> tokio::process::Command {
        let mut command = helper_command("forge::tests::forge_installer_helper_process");
        command
            .env(HELPER_MODE_ENV, "sleep")
            .env(SLEEPER_PID_FILE_ENV, pid_file);
        command
    }

    fn non_zero_exit_command() -> tokio::process::Command {
        let mut command = helper_command("forge::tests::forge_installer_helper_process");
        command.env(HELPER_MODE_ENV, "exit7");
        command
    }

    #[test]
    #[ignore = "helper process for Forge installer tests"]
    fn forge_installer_helper_process() {
        match std::env::var(HELPER_MODE_ENV).as_deref() {
            Ok("sleep") => {
                let pid_file = std::env::var_os(SLEEPER_PID_FILE_ENV)
                    .expect("Forge sleeper PID file is required");
                fs::write(&pid_file, std::process::id().to_string())
                    .expect("write Forge sleeper PID");
                std::thread::sleep(Duration::from_secs(30));
            }
            Ok("exit7") => std::process::exit(7),
            other => panic!("unexpected Forge helper mode: {other:?}"),
        }
    }

    async fn wait_for_pid_file(path: &Path) -> u32 {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Ok(content) = fs::read_to_string(path) {
                if let Ok(pid) = content.trim().parse::<u32>() {
                    return pid;
                }
            }
            assert!(Instant::now() < deadline, "安装器测试进程未写出 PID");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn process_is_running(pid: u32) -> bool {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
            fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
            fn CloseHandle(handle: *mut c_void) -> i32;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const SYNCHRONIZE: u32 = 0x0010_0000;
        const WAIT_TIMEOUT: u32 = 0x0000_0102;
        let handle =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return false;
        }
        let state = unsafe { WaitForSingleObject(handle, 0) };
        unsafe {
            CloseHandle(handle);
        }
        state == WAIT_TIMEOUT
    }

    fn test_root(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "lumen-forge-{label}-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[tokio::test(flavor = "current_thread")]
    async fn installer_timeout_terminates_process_and_releases_global_lock() {
        let root = test_root("timeout");
        let manager = ForgeManager::new(root.clone());
        let pid_file = root.join("installer.pid");
        let cancel = manager.install_cancel.clone();
        let (result, pid) = {
            let _guard = manager.lock.lock().await;
            tokio::join!(
                wait_for_forge_installer(
                    sleeper_command(&pid_file),
                    &cancel,
                    Duration::from_secs(5),
                ),
                wait_for_pid_file(&pid_file),
            )
        };
        assert_eq!(result, Err(ForgeInstallerWaitError::TimedOut));
        assert!(!process_is_running(pid));
        assert!(manager.lock.try_lock().is_ok(), "超时后全局安装锁必须释放");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn installer_cancellation_terminates_process_and_releases_global_lock() {
        let root = test_root("cancel");
        let manager = ForgeManager::new(root.clone());
        let pid_file = root.join("installer.pid");
        let cancel = manager.install_cancel.clone();
        let (result, pid) = {
            let _guard = manager.lock.lock().await;
            tokio::join!(
                wait_for_forge_installer(
                    sleeper_command(&pid_file),
                    &cancel,
                    Duration::from_secs(10),
                ),
                async {
                    let pid = wait_for_pid_file(&pid_file).await;
                    manager.cancel_install();
                    pid
                },
            )
        };
        assert_eq!(result, Err(ForgeInstallerWaitError::Cancelled));
        assert!(!process_is_running(pid));
        assert!(manager.lock.try_lock().is_ok(), "取消后全局安装锁必须释放");
        let _ = fs::remove_dir_all(root);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn installer_non_zero_exit_is_an_ordinary_failure() {
        let cancel = AtomicBool::new(false);
        let command = non_zero_exit_command();
        let error = wait_for_forge_installer(command, &cancel, Duration::from_secs(5))
            .await
            .expect_err("non-zero installer exit must fail");
        assert!(matches!(
            error,
            ForgeInstallerWaitError::Failed(message) if message.contains("退出失败")
        ));
    }
}
