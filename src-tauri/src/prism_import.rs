use crate::forge::ForgeManager;
use crate::game::GameManager;
use crate::instances::{InstanceInput, InstanceManager, LauncherState, ManagedInstance};
use crate::java::JavaManager;
use crate::modloaders::FabricManager;
use crate::vanilla::download::{now_millis, write_atomic_json};
use crate::vanilla::VanillaManager;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter};

pub const PRISM_IMPORT_PROGRESS_EVENT: &str = "prism-import-progress";
pub const IMPORT_MARKER_FILE: &str = ".lumen-prism-import.json";
const MARKER_SCHEMA_VERSION: u32 = 1;
const DEFAULT_MEMORY_MB: u32 = 4096;
const MIN_MEMORY_MB: u32 = 1024;
const MAX_MEMORY_MB: u32 = 32768;
const MAX_NAME_CHARS: usize = 48;
const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;
const GAME_SUBDIRECTORY: &str = "minecraft";
const LEGACY_GAME_SUBDIRECTORY: &str = ".minecraft";

static NEXT_IMPORT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PrismComponentInfo {
    pub uid: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    pub supported: bool,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrismInstancePreview {
    pub source_path: String,
    pub source_kind: String,
    pub name: String,
    pub minecraft_version: String,
    pub mod_loader: String,
    pub mod_loader_version: String,
    pub memory_mb: u32,
    pub memory_source: String,
    pub java_path: String,
    pub game_directory: String,
    pub game_subdirectory: String,
    pub jvm_args: String,
    pub components: Vec<PrismComponentInfo>,
    pub unsupported_components: Vec<String>,
    pub warnings: Vec<String>,
    pub blocking_issues: Vec<String>,
    pub file_count: u64,
    pub total_bytes: u64,
    pub mod_count: usize,
    pub world_count: usize,
    pub resource_pack_count: usize,
    pub shader_pack_count: usize,
    pub config_file_count: usize,
    pub can_import: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrismImportResult {
    pub state: LauncherState,
    pub instance_id: String,
    pub preview: PrismInstancePreview,
    pub warnings: Vec<String>,
    pub environment_installed: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrismImportProgress {
    pub job_id: String,
    pub stage: String,
    pub message: String,
    pub progress: f64,
    pub error: Option<String>,
    pub updated_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PrismImportMarker {
    schema_version: u32,
    source_path: String,
    source_kind: String,
    imported_at: u64,
    game_subdirectory: String,
    external_mods: bool,
    jvm_args: String,
    components: Vec<PrismComponentInfo>,
    warnings: Vec<String>,
}

#[derive(Debug, Clone)]
struct PayloadStats {
    file_count: u64,
    total_bytes: u64,
    mod_count: usize,
    world_count: usize,
    resource_pack_count: usize,
    shader_pack_count: usize,
    config_file_count: usize,
    unsafe_paths: Vec<String>,
}

pub async fn inspect_prism_instance(path: String) -> Result<PrismInstancePreview, String> {
    tokio::task::spawn_blocking(move || inspect_prism_path(Path::new(path.trim())))
        .await
        .map_err(|error| format!("Prism 实例检查任务异常：{error}"))?
}

#[allow(clippy::too_many_arguments)]
pub async fn import_prism_instance(
    app: &AppHandle,
    instances: &InstanceManager,
    vanilla: &VanillaManager,
    fabric: &FabricManager,
    forge: &ForgeManager,
    java: &JavaManager,
    game: &GameManager,
    path: String,
    name: Option<String>,
    install_environment: bool,
) -> Result<PrismImportResult, String> {
    run_import(
        Some(app),
        instances,
        vanilla,
        fabric,
        forge,
        java,
        game,
        Path::new(path.trim()),
        name.as_deref(),
        install_environment,
    )
    .await
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn import_prism_instance_without_events(
    instances: &InstanceManager,
    vanilla: &VanillaManager,
    fabric: &FabricManager,
    forge: &ForgeManager,
    java: &JavaManager,
    game: &GameManager,
    path: &Path,
    name: Option<&str>,
    install_environment: bool,
) -> Result<PrismImportResult, String> {
    run_import(
        None,
        instances,
        vanilla,
        fabric,
        forge,
        java,
        game,
        path,
        name,
        install_environment,
    )
    .await
}

pub(crate) fn allows_external_mods(instance: &ManagedInstance) -> bool {
    let path = Path::new(&instance.game_directory).join(IMPORT_MARKER_FILE);
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<PrismImportMarker>(&bytes).ok())
        .is_some_and(|marker| {
            marker.schema_version == MARKER_SCHEMA_VERSION && marker.external_mods
        })
}

#[allow(clippy::too_many_arguments)]
async fn run_import(
    app: Option<&AppHandle>,
    instances: &InstanceManager,
    vanilla: &VanillaManager,
    fabric: &FabricManager,
    forge: &ForgeManager,
    java: &JavaManager,
    game: &GameManager,
    source: &Path,
    requested_name: Option<&str>,
    install_environment: bool,
) -> Result<PrismImportResult, String> {
    let _operation = game.reserve_runtime_operation("导入 Prism 实例")?;
    let job_id = new_import_job_id();
    emit_progress(
        app,
        &job_id,
        "scanning",
        "正在读取 Prism/MultiMC 实例配置…",
        2.0,
        None,
    );
    let source = source.to_path_buf();
    let preview = tokio::task::spawn_blocking(move || inspect_prism_path(&source))
        .await
        .map_err(|error| format!("Prism 实例检查任务异常：{error}"))??;
    if !preview.can_import {
        let error = format!("无法导入该实例：{}", preview.blocking_issues.join("；"));
        emit_progress(
            app,
            &job_id,
            "failed",
            "Prism 实例包含不受支持的配置",
            0.0,
            Some(error.clone()),
        );
        return Err(error);
    }

    let previous_selected = instances.launcher_state()?.selected_instance_id;
    let name = requested_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(&preview.name)
        .to_string();
    let created = instances.create_instance(InstanceInput {
        name,
        minecraft_version: preview.minecraft_version.clone(),
        memory_mb: preview.memory_mb,
        java_path: preview.java_path.clone(),
        mod_loader: preview.mod_loader.clone(),
        mod_loader_version: preview.mod_loader_version.clone(),
    })?;
    let instance_id = created
        .selected_instance_id
        .clone()
        .ok_or_else(|| "创建导入实例后未选中目标实例".to_string())?;

    let outcome: Result<PrismImportResult, String> = async {
        let instance = instances.resolve_instance(&instance_id)?;
        let target_game = PathBuf::from(&instance.game_directory);
        let source_game = PathBuf::from(&preview.game_directory);
        emit_progress(
            app,
            &job_id,
            "copying",
            "正在复制 Mod、存档、资源包、光影与配置…",
            8.0,
            None,
        );
        let copy_app = app.cloned();
        let copy_job = job_id.clone();
        let copy_target = target_game.clone();
        tokio::task::spawn_blocking(move || {
            copy_game_payload(&source_game, &copy_target, &copy_app, &copy_job)
        })
        .await
        .map_err(|error| format!("复制 Prism 实例文件任务异常：{error}"))??;

        if install_environment {
            emit_progress(
                app,
                &job_id,
                "vanilla",
                &format!(
                    "正在通过 LUMEN 下载并校验 Minecraft {}…",
                    preview.minecraft_version
                ),
                42.0,
                None,
            );
            match app {
                Some(app) => {
                    vanilla
                        .install(app, instances, &instance_id, &preview.minecraft_version)
                        .await?;
                }
                None => {
                    #[cfg(test)]
                    {
                        vanilla
                            .install_without_events(
                                instances,
                                &instance_id,
                                &preview.minecraft_version,
                            )
                            .await?;
                    }
                    #[cfg(not(test))]
                    {
                        return Err("缺少应用上下文，无法准备 Minecraft 环境".to_string());
                    }
                }
            }
            if preview.mod_loader != "vanilla" {
                emit_progress(
                    app,
                    &job_id,
                    "loader",
                    &format!(
                        "正在安装 {} {}…",
                        preview.mod_loader, preview.mod_loader_version
                    ),
                    76.0,
                    None,
                );
                match preview.mod_loader.as_str() {
                    "forge" => match app {
                        Some(app) => {
                            forge
                                .install(
                                    app,
                                    instances,
                                    vanilla,
                                    java,
                                    &instance_id,
                                    Some(&preview.mod_loader_version),
                                )
                                .await?;
                        }
                        None => {
                            #[cfg(test)]
                            {
                                forge
                                    .install_without_events(
                                        instances,
                                        vanilla,
                                        java,
                                        &instance_id,
                                        Some(&preview.mod_loader_version),
                                    )
                                    .await?;
                            }
                            #[cfg(not(test))]
                            {
                                return Err("缺少应用上下文，无法安装 Forge".to_string());
                            }
                        }
                    },
                    "fabric" | "quilt" => match app {
                        Some(app) => {
                            fabric
                                .install(
                                    app,
                                    instances,
                                    vanilla,
                                    &instance_id,
                                    Some(&preview.mod_loader_version),
                                )
                                .await?;
                        }
                        None => {
                            #[cfg(test)]
                            {
                                fabric
                                    .install_without_events(
                                        instances,
                                        vanilla,
                                        &instance_id,
                                        Some(&preview.mod_loader_version),
                                    )
                                    .await?;
                            }
                            #[cfg(not(test))]
                            {
                                return Err("缺少应用上下文，无法安装 Loader".to_string());
                            }
                        }
                    },
                    _ => return Err("实例配置了不支持的加载器".to_string()),
                }
            }
        }

        emit_progress(
            app,
            &job_id,
            "finalizing",
            "正在保存导入记录并校验目标实例…",
            95.0,
            None,
        );
        let marker = PrismImportMarker {
            schema_version: MARKER_SCHEMA_VERSION,
            source_path: preview.source_path.clone(),
            source_kind: preview.source_kind.clone(),
            imported_at: now_millis(),
            game_subdirectory: preview.game_subdirectory.clone(),
            external_mods: true,
            jvm_args: preview.jvm_args.clone(),
            components: preview.components.clone(),
            warnings: preview.warnings.clone(),
        };
        write_atomic_json(&target_game.join(IMPORT_MARKER_FILE), &marker)?;
        let state = instances.launcher_state()?;
        let imported = state
            .instances
            .iter()
            .find(|instance| instance.id == instance_id)
            .ok_or_else(|| "导入完成后目标实例不存在".to_string())?;
        if imported.minecraft_version != preview.minecraft_version
            || imported.mod_loader != preview.mod_loader
            || (preview.mod_loader != "vanilla"
                && imported.mod_loader_version != preview.mod_loader_version)
        {
            return Err("导入后的实例配置与 Prism 清单不一致".to_string());
        }
        Ok(PrismImportResult {
            state,
            instance_id: instance_id.clone(),
            preview: preview.clone(),
            warnings: preview.warnings.clone(),
            environment_installed: install_environment,
        })
    }
    .await;

    match outcome {
        Ok(result) => {
            emit_progress(
                app,
                &job_id,
                "completed",
                "Prism/MultiMC 实例导入完成",
                100.0,
                None,
            );
            Ok(result)
        }
        Err(error) => {
            let rollback = rollback_import(instances, &instance_id, previous_selected.as_deref());
            emit_progress(
                app,
                &job_id,
                "failed",
                "导入失败，正在清理不完整的目标实例",
                0.0,
                Some(error.clone()),
            );
            match rollback {
                Ok(()) => Err(error),
                Err(rollback) => Err(format!("{error}；清理目标实例失败：{rollback}")),
            }
        }
    }
}

fn rollback_import(
    instances: &InstanceManager,
    instance_id: &str,
    previous_selected: Option<&str>,
) -> Result<(), String> {
    let result = instances.delete_instance(instance_id.to_string());
    if let Some(previous) = previous_selected {
        if previous != instance_id
            && instances.launcher_state().is_ok_and(|state| {
                state
                    .instances
                    .iter()
                    .any(|instance| instance.id == previous)
            })
        {
            let _ = instances.select_instance(previous.to_string());
        }
    }
    result.map(|_| ())
}

fn inspect_prism_path(root: &Path) -> Result<PrismInstancePreview, String> {
    if !root.is_dir() {
        return Err(format!(
            "请选择 PrismLauncher 或 MultiMC 的实例根目录，目录不存在：{}",
            root.display()
        ));
    }
    let root = root
        .canonicalize()
        .map_err(|error| format!("无法解析实例目录 {}：{error}", root.display()))?;
    let instance_cfg_path = root.join("instance.cfg");
    let pack_path = root.join("mmc-pack.json");
    if !instance_cfg_path.is_file() || !pack_path.is_file() {
        return Err(
            "所选目录不是可作为实例根目录的 Prism/MultiMC 目录：需要同时包含 instance.cfg 与 mmc-pack.json"
                .to_string(),
        );
    }
    let instance_cfg = parse_ini(&instance_cfg_path)?;
    let global_path = find_global_config(&root);
    let global_cfg = global_path
        .as_deref()
        .map(parse_ini)
        .transpose()?
        .unwrap_or_default();
    let source_kind = match global_path.as_deref().and_then(Path::file_name) {
        Some(name) if name.to_string_lossy().eq_ignore_ascii_case("multimc.cfg") => "MultiMC",
        Some(_) => "Prism Launcher",
        None => "Prism / MultiMC",
    }
    .to_string();

    let mut warnings = Vec::new();
    let mut blocking_issues = Vec::new();
    let mut unsupported_components = Vec::new();

    if let Some(instance_type) = instance_cfg.get("InstanceType") {
        if !instance_type.eq_ignore_ascii_case("OneSix") {
            blocking_issues.push(format!(
                "仅支持 OneSix 实例，检测到 InstanceType={instance_type}"
            ));
        }
    } else {
        warnings.push("instance.cfg 缺少 InstanceType，按 OneSix 实例继续检查".to_string());
    }

    let name = instance_cfg
        .get("name")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            root.file_name()
                .map(|value| value.to_string_lossy().to_string())
                .unwrap_or_else(|| "Imported Prism Instance".to_string())
        });
    validate_imported_name(&name)
        .into_iter()
        .for_each(|error| blocking_issues.push(error));

    let mut components = parse_components(
        &pack_path,
        &mut warnings,
        &mut blocking_issues,
        &mut unsupported_components,
    )?;
    parse_patches(
        &root.join("patches"),
        &components,
        &mut warnings,
        &mut blocking_issues,
        &mut unsupported_components,
    )?;

    let minecraft = components
        .iter()
        .find(|component| component.uid == "net.minecraft" && component.supported)
        .cloned();
    let loaders = components
        .iter()
        .filter(|component| {
            component.supported && matches!(component.kind.as_str(), "fabric" | "quilt" | "forge")
        })
        .collect::<Vec<_>>();
    if loaders.len() > 1 {
        blocking_issues.push(format!(
            "检测到多个受支持的加载器组件（{}）；LUMEN 单实例仅支持一个加载器",
            loaders
                .iter()
                .map(|component| format!("{} {}", component.name, component.version))
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    let (minecraft_version, mod_loader, mod_loader_version) = match minecraft {
        Some(component) => {
            let loader = loaders.first().copied();
            (
                component.version,
                loader
                    .map(|component| component.kind.clone())
                    .unwrap_or_else(|| "vanilla".to_string()),
                loader
                    .map(|component| component.version.clone())
                    .unwrap_or_default(),
            )
        }
        None => {
            blocking_issues.push("mmc-pack.json 缺少受支持的 net.minecraft 组件".to_string());
            (String::new(), "vanilla".to_string(), String::new())
        }
    };

    let (memory_mb, memory_source) = resolve_memory(&instance_cfg, &global_cfg, &mut warnings);
    let java_path = resolve_java_path(&instance_cfg, &global_cfg);
    if !java_path.trim().is_empty()
        && !Path::new(java_path.trim()).exists()
        && !Path::new(&java_path).join("bin").exists()
    {
        warnings.push(format!(
            "Prism 记录的 Java 路径当前不存在：{}；导入后可能需要重新选择",
            java_path
        ));
    }
    let jvm_args = resolve_jvm_args(&instance_cfg, &global_cfg);
    if !jvm_args.trim().is_empty() {
        warnings.push(format!(
            "已识别 Prism JVM 参数，但当前 LUMEN 启动模板不会自动应用：{jvm_args}"
        ));
    }
    if let Some(env) = resolve_env(&instance_cfg, &global_cfg) {
        if !env.trim().is_empty() && env.trim() != "{}" && env.trim() != "[]" {
            warnings
                .push("已识别 Prism 环境变量配置；当前 LUMEN 启动流程不会应用这些变量".to_string());
        }
    }
    for (key, label) in [
        ("WrapperCommand", "包装命令"),
        ("PreLaunchCommand", "启动前命令"),
        ("PostExitCommand", "退出后命令"),
    ] {
        if let Some(value) = effective_setting(key, &instance_cfg, &global_cfg, key) {
            if !value.trim().is_empty() {
                warnings.push(format!(
                    "已识别 Prism {label}，但当前 LUMEN 不会执行：{value}"
                ));
            }
        }
    }
    if let Some(minimum) = parse_int_setting(
        if setting_overridden(&instance_cfg, "OverrideMemory", "MaxMemAlloc") {
            instance_cfg.get("MinMemAlloc")
        } else {
            global_cfg.get("MinMemAlloc")
        },
    ) {
        if minimum > memory_mb {
            warnings.push(format!(
                "Prism MinMemAlloc={minimum} MB 大于映射后的最大内存 {memory_mb} MB，已忽略最小值"
            ));
        }
    }

    let mc_dir = root.join(GAME_SUBDIRECTORY);
    let dot_mc_dir = root.join(LEGACY_GAME_SUBDIRECTORY);
    let (game_root, game_subdirectory) = if dot_mc_dir.is_dir() && !mc_dir.is_dir() {
        (dot_mc_dir, LEGACY_GAME_SUBDIRECTORY)
    } else if mc_dir.is_dir() {
        (mc_dir, GAME_SUBDIRECTORY)
    } else if dot_mc_dir.is_dir() {
        (dot_mc_dir, LEGACY_GAME_SUBDIRECTORY)
    } else {
        blocking_issues.push(format!(
            "找不到游戏目录：实例中需要包含 {GAME_SUBDIRECTORY}/ 或 {LEGACY_GAME_SUBDIRECTORY}/"
        ));
        (root.join(GAME_SUBDIRECTORY), GAME_SUBDIRECTORY)
    };
    let game_root = if game_root.is_dir() {
        game_root
            .canonicalize()
            .unwrap_or_else(|_| game_root.clone())
    } else {
        root.join(game_subdirectory)
    };
    let stats = if game_root.is_dir() {
        scan_payload(&game_root)?
    } else {
        PayloadStats {
            file_count: 0,
            total_bytes: 0,
            mod_count: 0,
            world_count: 0,
            resource_pack_count: 0,
            shader_pack_count: 0,
            config_file_count: 0,
            unsafe_paths: Vec::new(),
        }
    };
    for path in &stats.unsafe_paths {
        blocking_issues.push(format!(
            "游戏目录中发现符号链接、目录联接或其他特殊文件，无法安全复制：{path}"
        ));
    }
    if stats.mod_count > 0 {
        warnings.push(format!(
            "检测到 {} 个原始 Mod 文件；导入后会保留并通过启动前元数据/兼容性检查，但不会显示为 Modrinth 可更新项目",
            stats.mod_count
        ));
    }

    for message in &blocking_issues {
        if message.contains("加载器") || message.contains("组件") || message.contains("NeoForge")
        {
            push_unique(&mut unsupported_components, message.clone());
        }
    }
    dedupe_strings(&mut warnings);
    dedupe_strings(&mut blocking_issues);
    dedupe_strings(&mut unsupported_components);
    components.sort_by(|left, right| left.uid.cmp(&right.uid));

    Ok(PrismInstancePreview {
        source_path: root.display().to_string(),
        source_kind,
        name,
        minecraft_version,
        mod_loader,
        mod_loader_version,
        memory_mb,
        memory_source,
        java_path,
        game_directory: game_root.display().to_string(),
        game_subdirectory: game_subdirectory.to_string(),
        jvm_args,
        components,
        unsupported_components,
        warnings,
        can_import: blocking_issues.is_empty(),
        blocking_issues,
        file_count: stats.file_count,
        total_bytes: stats.total_bytes,
        mod_count: stats.mod_count,
        world_count: stats.world_count,
        resource_pack_count: stats.resource_pack_count,
        shader_pack_count: stats.shader_pack_count,
        config_file_count: stats.config_file_count,
    })
}

fn parse_components(
    pack_path: &Path,
    warnings: &mut Vec<String>,
    blocking_issues: &mut Vec<String>,
    unsupported_components: &mut Vec<String>,
) -> Result<Vec<PrismComponentInfo>, String> {
    let bytes = read_limited(pack_path, MAX_CONFIG_BYTES)?;
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("解析 mmc-pack.json 失败：{error}"))?;
    let object = value
        .as_object()
        .ok_or_else(|| "mmc-pack.json 顶层必须是对象".to_string())?;
    let format_version = object
        .get("formatVersion")
        .and_then(Value::as_u64)
        .ok_or_else(|| "mmc-pack.json 缺少 formatVersion".to_string())?;
    if format_version != 1 {
        return Err(format!(
            "不支持的 mmc-pack.json 格式版本：{format_version}（仅支持 1）"
        ));
    }
    let raw_components = object
        .get("components")
        .and_then(Value::as_array)
        .ok_or_else(|| "mmc-pack.json 缺少 components 数组".to_string())?;
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for (index, component) in raw_components.iter().enumerate() {
        let Some(component_object) = component.as_object() else {
            blocking_issues.push(format!("mmc-pack.json 的 components[{index}] 不是对象"));
            continue;
        };
        let uid = component_object
            .get("uid")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("mmc-pack.json 的 components[{index}] 缺少 uid"))?
            .to_string();
        if !seen.insert(uid.clone()) {
            blocking_issues.push(format!("mmc-pack.json 包含重复组件：{uid}"));
            continue;
        }
        let version = component_object
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let cached_name = component_object
            .get("cachedName")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let dependency_only = component_object
            .get("dependencyOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let (kind, default_name, supported, message) =
            match uid.as_str() {
                "net.minecraft" => (
                    "minecraft",
                    "Minecraft",
                    !version.is_empty(),
                    if version.is_empty() {
                        Some("Minecraft 组件缺少版本".to_string())
                    } else {
                        None
                    },
                ),
                "net.fabricmc.fabric-loader" => (
                    "fabric",
                    "Fabric Loader",
                    !version.is_empty(),
                    if version.is_empty() {
                        Some("Fabric Loader 组件缺少版本".to_string())
                    } else {
                        None
                    },
                ),
                "org.quiltmc.quilt-loader" => (
                    "quilt",
                    "Quilt Loader",
                    !version.is_empty(),
                    if version.is_empty() {
                        Some("Quilt Loader 组件缺少版本".to_string())
                    } else {
                        None
                    },
                ),
                "net.minecraftforge" => (
                    "forge",
                    "Forge",
                    !version.is_empty(),
                    if version.is_empty() {
                        Some("Forge 组件缺少版本".to_string())
                    } else {
                        None
                    },
                ),
                "net.neoforged" => (
                    "unsupported",
                    "NeoForge",
                    false,
                    Some("暂不支持 NeoForge 组件；请等待 LUMEN 后续版本支持后再导入".to_string()),
                ),
                "com.mumfrey.liteloader" => (
                    "unsupported",
                    "LiteLoader",
                    false,
                    Some("暂不支持 LiteLoader 组件".to_string()),
                ),
                uid if dependency_only || is_known_dependency_component(uid) => (
                    "dependency",
                    uid,
                    true,
                    Some(format!(
                    "Prism 内部依赖组件 {uid} {version} 将由 LUMEN 官方元数据与加载器安装器重建"
                )),
                ),
                _ => (
                    "unsupported",
                    uid.as_str(),
                    false,
                    Some(format!(
                    "不支持 Prism 组件 {uid} {}；LUMEN 当前仅支持 Vanilla、Fabric、Quilt 与 Forge",
                    if version.is_empty() { "(无版本)" } else { &version }
                )),
                ),
            };
        let name = if cached_name.is_empty() {
            default_name.to_string()
        } else {
            cached_name
        };
        if let Some(message) = message {
            if supported && kind == "dependency" {
                warnings.push(message);
            } else {
                blocking_issues.push(message.clone());
                if !supported {
                    push_unique(unsupported_components, message);
                }
            }
        }
        result.push(PrismComponentInfo {
            uid,
            name,
            version,
            kind: kind.to_string(),
            supported,
            message: None,
        });
    }
    if let Some(minecraft) = result
        .iter()
        .find(|component| component.uid == "net.minecraft" && component.supported)
    {
        validate_minecraft_version(&minecraft.version)
            .into_iter()
            .for_each(|error| blocking_issues.push(error));
    }
    let minecraft_version = result
        .iter()
        .find(|component| component.uid == "net.minecraft")
        .map(|component| component.version.clone());
    if let Some(minecraft_version) = minecraft_version {
        for component in result
            .iter_mut()
            .filter(|component| component.uid == "net.minecraftforge")
        {
            component.version =
                strip_minecraft_forge_prefix(&component.version, Some(minecraft_version.as_str()));
        }
    }
    for component in result
        .iter()
        .filter(|component| component.supported && component.kind != "minecraft")
    {
        if component.kind == "dependency" {
            continue;
        }
        if let Err(error) = validate_loader_version(&component.version) {
            blocking_issues.push(format!(
                "{} 组件版本 {} 无效：{error}",
                component.name, component.version
            ));
        }
    }
    Ok(result)
}

fn strip_minecraft_forge_prefix(version: &str, minecraft: Option<&str>) -> String {
    let Some(minecraft) = minecraft else {
        return version.to_string();
    };
    version
        .strip_prefix(&format!("{minecraft}-"))
        .unwrap_or(version)
        .to_string()
}

fn parse_patches(
    patches_root: &Path,
    components: &[PrismComponentInfo],
    warnings: &mut Vec<String>,
    blocking_issues: &mut Vec<String>,
    unsupported_components: &mut Vec<String>,
) -> Result<(), String> {
    if !patches_root.exists() {
        return Ok(());
    }
    if !patches_root.is_dir() {
        blocking_issues.push("patches 路径存在但不是目录".to_string());
        return Ok(());
    }
    let mut entries = fs::read_dir(patches_root)
        .map_err(|error| format!("读取 patches 目录失败：{error}"))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("遍历 patches 目录失败：{error}"))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("读取 patches/{file_name} 信息失败：{error}"))?;
        if is_reparse_point(&metadata) || metadata.file_type().is_symlink() {
            blocking_issues.push(format!(
                "patches/{file_name} 是符号链接或目录联接，无法安全解析"
            ));
            continue;
        }
        if !metadata.is_file() || !file_name.to_ascii_lowercase().ends_with(".json") {
            warnings.push(format!(
                "patches/{file_name} 不是 Prism JSON 组件补丁，将不会复制"
            ));
            continue;
        }
        let bytes = read_limited(&path, MAX_CONFIG_BYTES)?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|error| format!("解析 patches/{file_name} 失败：{error}"))?;
        let object = value
            .as_object()
            .ok_or_else(|| format!("patches/{file_name} 顶层必须是对象"))?;
        let uid = object
            .get("uid")
            .or_else(|| object.get("fileId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| file_name.trim_end_matches(".json").to_string());
        let version = object
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();
        let custom_features = [
            "jarMods",
            "+jarMods",
            "mods",
            "+jvmArgs",
            "+agents",
            "+tweakers",
            "tweakers",
            "mainJar",
            "+minecraftArguments",
            "minecraftArguments",
            "+libraries",
            "-libraries",
        ]
        .into_iter()
        .filter(|key| {
            object
                .get(*key)
                .is_some_and(|value| !is_empty_json_value(value))
        })
        .collect::<Vec<_>>();
        if !custom_features.is_empty() {
            let message = format!(
                "patches/{file_name} 包含 LUMEN 无法复现的自定义组件字段：{}",
                custom_features.join(", ")
            );
            blocking_issues.push(message.clone());
            push_unique(unsupported_components, message);
            continue;
        }
        let known = components.iter().any(|component| component.uid == uid)
            || matches!(
                uid.as_str(),
                "net.minecraft"
                    | "net.minecraftforge"
                    | "net.fabricmc.fabric-loader"
                    | "org.quiltmc.quilt-loader"
                    | "org.lwjgl"
                    | "org.lwjgl3"
                    | "net.fabricmc.intermediary"
                    | "org.quiltmc.hashed"
            );
        if !known {
            let message = format!(
                "检测到不受支持的自定义组件补丁 patches/{file_name}（uid={uid}, version={version}）"
            );
            blocking_issues.push(message.clone());
            push_unique(unsupported_components, message);
            continue;
        }
        if let Some(component) = components.iter().find(|component| component.uid == uid) {
            if !version.is_empty() && !component.version.is_empty() && version != component.version
            {
                blocking_issues.push(format!(
                    "patches/{file_name} 的版本 {version} 与 mmc-pack.json 中的 {} 不一致",
                    component.version
                ));
                continue;
            }
        }
        warnings.push(format!(
            "发现本地组件补丁 patches/{file_name}（uid={uid}）；LUMEN 将使用官方元数据或对应 Loader 安装器重建该组件，不复制自定义补丁"
        ));
    }
    Ok(())
}

fn resolve_memory(
    instance: &HashMap<String, String>,
    global: &HashMap<String, String>,
    warnings: &mut Vec<String>,
) -> (u32, String) {
    let overridden = setting_overridden(instance, "OverrideMemory", "MaxMemAlloc");
    let (source_map, source_label) = if overridden {
        (instance, "instance")
    } else if global.contains_key("MaxMemAlloc") {
        (global, "global")
    } else {
        return (DEFAULT_MEMORY_MB, "default".to_string());
    };
    let parsed = parse_int_setting(source_map.get("MaxMemAlloc"))
        .or_else(|| parse_int_setting(source_map.get("MinMemAlloc")));
    let Some(raw) = parsed else {
        warnings.push("Prism 内存配置缺少有效数值，使用默认 4096 MB".to_string());
        return (DEFAULT_MEMORY_MB, "default".to_string());
    };
    let clamped = raw.clamp(MIN_MEMORY_MB, MAX_MEMORY_MB);
    if clamped != raw {
        warnings.push(format!(
            "Prism 最大内存 {raw} MB 超出 LUMEN 支持范围，已调整为 {clamped} MB"
        ));
    }
    (clamped, source_label.to_string())
}

fn resolve_java_path(
    instance: &HashMap<String, String>,
    global: &HashMap<String, String>,
) -> String {
    let overridden = setting_overridden(instance, "OverrideJavaLocation", "JavaPath");
    let source = if overridden { instance } else { global };
    source
        .get("JavaPath")
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn resolve_jvm_args(
    instance: &HashMap<String, String>,
    global: &HashMap<String, String>,
) -> String {
    let overridden = setting_overridden(instance, "OverrideJavaArgs", "JvmArgs");
    let source = if overridden { instance } else { global };
    source
        .get("JvmArgs")
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn resolve_env(
    instance: &HashMap<String, String>,
    global: &HashMap<String, String>,
) -> Option<String> {
    let overridden = setting_overridden(instance, "OverrideEnv", "Env");
    let source = if overridden { instance } else { global };
    source.get("Env").cloned()
}

fn effective_setting(
    key: &str,
    instance: &HashMap<String, String>,
    global: &HashMap<String, String>,
    override_key: &str,
) -> Option<String> {
    let overridden = setting_overridden(instance, override_key, key);
    if overridden {
        instance.get(key).cloned()
    } else {
        global.get(key).or_else(|| instance.get(key)).cloned()
    }
}

fn setting_overridden(
    instance: &HashMap<String, String>,
    override_key: &str,
    value_key: &str,
) -> bool {
    parse_bool_setting(instance.get(override_key))
        .unwrap_or_else(|| instance.contains_key(value_key))
}

fn parse_int_setting(value: Option<&String>) -> Option<u32> {
    value.and_then(|raw| raw.trim().parse::<u32>().ok().filter(|value| *value > 0))
}

fn parse_bool_setting(value: Option<&String>) -> Option<bool> {
    let normalized = value?.trim().to_ascii_lowercase();
    match normalized.as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

fn find_global_config(instance_root: &Path) -> Option<PathBuf> {
    let app_root = instance_root.parent()?.parent()?;
    ["prismlauncher.cfg", "multimc.cfg"]
        .into_iter()
        .map(|name| app_root.join(name))
        .find(|path| path.is_file())
}

fn parse_ini(path: &Path) -> Result<HashMap<String, String>, String> {
    let content = fs::read_to_string(path)
        .map_err(|error| format!("读取配置文件 {} 失败：{error}", path.display()))?;
    let mut values = HashMap::new();
    let mut include_section = true;
    for (index, raw_line) in content.lines().enumerate() {
        let line = raw_line.trim();
        if index == 0 {
            let line = line.trim_start_matches('\u{feff}');
            if line.is_empty() {
                continue;
            }
        }
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            include_section = line
                .trim_matches(['[', ']'])
                .eq_ignore_ascii_case("General");
            continue;
        }
        if !include_section {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        values.insert(key.trim().to_string(), decode_qsettings_value(value.trim()));
    }
    Ok(values)
}

fn decode_qsettings_value(raw: &str) -> String {
    let trimmed = raw.trim();
    let quoted = trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"');
    let inner = if quoted {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    let mut chars = inner.chars().peekable();
    let mut result = String::with_capacity(inner.len());
    while let Some(character) = chars.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        match chars.next() {
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some('t') => result.push('\t'),
            Some('"') => result.push('"'),
            Some('\\') => result.push('\\'),
            Some('x') => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    if let Some(next) = chars.peek().copied() {
                        if next.is_ascii_hexdigit() {
                            hex.push(next);
                            chars.next();
                        } else {
                            break;
                        }
                    }
                }
                if hex.len() == 4 {
                    if let Some(decoded) =
                        u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                    {
                        result.push(decoded);
                    } else {
                        result.push_str("\\x");
                        result.push_str(&hex);
                    }
                } else {
                    result.push_str("\\x");
                    result.push_str(&hex);
                }
            }
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}

fn scan_payload(root: &Path) -> Result<PayloadStats, String> {
    let mut file_count = 0_u64;
    let mut total_bytes = 0_u64;
    let mut config_file_count = 0_usize;
    let mut unsafe_paths = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(directory) = stack.pop() {
        for entry in fs::read_dir(&directory)
            .map_err(|error| format!("读取目录 {} 失败：{error}", directory.display()))?
        {
            let entry = entry.map_err(|error| format!("读取目录项失败：{error}"))?;
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)
                .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                unsafe_paths.push(relative);
                continue;
            }
            if metadata.is_dir() {
                stack.push(path);
            } else if metadata.is_file() {
                file_count = file_count.saturating_add(1);
                total_bytes = total_bytes.saturating_add(metadata.len());
                if relative == "config" || relative.starts_with("config/") {
                    config_file_count += 1;
                }
            } else {
                unsafe_paths.push(relative);
            }
        }
    }
    Ok(PayloadStats {
        file_count,
        total_bytes,
        mod_count: count_mods(&root.join("mods")),
        world_count: count_child_directories(&root.join("saves")),
        resource_pack_count: count_children(&root.join("resourcepacks")),
        shader_pack_count: count_children(&root.join("shaderpacks")),
        config_file_count,
        unsafe_paths,
    })
}

fn copy_game_payload(
    source: &Path,
    destination: &Path,
    app: &Option<AppHandle>,
    job_id: &str,
) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|error| format!("创建目标游戏目录失败：{error}"))?;
    let source = source
        .canonicalize()
        .map_err(|error| format!("无法解析源游戏目录：{error}"))?;
    let destination = destination
        .canonicalize()
        .unwrap_or_else(|_| destination.to_path_buf());
    if destination.starts_with(&source) || source.starts_with(&destination) {
        return Err("源实例目录与 LUMEN 目标实例目录发生重叠，拒绝复制".to_string());
    }
    let mut stack = vec![(source.clone(), PathBuf::new())];
    let mut copied_files = 0_u64;
    let mut copied_bytes = 0_u64;
    while let Some((directory, relative_dir)) = stack.pop() {
        let mut entries = fs::read_dir(&directory)
            .map_err(|error| format!("读取源目录 {} 失败：{error}", directory.display()))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("遍历源目录失败：{error}"))?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let relative = relative_dir.join(entry.file_name());
            let relative_text = relative.to_string_lossy().replace('\\', "/");
            if should_exclude_source_path(&relative_text) {
                continue;
            }
            let source_path = entry.path();
            let metadata = fs::symlink_metadata(&source_path)
                .map_err(|error| format!("读取 {} 失败：{error}", source_path.display()))?;
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                return Err(format!("源游戏目录包含符号链接或目录联接：{relative_text}"));
            }
            let destination_path = destination.join(&relative);
            if metadata.is_dir() {
                fs::create_dir_all(&destination_path).map_err(|error| {
                    format!("创建目录 {} 失败：{error}", destination_path.display())
                })?;
                stack.push((source_path, relative));
            } else if metadata.is_file() {
                if let Some(parent) = destination_path.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|error| format!("创建目录 {} 失败：{error}", parent.display()))?;
                }
                fs::copy(&source_path, &destination_path)
                    .map_err(|error| format!("复制文件 {relative_text} 失败：{error}"))?;
                copied_files += 1;
                copied_bytes = copied_bytes.saturating_add(metadata.len());
                if copied_files.is_multiple_of(128) {
                    emit_progress(
                        app.as_ref(),
                        job_id,
                        "copying",
                        &format!(
                            "正在复制实例文件… 已复制 {copied_files} 个文件（{:.1} MB）",
                            copied_bytes as f64 / 1_048_576.0
                        ),
                        20.0,
                        None,
                    );
                }
            } else {
                return Err(format!("源游戏目录包含不支持的特殊文件：{relative_text}"));
            }
        }
    }
    emit_progress(
        app.as_ref(),
        job_id,
        "copying",
        &format!(
            "实例文件复制完成：{copied_files} 个文件，{:.1} MB",
            copied_bytes as f64 / 1_048_576.0
        ),
        38.0,
        None,
    );
    Ok(())
}

fn should_exclude_source_path(relative: &str) -> bool {
    let normalized = relative.replace('\\', "/").to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "vanilla-installations.json"
            | ".lumen-modpack.json"
            | ".lumen-mod-state.json"
            | ".lumen-prism-import.json"
            | "modloaders"
            | ".lumen-staging"
            | "mods/.lumen-mod-state.json"
    ) || normalized.starts_with("modloaders/")
        || normalized.starts_with(".lumen-staging/")
}

fn count_mods(mods_dir: &Path) -> usize {
    fs::read_dir(mods_dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_file())
                && entry
                    .path()
                    .extension()
                    .and_then(|value| value.to_str())
                    .is_some_and(|extension| {
                        extension.eq_ignore_ascii_case("jar")
                            || extension.eq_ignore_ascii_case("disabled")
                    })
        })
        .count()
}

fn count_child_directories(path: &Path) -> usize {
    fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .count()
}

fn count_children(path: &Path) -> usize {
    fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_type()
                .is_ok_and(|kind| kind.is_file() || kind.is_dir())
        })
        .count()
}

fn validate_minecraft_version(version: &str) -> Option<String> {
    if version.is_empty()
        || version.chars().count() > 64
        || version
            .chars()
            .any(|character| character.is_control() || matches!(character, '/' | '\\'))
    {
        Some(format!("Minecraft 版本无效：{version}"))
    } else {
        None
    }
}

fn validate_loader_version(version: &str) -> Result<(), String> {
    if version.is_empty()
        || version.chars().count() > 64
        || version.chars().any(|character| {
            character.is_control()
                || !(character.is_ascii_alphanumeric()
                    || matches!(character, '.' | '-' | '_' | '+'))
        })
    {
        Err("版本为空、过长或包含不支持的字符".to_string())
    } else {
        Ok(())
    }
}

fn validate_imported_name(name: &str) -> Option<String> {
    let count = name.chars().count();
    if count == 0 || count > MAX_NAME_CHARS || name.chars().any(char::is_control) {
        Some(format!(
            "实例名称无效：需要 1–{MAX_NAME_CHARS} 个字符且不能包含控制字符"
        ))
    } else {
        None
    }
}

fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let metadata =
        fs::metadata(path).map_err(|error| format!("读取 {} 信息失败：{error}", path.display()))?;
    if metadata.len() > limit {
        return Err(format!("{} 超过大小限制（{} 字节）", path.display(), limit));
    }
    fs::read(path).map_err(|error| format!("读取 {} 失败：{error}", path.display()))
}

fn is_known_dependency_component(uid: &str) -> bool {
    matches!(
        uid,
        "org.lwjgl" | "org.lwjgl3" | "net.fabricmc.intermediary" | "org.quiltmc.hashed"
    )
}

fn is_empty_json_value(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(_) => false,
        Value::Number(_) => false,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(object) => object.is_empty(),
    }
}

fn push_unique(values: &mut Vec<String>, value: String) {
    if !values.contains(&value) {
        values.push(value);
    }
}

fn dedupe_strings(values: &mut Vec<String>) {
    let mut seen = HashSet::new();
    values.retain(|value| seen.insert(value.clone()));
}

fn new_import_job_id() -> String {
    format!(
        "prism-import-{}-{}",
        now_millis(),
        NEXT_IMPORT_ID.fetch_add(1, Ordering::Relaxed)
    )
}

fn emit_progress(
    app: Option<&AppHandle>,
    job_id: &str,
    stage: &str,
    message: &str,
    progress: f64,
    error: Option<String>,
) {
    if let Some(app) = app {
        let _ = app.emit(
            PRISM_IMPORT_PROGRESS_EVENT,
            PrismImportProgress {
                job_id: job_id.to_string(),
                stage: stage.to_string(),
                message: message.to_string(),
                progress,
                error,
                updated_at: now_millis(),
            },
        );
    }
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_reparse_point(_metadata: &fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

    struct TestRoot {
        path: PathBuf,
    }

    impl TestRoot {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "lumen-prism-{label}-{}-{}",
                std::process::id(),
                TEST_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[tokio::test]
    async fn prism_import_rejects_existing_runtime_operation_and_releases_after_drop() {
        let root = TestRoot::new("runtime-reservation");
        let instances = InstanceManager::new(root.path.clone());
        let vanilla = VanillaManager::new(root.path.clone());
        let fabric = FabricManager::new(root.path.clone());
        let forge = ForgeManager::new(root.path.clone());
        let java = JavaManager::new(root.path.clone());
        let game = GameManager::new(root.path.clone());
        let missing_source = root.path.join("missing-prism-instance");

        let held = game
            .reserve_runtime_operation("更新整合包")
            .expect("hold a conflicting runtime operation");
        let blocked = import_prism_instance_without_events(
            &instances,
            &vanilla,
            &fabric,
            &forge,
            &java,
            &game,
            &missing_source,
            None,
            false,
        )
        .await
        .unwrap_err();
        assert!(
            blocked.contains("暂时不能导入 Prism 实例"),
            "unexpected reservation error: {blocked}"
        );

        drop(held);
        let released = import_prism_instance_without_events(
            &instances,
            &vanilla,
            &fabric,
            &forge,
            &java,
            &game,
            &missing_source,
            None,
            false,
        )
        .await
        .unwrap_err();
        assert!(
            released.contains("目录不存在"),
            "import should proceed past the released reservation: {released}"
        );
    }
}
