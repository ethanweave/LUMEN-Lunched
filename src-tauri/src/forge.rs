use crate::instances::InstanceManager;
use crate::java::JavaManager;
use crate::modloaders::{FabricInstallResult, FabricLoaderSummary, ModLoaderState};
use crate::vanilla::download::{
    fetch_bytes_with_retry, make_client, normalize_sha1, now_millis, safe_relative_path, sha1_file,
    storage_segment, validate_version_id, write_atomic_json,
};
use crate::vanilla::metadata::merge_version_values;
use crate::vanilla::VanillaManager;
use reqwest::Client;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{atomic::AtomicBool, Arc};
use tauri::{AppHandle, Emitter};

const MAVEN: &str = "https://maven.minecraftforge.net/net/minecraftforge/forge";
const PROMOTIONS: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";

pub struct ForgeManager {
    root: PathBuf,
    client: Client,
    lock: tokio::sync::Mutex<()>,
}

impl ForgeManager {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            client: make_client().unwrap_or_else(|_| Client::new()),
            lock: tokio::sync::Mutex::new(()),
        }
    }

    pub async fn list_forge_versions(
        &self,
        minecraft: &str,
    ) -> Result<Vec<FabricLoaderSummary>, String> {
        let minecraft = validate_version_id(minecraft)?;
        let cancel = AtomicBool::new(false);
        let metadata = fetch_bytes_with_retry(
            &self.client,
            &format!("{MAVEN}/maven-metadata.xml"),
            None,
            &cancel,
        )
        .await
        .map_err(|error| format!("读取 Forge 版本失败：{error:?}"))?;
        let metadata =
            String::from_utf8(metadata).map_err(|_| "Forge 版本列表格式无效".to_string())?;
        let promotions = fetch_bytes_with_retry(&self.client, PROMOTIONS, None, &cancel)
            .await
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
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
        self.run(Some(app), instances, vanilla, java, id, version)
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
        self.run(None, instances, vanilla, java, id, version).await
    }

    async fn run(
        &self,
        app: Option<&AppHandle>,
        instances: &InstanceManager,
        vanilla: &VanillaManager,
        java: &JavaManager,
        id: &str,
        requested: Option<&str>,
    ) -> Result<FabricInstallResult, String> {
        let _lock = self.lock.lock().await;
        let instance = instances.resolve_instance(id)?;
        if instance.mod_loader != "forge" {
            return Err("实例未选择 Forge".into());
        }
        let minecraft = validate_version_id(&instance.minecraft_version)?;
        let versions = self.list_forge_versions(&minecraft).await?;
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
            let cancel = AtomicBool::new(false);
            emit("downloading", "正在下载并校验 Forge 安装器…", 20.0);
            let checksum =
                fetch_bytes_with_retry(&self.client, &format!("{url}.sha1"), None, &cancel)
                    .await
                    .map_err(|error| format!("读取 Forge 校验值失败：{error:?}"))?;
            let checksum = normalize_sha1(
                std::str::from_utf8(&checksum).map_err(|_| "Forge 校验值格式无效".to_string())?,
            )?;
            let installer = fetch_bytes_with_retry(&self.client, &url, Some(&checksum), &cancel)
                .await
                .map_err(|error| format!("下载 Forge 安装器失败：{error:?}"))?;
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
            let output = tokio::process::Command::new(&runtime.executable)
                .arg("-jar")
                .arg(work.join("installer.jar"))
                .arg("--installClient")
                .arg(&work)
                .current_dir(&work)
                .output()
                .await
                .map_err(|error| format!("运行 Forge 安装器失败：{error}"))?;
            if !output.status.success() {
                return Err(format!("Forge 安装器退出失败（{}）", output.status));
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

fn valid_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+'))
}
