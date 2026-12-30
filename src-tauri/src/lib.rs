mod accounts;
mod forge;
mod game;
mod instances;
mod java;
#[cfg(test)]
mod launch_real_tests;
pub mod memory;
mod modloaders;
mod modpacks;
mod modrinth;
mod prism_import;
mod vanilla;

use accounts::{
    AccountManager, AccountState, BrowserLoginSession, DeviceLoginSession, OAuthConfigState,
};
use forge::ForgeManager;
use game::{GameIdentity, GameLaunchSnapshot, GameLogEntry, GameManager};
use instances::{InstanceInput, InstanceManager, LauncherState};
use java::{JavaInstallJob, JavaManager, ManagedJava};
use modloaders::{FabricInstallResult, FabricLoaderSummary, FabricManager, ModLoaderState};
use modpacks::{
    InstalledModpack, ModpackArchiveInspection, ModpackExportResult, ModpackInstallResult,
    ModpackManager, ModpackProject, ModpackSearchResult, ModpackUpdateInfo, ModpackUpdateResult,
    ModpackVersion,
};
use modrinth::{
    InstalledMod, ModInstallPlan, ModInstallResult, ModProject, ModSearchResult, ModVersion,
    ModrinthManager,
};
use prism_import::{PrismImportResult, PrismInstancePreview};
use serde::Serialize;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{Manager, State};
use vanilla::metadata::VanillaManifest;
use vanilla::{InstallResult, VanillaInstanceState, VanillaManager};

const STARTUP_DIAGNOSTICS_FILE: &str = "diagnostics/startup-diagnostics.jsonl";
const STARTUP_DIAGNOSTICS_PREVIOUS_FILE: &str = "diagnostics/startup-diagnostics.previous.jsonl";
const MAX_STARTUP_DIAGNOSTICS_BYTES: u64 = 1024 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupDiagnostic<'a> {
    timestamp_ms: u64,
    category: &'a str,
    message: &'a str,
}

fn append_startup_diagnostic(data_dir: &Path, category: &str, message: &str) -> Result<(), String> {
    let diagnostics_path = data_dir.join(STARTUP_DIAGNOSTICS_FILE);
    let diagnostics_directory = diagnostics_path
        .parent()
        .ok_or_else(|| "启动诊断文件缺少父目录".to_string())?;
    fs::create_dir_all(diagnostics_directory)
        .map_err(|error| format!("创建启动诊断目录失败：{error}"))?;
    let should_rotate = fs::metadata(&diagnostics_path)
        .map(|metadata| metadata.len() >= MAX_STARTUP_DIAGNOSTICS_BYTES)
        .unwrap_or(false);
    if should_rotate {
        let previous_path = data_dir.join(STARTUP_DIAGNOSTICS_PREVIOUS_FILE);
        match fs::remove_file(&previous_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("移除旧启动诊断备份失败：{error}")),
        }
        fs::rename(&diagnostics_path, &previous_path)
            .map_err(|error| format!("轮转启动诊断文件失败：{error}"))?;
    }
    let timestamp_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let record = StartupDiagnostic {
        timestamp_ms,
        category,
        message,
    };
    let line =
        serde_json::to_vec(&record).map_err(|error| format!("序列化启动诊断失败：{error}"))?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&diagnostics_path)
        .map_err(|error| format!("打开启动诊断文件失败：{error}"))?;
    file.write_all(&line)
        .and_then(|()| file.write_all(b"\n"))
        .and_then(|()| file.flush())
        .map_err(|error| format!("写入启动诊断文件失败：{error}"))
}

fn report_startup_issue(data_dir: &Path, label: &str, category: &str, issue: &str) {
    eprintln!("[LUMEN] {label}：{issue}");
    if let Err(error) = append_startup_diagnostic(data_dir, category, issue) {
        eprintln!("[LUMEN] 启动诊断未能落盘：{error}");
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemInfo {
    app_version: String,
    os: String,
    arch: String,
    data_dir: String,
}

#[tauri::command]
fn get_system_info(app: tauri::AppHandle) -> SystemInfo {
    let app_version = app.package_info().version.to_string();
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "ARM64",
        "x86" => "x86",
        other => other,
    };
    let data_dir = app
        .path()
        .app_data_dir()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|_| "本地数据目录不可用".to_string());

    SystemInfo {
        app_version,
        os: os.to_string(),
        arch: arch.to_string(),
        data_dir,
    }
}

#[tauri::command]
fn show_main_window(app: tauri::AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or_else(|| "主窗口不存在".to_string())?;
    window.show().map_err(|error| error.to_string())
}

#[tauri::command]
fn get_launcher_state(manager: State<'_, InstanceManager>) -> Result<LauncherState, String> {
    manager.launcher_state()
}

#[tauri::command]
fn create_instance(
    manager: State<'_, InstanceManager>,
    input: InstanceInput,
) -> Result<LauncherState, String> {
    manager.create_instance(input)
}

#[tauri::command]
fn update_instance(
    manager: State<'_, InstanceManager>,
    game: State<'_, GameManager>,
    id: String,
    input: InstanceInput,
) -> Result<LauncherState, String> {
    let _operation = game.reserve_instance_operation(&id, "修改实例配置")?;
    manager.update_instance(id, input)
}

#[tauri::command]
fn rename_instance(
    manager: State<'_, InstanceManager>,
    game: State<'_, GameManager>,
    id: String,
    name: String,
) -> Result<LauncherState, String> {
    let _operation = game.reserve_instance_operation(&id, "重命名实例")?;
    manager.rename_instance(id, name)
}

#[tauri::command]
fn delete_instance(
    manager: State<'_, InstanceManager>,
    game: State<'_, GameManager>,
    id: String,
) -> Result<LauncherState, String> {
    let _operation = game.reserve_instance_operation(&id, "删除实例")?;
    manager.delete_instance(id)
}

#[tauri::command]
fn select_instance(
    manager: State<'_, InstanceManager>,
    id: String,
) -> Result<LauncherState, String> {
    manager.select_instance(id)
}

#[tauri::command]
async fn inspect_prism_instance(path: String) -> Result<PrismInstancePreview, String> {
    prism_import::inspect_prism_instance(path).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn import_prism_instance(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    vanilla: State<'_, VanillaManager>,
    fabric: State<'_, FabricManager>,
    forge: State<'_, ForgeManager>,
    java: State<'_, JavaManager>,
    game: State<'_, GameManager>,
    path: String,
    instance_name: Option<String>,
    install_environment: bool,
) -> Result<PrismImportResult, String> {
    prism_import::import_prism_instance(
        &app,
        &instances,
        &vanilla,
        &fabric,
        &forge,
        &java,
        &game,
        path,
        instance_name,
        install_environment,
    )
    .await
}

#[tauri::command]
async fn get_vanilla_manifest(
    manager: State<'_, VanillaManager>,
    refresh: bool,
) -> Result<VanillaManifest, String> {
    manager.get_manifest(refresh).await
}

#[tauri::command]
fn get_vanilla_install_state(
    instances: State<'_, InstanceManager>,
    manager: State<'_, VanillaManager>,
    instance_id: String,
) -> Result<VanillaInstanceState, String> {
    let instance = instances.resolve_instance(&instance_id)?;
    manager.instance_state(&instance)
}

#[tauri::command]
async fn install_vanilla_version(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    manager: State<'_, VanillaManager>,
    game: State<'_, GameManager>,
    instance_id: String,
    version_id: String,
) -> Result<InstallResult, String> {
    let _operation = game.reserve_instance_operation(&instance_id, "重新安装 Minecraft")?;
    manager
        .install(&app, &instances, &instance_id, &version_id)
        .await
}

#[tauri::command]
fn cancel_vanilla_install(manager: State<'_, VanillaManager>) -> bool {
    manager.cancel_install()
}

#[tauri::command]
fn get_account_state(manager: State<'_, AccountManager>) -> Result<AccountState, String> {
    manager.account_state()
}

#[tauri::command]
async fn restore_microsoft_session(
    manager: State<'_, AccountManager>,
    force: bool,
) -> Result<AccountState, String> {
    manager.restore_session(force).await
}

#[tauri::command]
fn get_microsoft_oauth_config(
    manager: State<'_, AccountManager>,
) -> Result<OAuthConfigState, String> {
    manager.oauth_config()
}

#[tauri::command]
fn set_microsoft_client_id(
    manager: State<'_, AccountManager>,
    client_id: String,
) -> Result<OAuthConfigState, String> {
    manager.set_client_id(&client_id)
}

#[tauri::command]
async fn start_microsoft_device_login(
    app: tauri::AppHandle,
    manager: State<'_, AccountManager>,
) -> Result<DeviceLoginSession, String> {
    manager.start_device_login(Some(&app)).await
}

#[tauri::command]
async fn start_microsoft_browser_login(
    app: tauri::AppHandle,
    manager: State<'_, AccountManager>,
) -> Result<BrowserLoginSession, String> {
    manager.start_browser_login(Some(&app)).await
}

#[tauri::command]
async fn complete_microsoft_browser_login(
    app: tauri::AppHandle,
    manager: State<'_, AccountManager>,
    flow_id: String,
) -> Result<AccountState, String> {
    manager.complete_browser_login(&flow_id, Some(&app)).await
}

#[tauri::command]
async fn complete_microsoft_device_login(
    app: tauri::AppHandle,
    manager: State<'_, AccountManager>,
    flow_id: String,
) -> Result<AccountState, String> {
    manager.complete_device_login(&flow_id, Some(&app)).await
}

#[tauri::command]
fn cancel_microsoft_device_login(manager: State<'_, AccountManager>, flow_id: String) -> bool {
    manager.cancel_device_login(&flow_id)
}

#[tauri::command]
fn cancel_microsoft_login(manager: State<'_, AccountManager>, flow_id: String) -> bool {
    manager.cancel_login(&flow_id)
}

#[tauri::command]
fn open_microsoft_login_page(
    manager: State<'_, AccountManager>,
    flow_id: String,
) -> Result<(), String> {
    manager.open_login_page(&flow_id)
}

#[tauri::command]
async fn switch_microsoft_account(
    manager: State<'_, AccountManager>,
    account_id: String,
) -> Result<AccountState, String> {
    manager.switch_account(&account_id).await
}

#[tauri::command]
async fn logout_microsoft_account(
    manager: State<'_, AccountManager>,
    account_id: String,
) -> Result<AccountState, String> {
    manager.logout_account(&account_id).await
}

#[tauri::command]
async fn get_java_runtimes(java: State<'_, JavaManager>) -> Result<Vec<ManagedJava>, String> {
    let manager = java.inner().clone();
    tokio::task::spawn_blocking(move || manager.list_runtimes())
        .await
        .map_err(|error| format!("读取 Java Runtime 列表失败：{error}"))?
}

#[tauri::command]
async fn add_local_java_runtime(
    java: State<'_, JavaManager>,
    path: String,
) -> Result<ManagedJava, String> {
    let manager = java.inner().clone();
    tokio::task::spawn_blocking(move || manager.add_local_runtime(&path))
        .await
        .map_err(|error| format!("添加本地 Java Runtime 失败：{error}"))?
}

#[tauri::command]
async fn remove_java_runtime(
    java: State<'_, JavaManager>,
    instances: State<'_, InstanceManager>,
    game: State<'_, GameManager>,
    executable: String,
) -> Result<Vec<ManagedJava>, String> {
    let _operation = game.reserve_runtime_operation("删除 Java Runtime")?;
    let instance_list = instances.launcher_state()?.instances;
    let manager = java.inner().clone();
    tokio::task::spawn_blocking(move || {
        manager.remove_runtime(&instance_list, &PathBuf::from(executable))
    })
    .await
    .map_err(|error| format!("删除 Java Runtime 失败：{error}"))?
}

#[tauri::command]
fn start_java_runtime_install(
    app: tauri::AppHandle,
    java: State<'_, JavaManager>,
    major_version: u32,
) -> Result<JavaInstallJob, String> {
    java.start_install(Some(app), major_version)
}

#[tauri::command]
fn cancel_java_runtime_install(
    app: tauri::AppHandle,
    java: State<'_, JavaManager>,
    job_id: String,
) -> Result<JavaInstallJob, String> {
    java.cancel_install(Some(&app), &job_id)
}

#[tauri::command]
fn get_java_runtime_job(java: State<'_, JavaManager>) -> Option<JavaInstallJob> {
    java.current_install_job()
}

#[tauri::command]
async fn install_java_runtime(
    java: State<'_, JavaManager>,
    game: State<'_, GameManager>,
    major_version: u32,
) -> Result<ManagedJava, String> {
    if !(8..=99).contains(&major_version) {
        return Err("Java 主版本不受支持，请选择 8 到 99 之间的版本".to_string());
    }
    let _operation = game.reserve_runtime_operation("安装 Java Runtime")?;
    let version_json = serde_json::json!({
        "javaVersion": { "majorVersion": major_version }
    });
    java.ensure_runtime(
        &version_json,
        &format!("Java {major_version} 独立运行时"),
        "",
        Arc::new(|_| {}),
    )
    .await
}

#[tauri::command]
fn get_game_state(game: State<'_, GameManager>) -> Result<Option<GameLaunchSnapshot>, String> {
    Ok(game.snapshot())
}

#[tauri::command]
fn get_game_logs(game: State<'_, GameManager>) -> Result<Vec<GameLogEntry>, String> {
    Ok(game.recent_logs())
}

#[tauri::command]
async fn list_fabric_loaders(
    manager: State<'_, FabricManager>,
    minecraft_version: String,
) -> Result<Vec<FabricLoaderSummary>, String> {
    manager.list_loaders(&minecraft_version).await
}

#[tauri::command]
async fn list_quilt_loaders(
    manager: State<'_, FabricManager>,
    minecraft_version: String,
) -> Result<Vec<FabricLoaderSummary>, String> {
    manager.list_quilt_loaders(&minecraft_version).await
}

#[tauri::command]
async fn list_forge_loaders(
    manager: State<'_, ForgeManager>,
    minecraft_version: String,
) -> Result<Vec<FabricLoaderSummary>, String> {
    manager.list_forge_versions(&minecraft_version).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn install_forge_loader(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    vanilla: State<'_, VanillaManager>,
    java: State<'_, JavaManager>,
    manager: State<'_, ForgeManager>,
    game: State<'_, GameManager>,
    instance_id: String,
    loader_version: Option<String>,
) -> Result<FabricInstallResult, String> {
    let _operation = game.reserve_instance_operation(&instance_id, "安装 Forge")?;
    manager
        .install(
            &app,
            &instances,
            &vanilla,
            &java,
            &instance_id,
            loader_version.as_deref(),
        )
        .await
}

#[tauri::command]
fn get_mod_loader_state(
    instances: State<'_, InstanceManager>,
    manager: State<'_, FabricManager>,
    forge: State<'_, ForgeManager>,
    instance_id: String,
) -> Result<ModLoaderState, String> {
    if instances.resolve_instance(&instance_id)?.mod_loader == "forge" {
        return forge.loader_state(&instances, &instance_id);
    }
    manager.loader_state(&instances, &instance_id)
}

#[tauri::command]
async fn install_fabric_loader(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    vanilla: State<'_, VanillaManager>,
    manager: State<'_, FabricManager>,
    game: State<'_, GameManager>,
    instance_id: String,
    loader_version: Option<String>,
) -> Result<FabricInstallResult, String> {
    let _operation = game.reserve_instance_operation(&instance_id, "安装加载器")?;
    manager
        .install(
            &app,
            &instances,
            &vanilla,
            &instance_id,
            loader_version.as_deref(),
        )
        .await
}

#[tauri::command]
async fn search_modrinth_mods(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModrinthManager>,
    instance_id: String,
    query: String,
    offset: u32,
    limit: u32,
) -> Result<ModSearchResult, String> {
    manager
        .search(&instances, &instance_id, &query, offset, limit)
        .await
}

#[tauri::command]
async fn get_modrinth_project(
    manager: State<'_, ModrinthManager>,
    project_id: String,
) -> Result<ModProject, String> {
    manager.project(&project_id).await
}

#[tauri::command]
async fn get_modrinth_versions(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModrinthManager>,
    instance_id: String,
    project_id: String,
) -> Result<Vec<ModVersion>, String> {
    manager
        .versions(&instances, &instance_id, &project_id)
        .await
}

#[tauri::command]
fn list_installed_mods(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModrinthManager>,
    instance_id: String,
) -> Result<Vec<InstalledMod>, String> {
    manager.installed(&instances, &instance_id)
}

#[tauri::command]
async fn plan_modrinth_install(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModrinthManager>,
    instance_id: String,
    version_id: String,
) -> Result<ModInstallPlan, String> {
    manager
        .plan_install(&instances, &instance_id, &version_id)
        .await
}

#[tauri::command]
async fn install_modrinth_version(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModrinthManager>,
    game: State<'_, GameManager>,
    instance_id: String,
    version_id: String,
) -> Result<ModInstallResult, String> {
    let _operation = game.reserve_instance_operation(&instance_id, "安装 Mod")?;
    manager
        .install_version(&app, &instances, &instance_id, &version_id)
        .await
}

#[tauri::command]
async fn search_modrinth_modpacks(
    manager: State<'_, ModpackManager>,
    query: String,
    offset: u32,
    limit: u32,
    loader: Option<String>,
    game_version: Option<String>,
) -> Result<ModpackSearchResult, String> {
    manager
        .search_modpacks(
            &query,
            offset,
            limit,
            loader.as_deref(),
            game_version.as_deref(),
        )
        .await
}

#[tauri::command]
async fn get_modrinth_modpack(
    manager: State<'_, ModpackManager>,
    project_id: String,
) -> Result<ModpackProject, String> {
    manager.modpack_project(&project_id).await
}

#[tauri::command]
async fn get_modrinth_modpack_versions(
    manager: State<'_, ModpackManager>,
    project_id: String,
) -> Result<Vec<ModpackVersion>, String> {
    manager.modpack_versions(&project_id).await
}

#[tauri::command]
async fn inspect_modrinth_modpack_version(
    manager: State<'_, ModpackManager>,
    version_id: String,
) -> Result<ModpackArchiveInspection, String> {
    manager.inspect_modrinth_modpack_version(&version_id).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn install_modrinth_modpack(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    vanilla: State<'_, VanillaManager>,
    loaders: State<'_, FabricManager>,
    forge: State<'_, ForgeManager>,
    java: State<'_, JavaManager>,
    manager: State<'_, ModpackManager>,
    project_id: String,
    version_id: String,
    instance_name: Option<String>,
) -> Result<ModpackInstallResult, String> {
    manager
        .install_modrinth_modpack(
            &app,
            &instances,
            &vanilla,
            &loaders,
            &forge,
            &java,
            &project_id,
            &version_id,
            instance_name.as_deref(),
        )
        .await
}

#[tauri::command]
async fn inspect_modpack_archive(path: String) -> Result<ModpackArchiveInspection, String> {
    tokio::task::spawn_blocking(move || modpacks::inspect_modpack_archive(&path))
        .await
        .map_err(|error| format!("整合包归档检查任务异常：{error}"))?
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn import_modpack_archive(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    vanilla: State<'_, VanillaManager>,
    loaders: State<'_, FabricManager>,
    forge: State<'_, ForgeManager>,
    java: State<'_, JavaManager>,
    manager: State<'_, ModpackManager>,
    path: String,
    instance_name: Option<String>,
) -> Result<ModpackInstallResult, String> {
    manager
        .import_modpack_archive(
            &app,
            &instances,
            &vanilla,
            &loaders,
            &forge,
            &java,
            &path,
            instance_name.as_deref(),
        )
        .await
}

#[tauri::command]
fn list_installed_modpacks(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModpackManager>,
) -> Result<Vec<InstalledModpack>, String> {
    manager.list_installed_modpacks(&instances)
}

#[tauri::command]
fn get_instance_modpack(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModpackManager>,
    instance_id: String,
) -> Result<Option<InstalledModpack>, String> {
    manager.get_instance_modpack(&instances, &instance_id)
}

#[tauri::command]
async fn preview_instance_memory(
    instances: State<'_, InstanceManager>,
    java: State<'_, JavaManager>,
    game: State<'_, GameManager>,
    instance_id: Option<String>,
    input: memory::MemoryPreviewInput,
) -> Result<memory::MemoryResolution, String> {
    let existing = instance_id
        .as_deref()
        .map(|id| instances.resolve_instance(id))
        .transpose()?;
    game.preview_memory(existing, &input, &java).await
}

#[tauri::command]
async fn check_modpack_updates(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModpackManager>,
) -> Result<Vec<ModpackUpdateInfo>, String> {
    manager.check_modpack_updates(&instances).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn update_modpack(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    vanilla: State<'_, VanillaManager>,
    loaders: State<'_, FabricManager>,
    forge: State<'_, ForgeManager>,
    java: State<'_, JavaManager>,
    game: State<'_, GameManager>,
    manager: State<'_, ModpackManager>,
    instance_id: String,
    target_version_id: Option<String>,
) -> Result<ModpackUpdateResult, String> {
    manager
        .update_modpack(
            &app,
            &instances,
            &vanilla,
            &loaders,
            &forge,
            &java,
            &game,
            &instance_id,
            target_version_id.as_deref(),
        )
        .await
}

#[tauri::command]
async fn export_modpack(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModpackManager>,
    game: State<'_, GameManager>,
    instance_id: String,
    destination_path: String,
) -> Result<ModpackExportResult, String> {
    manager
        .export_modpack(
            Some(&app),
            &instances,
            &game,
            &instance_id,
            &destination_path,
        )
        .await
}

#[tauri::command]
fn cancel_modpack_operation(
    manager: State<'_, ModpackManager>,
    forge: State<'_, ForgeManager>,
) -> bool {
    let modpack_cancelled = manager.cancel_operation();
    let forge_cancelled = forge.cancel_install();
    modpack_cancelled || forge_cancelled
}

#[tauri::command]
fn set_mod_enabled(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModrinthManager>,
    game: State<'_, GameManager>,
    instance_id: String,
    project_id: String,
    enabled: bool,
) -> Result<Vec<InstalledMod>, String> {
    let _operation = game.reserve_instance_operation(&instance_id, "切换 Mod 状态")?;
    manager.set_enabled(&instances, &instance_id, &project_id, enabled)
}

#[tauri::command]
fn delete_installed_mod(
    instances: State<'_, InstanceManager>,
    manager: State<'_, ModrinthManager>,
    game: State<'_, GameManager>,
    instance_id: String,
    project_id: String,
) -> Result<Vec<InstalledMod>, String> {
    let _operation = game.reserve_instance_operation(&instance_id, "删除 Mod")?;
    manager.delete(&instances, &instance_id, &project_id)
}

#[tauri::command]
async fn launch_instance(
    app: tauri::AppHandle,
    instances: State<'_, InstanceManager>,
    java: State<'_, JavaManager>,
    accounts: State<'_, AccountManager>,
    game: State<'_, GameManager>,
    mods: State<'_, ModrinthManager>,
    instance_id: String,
) -> Result<GameLaunchSnapshot, String> {
    let reservation = game.begin_launch(&app, &instances, &instance_id)?;
    if let Err(error) = mods.prepare_launch(&instances, &instance_id) {
        return Err(game.fail_launch(reservation, &error));
    }
    let identity = match accounts.launch_identity().await {
        Ok(identity) => identity,
        Err(error) => return Err(game.fail_launch(reservation, &error)),
    };
    let game_identity = GameIdentity {
        uuid: identity.uuid,
        name: identity.name,
        access_token: identity.access_token,
        xuid: identity.xuid,
        user_type: identity.user_type,
        client_id: String::new(),
    };
    game.launch_reserved(reservation, &java, game_identity)
        .await
}

#[tauri::command]
fn stop_game_process(game: State<'_, GameManager>) -> Result<bool, String> {
    game.stop()
}

#[tauri::command]
fn open_game_artifact(game: State<'_, GameManager>, kind: String) -> Result<(), String> {
    game.open_artifact(&kind)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let instance_manager = InstanceManager::new(data_dir.clone());
            for issue in modpacks::recover_pending_update_journals(&instance_manager) {
                report_startup_issue(
                    &data_dir,
                    "整合包更新恢复异常",
                    "modpack-update-recovery",
                    &issue,
                );
            }
            app.manage(instance_manager);
            app.manage(VanillaManager::new(data_dir.clone()));
            app.manage(JavaManager::new(data_dir.clone()));
            let game_manager = GameManager::new(data_dir.clone());
            game_manager.start_recovery_monitor(app.handle().clone());
            app.manage(game_manager);
            app.manage(FabricManager::new(data_dir.clone()));
            app.manage(ForgeManager::new(data_dir.clone()));
            app.manage(ModrinthManager::new());
            let modpack_manager = ModpackManager::new(data_dir.clone());
            for issue in modpack_manager.cleanup_stale_staging() {
                report_startup_issue(
                    &data_dir,
                    "整合包暂存清理异常",
                    "modpack-staging-cleanup",
                    &issue,
                );
            }
            app.manage(modpack_manager);
            let account_manager = AccountManager::new(data_dir).map_err(std::io::Error::other)?;
            app.manage(account_manager);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_system_info,
            show_main_window,
            get_launcher_state,
            create_instance,
            update_instance,
            rename_instance,
            delete_instance,
            select_instance,
            inspect_prism_instance,
            import_prism_instance,
            get_vanilla_manifest,
            get_vanilla_install_state,
            install_vanilla_version,
            cancel_vanilla_install,
            get_account_state,
            restore_microsoft_session,
            get_microsoft_oauth_config,
            set_microsoft_client_id,
            start_microsoft_device_login,
            start_microsoft_browser_login,
            complete_microsoft_device_login,
            complete_microsoft_browser_login,
            cancel_microsoft_device_login,
            cancel_microsoft_login,
            open_microsoft_login_page,
            switch_microsoft_account,
            logout_microsoft_account,
            get_java_runtimes,
            add_local_java_runtime,
            remove_java_runtime,
            start_java_runtime_install,
            cancel_java_runtime_install,
            get_java_runtime_job,
            install_java_runtime,
            get_game_state,
            get_game_logs,
            list_fabric_loaders,
            list_quilt_loaders,
            list_forge_loaders,
            install_forge_loader,
            get_mod_loader_state,
            install_fabric_loader,
            search_modrinth_mods,
            get_modrinth_project,
            get_modrinth_versions,
            list_installed_mods,
            plan_modrinth_install,
            install_modrinth_version,
            set_mod_enabled,
            delete_installed_mod,
            search_modrinth_modpacks,
            get_modrinth_modpack,
            get_modrinth_modpack_versions,
            inspect_modrinth_modpack_version,
            install_modrinth_modpack,
            inspect_modpack_archive,
            import_modpack_archive,
            list_installed_modpacks,
            get_instance_modpack,
            preview_instance_memory,
            check_modpack_updates,
            update_modpack,
            export_modpack,
            cancel_modpack_operation,
            launch_instance,
            stop_game_process,
            open_game_artifact
        ])
        .run(tauri::generate_context!())
        .expect("error while running LUMEN Launcher");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_diagnostics_append_json_lines_and_rotate_at_the_size_limit() {
        let root = std::env::temp_dir().join(format!(
            "lumen-startup-diagnostics-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let diagnostics_path = root.join(STARTUP_DIAGNOSTICS_FILE);
        fs::create_dir_all(diagnostics_path.parent().unwrap()).unwrap();
        fs::write(
            &diagnostics_path,
            vec![b'x'; MAX_STARTUP_DIAGNOSTICS_BYTES as usize],
        )
        .unwrap();

        append_startup_diagnostic(&root, "modpack-update-recovery", "first issue").unwrap();
        append_startup_diagnostic(&root, "modpack-staging-cleanup", "second issue").unwrap();

        assert_eq!(
            fs::metadata(root.join(STARTUP_DIAGNOSTICS_PREVIOUS_FILE))
                .unwrap()
                .len(),
            MAX_STARTUP_DIAGNOSTICS_BYTES
        );
        let lines = fs::read_to_string(&diagnostics_path).unwrap();
        let records = lines
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0]["category"], "modpack-update-recovery");
        assert_eq!(records[0]["message"], "first issue");
        assert_eq!(records[1]["category"], "modpack-staging-cleanup");
        assert!(records[1]["timestampMs"].as_u64().unwrap() > 0);

        let _ = fs::remove_dir_all(root);
    }
}
