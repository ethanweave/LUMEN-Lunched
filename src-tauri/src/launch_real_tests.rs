use crate::forge::ForgeManager;
use crate::game::{GameIdentity, GameLaunchSnapshot, GameManager};
use crate::instances::{InstanceInput, InstanceManager};
use crate::java::JavaManager;
use crate::modloaders::FabricManager;
use crate::modpacks::ModpackManager;
use crate::modrinth::ModrinthManager;
use crate::vanilla::VanillaManager;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const TEST_ACCESS_TOKEN: &str = "lumen-runtime-probe-token-never-log-7f2";

#[tokio::test(flavor = "multi_thread")]
#[ignore = "下载真实 Forge 与 Entity Culling 并启动 Minecraft"]
async fn installs_forge_and_mod_and_launches_real_minecraft() {
    let root = app_data_root();
    let instances = InstanceManager::new(root.clone());
    let vanilla = VanillaManager::new(root.clone());
    let forge = ForgeManager::new(root.clone());
    let modrinth = ModrinthManager::new();
    let java = JavaManager::new(root.clone());
    let game = GameManager::new(root);
    let state = instances.launcher_state().expect("launcher state");
    let existing = state
        .instances
        .iter()
        .find(|instance| {
            instance.name.starts_with("Forge 验收 ")
                && instance.mod_loader == "forge"
                && instance.minecraft_version == "1.21.1"
        })
        .map(|instance| {
            (
                instance.id.clone(),
                instance.name.clone(),
                instance.memory_mb,
            )
        });
    let id = if let Some((id, name, memory_mb)) = existing {
        if memory_mb != 0 {
            instances
                .update_instance(
                    id.clone(),
                    InstanceInput {
                        name,
                        minecraft_version: "1.21.1".into(),
                        memory_mb: 0,
                        java_path: String::new(),
                        mod_loader: "forge".into(),
                        mod_loader_version: "52.1.22".into(),
                    },
                )
                .expect("enable automatic memory for Forge verification");
        }
        id
    } else {
        instances
            .create_instance(InstanceInput {
                name: format!("Forge 验收 {}", std::process::id()),
                minecraft_version: "1.21.1".into(),
                memory_mb: 0,
                java_path: String::new(),
                mod_loader: "forge".into(),
                mod_loader_version: "52.1.22".into(),
            })
            .expect("create isolated Forge instance")
            .selected_instance_id
            .expect("selected Forge instance")
    };
    if !forge.loader_state(&instances, &id).unwrap().installed {
        let installed = forge
            .install_without_events(&instances, &vanilla, &java, &id, Some("52.1.22"))
            .await
            .expect("install Forge");
        assert_eq!(installed.loader_version, "52.1.22");
    }
    assert!(forge.loader_state(&instances, &id).unwrap().installed);
    let mods = modrinth
        .install_version_without_events(&instances, &id, "JUfHV6S2")
        .await
        .expect("install Forge Entity Culling");
    assert!(mods.installed.iter().any(|item| item.enabled));
    modrinth
        .prepare_launch(&instances, &id)
        .expect("validate Forge mods");
    game.launch_without_events(&instances, &java, &id, isolated_identity())
        .await
        .expect("launch Forge");
    assert_automatic_memory_log(&game);
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut verified = false;
    while Instant::now() < deadline {
        let snapshot = game.snapshot().expect("game snapshot");
        let logs = game.recent_logs();
        let combined = logs
            .iter()
            .map(|entry| entry.line.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!combined.contains(TEST_ACCESS_TOKEN));
        if terminal(&snapshot) {
            panic!("Forge exited early: {}\n{combined}", snapshot.status);
        }
        if combined.contains("forge")
            && combined.contains("entityculling")
            && combined.contains("loading")
        {
            verified = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let logs = game
        .recent_logs()
        .iter()
        .map(|entry| entry.line.clone())
        .collect::<Vec<_>>()
        .join("\n");
    if !verified {
        let _ = game.stop();
        panic!("Forge and Entity Culling loading not confirmed\n{logs}");
    }
    hold_running_game(&game, "Forge 1.21.1").await;
    assert!(game.stop().expect("stop Forge"));
    let stop_deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let snapshot = game.snapshot().expect("game snapshot");
        if terminal(&snapshot) {
            assert_eq!(snapshot.status, "stopped");
            assert!(snapshot.exit_code.is_some());
            assert!(snapshot.ended_at.is_some());
            break;
        }
        assert!(
            Instant::now() < stop_deadline,
            "Forge 1.21.1 停止超时：{}",
            snapshot.status
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let final_logs = game
        .recent_logs()
        .iter()
        .map(|entry| entry.line.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!final_logs.contains(TEST_ACCESS_TOKEN));
    assert!(final_logs.contains("Minecraft 进程已由用户停止"));
    println!("REAL FORGE AUTOMATIC MEMORY OK: {id}");
}

fn app_data_root() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("com.lumen.launcher")
}

fn isolated_identity() -> GameIdentity {
    GameIdentity {
        uuid: "0123456789abcdef0123456789abcdef".to_string(),
        name: "RuntimeProbe".to_string(),
        access_token: TEST_ACCESS_TOKEN.to_string(),
        xuid: "0".to_string(),
        user_type: "msa".to_string(),
        client_id: String::new(),
    }
}

fn terminal(snapshot: &GameLaunchSnapshot) -> bool {
    matches!(
        snapshot.status.as_str(),
        "normal_exit" | "abnormal_exit" | "stopped" | "failed"
    )
}

fn assert_automatic_memory_log(game: &GameManager) {
    let logs = game.recent_logs();
    let policy = logs
        .iter()
        .find(|entry| entry.line.starts_with("内存策略 · "))
        .unwrap_or_else(|| {
            panic!(
                "真实启动日志缺少内存策略记录：{}",
                logs.iter()
                    .map(|entry| entry.line.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        });
    assert!(
        policy.line.contains(" · Automatic · "),
        "真实启动没有使用自动内存策略：{}",
        policy.line
    );
    assert!(
        !policy.line.contains("Manual"),
        "自动实例不应标记为手动内存：{}",
        policy.line
    );
}

async fn hold_running_game(game: &GameManager, label: &str) {
    let hold_seconds = std::env::var("LUMEN_TEST_HOLD_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0)
        .min(180);
    if hold_seconds == 0 {
        return;
    }
    let snapshot = game.snapshot().expect("game snapshot");
    println!(
        "REAL LAUNCH HOLD: {label}, pid={:?}, seconds={hold_seconds}",
        snapshot.pid
    );
    let hold_deadline = Instant::now() + Duration::from_secs(hold_seconds);
    while Instant::now() < hold_deadline {
        let current = game.snapshot().expect("game snapshot");
        assert_eq!(
            current.status, "running",
            "{label} 在人工验收保持期间提前退出"
        );
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

async fn probe_instance(
    game: &GameManager,
    instances: &InstanceManager,
    java: &JavaManager,
    instance_id: &str,
    expected_version: &str,
    expected_java_major: u32,
    expect_automatic_memory: bool,
) {
    let snapshot = game
        .launch_without_events(instances, java, instance_id, isolated_identity())
        .await
        .unwrap_or_else(|error| panic!("启动 {expected_version} 失败：{error}"));
    assert_eq!(snapshot.version_id, expected_version);
    assert_eq!(snapshot.status, "running");
    assert!(snapshot.pid.is_some());
    if expect_automatic_memory {
        assert_automatic_memory_log(game);
    }

    let deadline = Instant::now() + Duration::from_secs(45);
    let mut saw_runtime_log = false;
    while Instant::now() < deadline {
        let current = game.snapshot().expect("game snapshot");
        if terminal(&current) {
            let logs = game
                .recent_logs()
                .iter()
                .map(|entry| format!("[{}] {}", entry.stream, entry.line))
                .collect::<Vec<_>>()
                .join("\n");
            panic!(
                "Minecraft {expected_version} 在验收等待期间提前结束：{} ({:?})\n{logs}",
                current.status, current.exit_code
            );
        }
        let logs = game.recent_logs();
        if logs
            .iter()
            .any(|entry| entry.stream != "launcher" && !entry.line.trim().is_empty())
        {
            saw_runtime_log = true;
            let combined = logs
                .iter()
                .map(|entry| entry.line.as_str())
                .collect::<String>();
            assert!(
                !combined.contains(TEST_ACCESS_TOKEN),
                "测试令牌不得出现在日志中"
            );
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        saw_runtime_log,
        "Minecraft {expected_version} 没有产出可读取的 stdout/stderr 日志"
    );

    let ready_logs = game.recent_logs();
    let joined = ready_logs
        .iter()
        .map(|entry| entry.line.to_lowercase())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        joined.contains("minecraft 进程已启动"),
        "日志缺少真实进程启动记录"
    );
    assert!(joined.contains("java 已就绪"), "日志缺少 Java 就绪记录");
    assert!(
        joined.contains(&format!("main {expected_java_major}")),
        "日志中的 Java 主版本与 Minecraft 要求不一致"
    );

    tokio::time::sleep(Duration::from_secs(4)).await;
    let still_running = game.snapshot().expect("game snapshot");
    assert_eq!(
        still_running.status, "running",
        "Minecraft {expected_version} 应保持运行，而不是启动后立即崩溃"
    );

    hold_running_game(game, &format!("Minecraft {expected_version}")).await;

    assert!(game.stop().expect("stop request"));
    let stop_deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let current = game.snapshot().expect("game snapshot");
        if terminal(&current) {
            assert_eq!(current.status, "stopped");
            assert!(current.exit_code.is_some());
            assert!(current.duration_ms.unwrap_or_default() > 0);
            assert!(current.ended_at.is_some());
            break;
        }
        assert!(
            Instant::now() < stop_deadline,
            "停止 Minecraft {expected_version} 超时：{}",
            current.status
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let final_logs = game.recent_logs();
    let combined = final_logs
        .iter()
        .map(|entry| entry.line.as_str())
        .collect::<String>();
    assert!(!combined.contains(TEST_ACCESS_TOKEN));
    assert!(combined.contains("Minecraft 进程已由用户停止"));
    if std::env::var_os("LUMEN_TEST_PRINT_LOGS").is_some() {
        for entry in &final_logs {
            println!("[{}/{}] {}", entry.stream, entry.sequence, entry.line);
        }
    }
    println!(
        "REAL LAUNCH OK: {expected_version}, pid={:?}, logs={}",
        snapshot.pid,
        final_logs.len()
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "真实安装并启动 Vanilla 1.21.1，验证自动内存 Resolver"]
async fn launches_real_vanilla_with_automatic_memory() {
    const MINECRAFT_VERSION: &str = "1.21.1";
    const INSTANCE_NAME: &str = "Vanilla 自动内存验收";
    let root = app_data_root();
    let instances = InstanceManager::new(root.clone());
    let vanilla = VanillaManager::new(root.clone());
    let java = JavaManager::new(root.clone());
    let game = GameManager::new(root);
    let input = InstanceInput {
        name: INSTANCE_NAME.to_string(),
        minecraft_version: MINECRAFT_VERSION.to_string(),
        memory_mb: 0,
        java_path: String::new(),
        mod_loader: "vanilla".to_string(),
        mod_loader_version: String::new(),
    };
    let state = instances.launcher_state().expect("launcher state");
    let instance_id = if let Some(existing) = state
        .instances
        .iter()
        .find(|instance| instance.name == INSTANCE_NAME)
    {
        instances
            .update_instance(existing.id.clone(), input)
            .expect("update Vanilla verification instance");
        existing.id.clone()
    } else {
        instances
            .create_instance(input)
            .expect("create Vanilla verification instance")
            .selected_instance_id
            .expect("new instance selected")
    };
    let instance = instances
        .resolve_instance(&instance_id)
        .expect("resolve Vanilla verification instance");
    let installed = vanilla
        .instance_state(&instance)
        .expect("Vanilla instance state")
        .installed_versions
        .iter()
        .any(|version| version.version_id == MINECRAFT_VERSION);
    if !installed {
        let result = vanilla
            .install_without_events(&instances, &instance_id, MINECRAFT_VERSION)
            .await
            .unwrap_or_else(|error| panic!("install Vanilla {MINECRAFT_VERSION}: {error}"));
        assert_eq!(result.version_id, MINECRAFT_VERSION);
    }
    probe_instance(
        &game,
        &instances,
        &java,
        &instance_id,
        MINECRAFT_VERSION,
        21,
        true,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "启动真实 Minecraft Java 进程；由主线程显式运行并准备 1.21.1 与 1.5.2 实例"]
async fn launches_real_modern_and_legacy_vanilla_instances() {
    let root = app_data_root();
    let instances = InstanceManager::new(root.clone());
    let java = JavaManager::new(root.clone());
    let game = GameManager::new(root);

    let state = instances.launcher_state().expect("launcher state");
    let modern_id = std::env::var("LUMEN_TEST_MODERN_INSTANCE_ID")
        .ok()
        .or_else(|| {
            state
                .instances
                .iter()
                .find(|instance| {
                    instance.id == "twilight-vale" && instance.minecraft_version == "1.21.1"
                })
                .or_else(|| {
                    state
                        .instances
                        .iter()
                        .find(|instance| instance.minecraft_version == "1.21.1")
                })
                .map(|instance| instance.id.clone())
        })
        .expect("缺少 1.21.1 验收入口实例");
    let legacy_id = std::env::var("LUMEN_TEST_LEGACY_INSTANCE_ID")
        .ok()
        .or_else(|| {
            state
                .instances
                .iter()
                .find(|instance| instance.minecraft_version == "1.5.2")
                .map(|instance| instance.id.clone())
        })
        .expect("缺少 1.5.2 旧版验证实例");
    assert!(
        instances
            .resolve_instance(&legacy_id)
            .is_ok_and(|instance| instance.minecraft_version == "1.5.2"),
        "缺少已安装的 1.5.2 旧版验证实例 {legacy_id}"
    );

    probe_instance(&game, &instances, &java, &modern_id, "1.21.1", 21, false).await;
    probe_instance(&game, &instances, &java, &legacy_id, "1.5.2", 8, false).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "真实下载 Fabric 与 Modrinth Sodium 并启动 Minecraft；由主线程显式运行"]
async fn installs_fabric_and_modrinth_mod_and_launches_real_minecraft() {
    const INSTANCE_NAME: &str = "Fabric 模组工坊";
    const MINECRAFT_VERSION: &str = "1.21.1";
    const FABRIC_VERSION: &str = "0.20.1";
    const SODIUM_VERSION_ID: &str = "P6SEPTir";
    const SODIUM_FILENAME: &str = "sodium-fabric-0.8.15+mc1.21.1.jar";
    const SODIUM_SHA1: &str = "b3010f80fdc0d2b152bdf8185a614b55a910a455";

    let root = app_data_root();
    let instances = InstanceManager::new(root.clone());
    let vanilla = VanillaManager::new(root.clone());
    let fabric = FabricManager::new(root.clone());
    let modrinth = ModrinthManager::new();
    let java = JavaManager::new(root.clone());
    let game = GameManager::new(root);

    let input = InstanceInput {
        name: INSTANCE_NAME.to_string(),
        minecraft_version: MINECRAFT_VERSION.to_string(),
        memory_mb: 4096,
        java_path: String::new(),
        mod_loader: "fabric".to_string(),
        mod_loader_version: String::new(),
    };
    let state = instances.launcher_state().expect("launcher state");
    let instance_id = if let Some(existing) = state
        .instances
        .iter()
        .find(|instance| instance.name == INSTANCE_NAME)
    {
        instances
            .update_instance(existing.id.clone(), input)
            .expect("update Fabric verification instance");
        existing.id.clone()
    } else {
        instances
            .create_instance(input)
            .expect("create Fabric verification instance")
            .selected_instance_id
            .expect("new instance selected")
    };

    let vanilla_result = vanilla
        .install_without_events(&instances, &instance_id, MINECRAFT_VERSION)
        .await
        .unwrap_or_else(|error| panic!("安装 Vanilla {MINECRAFT_VERSION} 失败：{error}"));
    assert_eq!(vanilla_result.version_id, MINECRAFT_VERSION);

    let fabric_result = fabric
        .install_without_events(&instances, &vanilla, &instance_id, Some(FABRIC_VERSION))
        .await
        .unwrap_or_else(|error| panic!("安装 Fabric {FABRIC_VERSION} 失败：{error}"));
    assert_eq!(fabric_result.loader_version, FABRIC_VERSION);
    assert!(fabric_result.main_class.contains("fabricmc"));

    let plan = modrinth
        .plan_install(&instances, &instance_id, SODIUM_VERSION_ID)
        .await
        .unwrap_or_else(|error| panic!("解析 Sodium 安装计划失败：{error}"));
    assert_eq!(plan.minecraft_version, MINECRAFT_VERSION);
    assert_eq!(plan.loader, "fabric");
    assert!(
        plan.items
            .iter()
            .any(|item| item.version_id == SODIUM_VERSION_ID),
        "安装计划缺少 Sodium 目标版本"
    );

    let mod_result = modrinth
        .install_version_without_events(&instances, &instance_id, SODIUM_VERSION_ID)
        .await
        .unwrap_or_else(|error| panic!("安装 Sodium 失败：{error}"));
    let sodium = mod_result
        .installed
        .iter()
        .find(|installed| installed.project_id == "AANobbMI")
        .expect("安装结果缺少 Sodium");
    assert_eq!(sodium.filename, SODIUM_FILENAME);
    assert_eq!(sodium.sha1, SODIUM_SHA1);
    assert!(sodium.enabled);
    let repeat_plan = modrinth
        .plan_install(&instances, &instance_id, SODIUM_VERSION_ID)
        .await
        .expect("重复安装计划");
    assert!(
        repeat_plan
            .items
            .iter()
            .any(|item| item.version_id == SODIUM_VERSION_ID && item.already_installed),
        "重复安装应复用已校验的本地 Mod 文件"
    );
    let repeated = modrinth
        .install_version_without_events(&instances, &instance_id, SODIUM_VERSION_ID)
        .await
        .expect("重复安装 Sodium");
    assert_eq!(
        repeated
            .installed
            .iter()
            .filter(|installed| installed.project_id == "AANobbMI")
            .count(),
        1
    );
    let mods_dir = std::path::Path::new(
        &instances
            .resolve_instance(&instance_id)
            .expect("verification instance")
            .instance_directory,
    )
    .join("game")
    .join("mods");
    let disabled_file = mods_dir.join(format!("{SODIUM_FILENAME}.disabled"));
    modrinth
        .set_enabled(&instances, &instance_id, "AANobbMI", false)
        .expect("disable Sodium");
    assert!(disabled_file.is_file());
    assert!(!mods_dir.join(SODIUM_FILENAME).exists());
    modrinth
        .set_enabled(&instances, &instance_id, "AANobbMI", true)
        .expect("enable Sodium");
    assert!(mods_dir.join(SODIUM_FILENAME).is_file());
    assert!(!disabled_file.exists());
    modrinth
        .prepare_launch(&instances, &instance_id)
        .expect("启动前模组校验");

    let snapshot = game
        .launch_without_events(&instances, &java, &instance_id, isolated_identity())
        .await
        .unwrap_or_else(|error| panic!("启动 Fabric Minecraft 失败：{error}"));
    assert_eq!(snapshot.version_id, MINECRAFT_VERSION);
    assert_eq!(snapshot.status, "running");

    let deadline = Instant::now() + Duration::from_secs(60);
    let mut verified_loading = false;
    while Instant::now() < deadline {
        let current = game.snapshot().expect("game snapshot");
        if terminal(&current) {
            let logs = game
                .recent_logs()
                .iter()
                .map(|entry| format!("[{}] {}", entry.stream, entry.line))
                .collect::<Vec<_>>()
                .join("\n");
            panic!(
                "Fabric Minecraft 提前结束：{} ({:?})\n{logs}",
                current.status, current.exit_code
            );
        }
        let logs = game.recent_logs();
        let combined = logs
            .iter()
            .map(|entry| entry.line.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        if combined.contains("fabric loader") && combined.contains("sodium") {
            verified_loading = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        verified_loading,
        "日志未确认 Fabric Loader 与 Sodium 实际加载"
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        game.snapshot().expect("game snapshot").status,
        "running",
        "加载 Fabric 与 Sodium 后游戏应保持运行"
    );
    assert!(game.stop().expect("stop game"));
    let stop_deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let current = game.snapshot().expect("game snapshot");
        if terminal(&current) {
            assert_eq!(current.status, "stopped");
            break;
        }
        assert!(Instant::now() < stop_deadline, "停止 Fabric Minecraft 超时");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let final_logs = game.recent_logs();
    let combined = final_logs
        .iter()
        .map(|entry| entry.line.as_str())
        .collect::<String>();
    assert!(!combined.contains(TEST_ACCESS_TOKEN));
    assert!(combined.to_lowercase().contains("fabric loader"));
    assert!(combined.to_lowercase().contains("sodium"));
    if std::env::var_os("LUMEN_TEST_PRINT_LOGS").is_some() {
        for entry in &final_logs {
            println!("[{}/{}] {}", entry.stream, entry.sequence, entry.line);
        }
    }
    println!(
        "REAL FABRIC MOD OK: {MINECRAFT_VERSION} / Fabric {FABRIC_VERSION} / Sodium {SODIUM_FILENAME}"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "启动已安装的 Modrinth 整合包并验证 Mod 加载；由主线程显式运行"]
async fn launches_real_installed_modpack_and_verifies_mod_loading() {
    const PROJECT_ID: &str = "nJ2Rn3SV";
    const PACK_VERSION: &str = "2.6";
    const LOADER_VERSION: &str = "0.16.7";

    let root = app_data_root();
    let instances = InstanceManager::new(root.clone());
    let modpacks = ModpackManager::new(root.clone());
    let modrinth = ModrinthManager::new();
    let java = JavaManager::new(root.clone());
    let game = GameManager::new(root);

    let pack = modpacks
        .list_installed_modpacks(&instances)
        .expect("list installed modpacks")
        .into_iter()
        .find(|pack| {
            pack.project_id.as_deref() == Some(PROJECT_ID) && pack.version_number == PACK_VERSION
        })
        .expect("缺少已更新的 FPS Modpack 2.6 验收实例");
    assert_eq!(pack.loader, "fabric");
    assert_eq!(pack.loader_version, LOADER_VERSION);
    assert_eq!(pack.minecraft_version, "1.21.1");
    let instance_id = pack.instance_id;
    let instance = instances
        .resolve_instance(&instance_id)
        .expect("resolve modpack instance");
    let mods_dir = std::path::Path::new(&instance.instance_directory)
        .join("game")
        .join("mods");
    let jar_count = std::fs::read_dir(&mods_dir)
        .expect("read modpack mods directory")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .path()
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|extension| extension.eq_ignore_ascii_case("jar"))
        })
        .count();
    assert_eq!(jar_count, 10, "FPS Modpack 2.6 应安装 10 个 Mod JAR");

    modrinth
        .prepare_launch(&instances, &instance_id)
        .expect("整合包启动前文件、依赖与兼容性门禁");
    let snapshot = game
        .launch_without_events(&instances, &java, &instance_id, isolated_identity())
        .await
        .unwrap_or_else(|error| panic!("启动 Modrinth 整合包失败：{error}"));
    assert_eq!(snapshot.version_id, "1.21.1");
    assert_eq!(snapshot.status, "running");

    let deadline = Instant::now() + Duration::from_secs(90);
    let mut verified_loading = false;
    while Instant::now() < deadline {
        let current = game.snapshot().expect("game snapshot");
        if terminal(&current) {
            let logs = game
                .recent_logs()
                .iter()
                .map(|entry| format!("[{}] {}", entry.stream, entry.line))
                .collect::<Vec<_>>()
                .join("\n");
            panic!(
                "Modrinth 整合包提前结束：{} ({:?})\n{logs}",
                current.status, current.exit_code
            );
        }
        let combined = game
            .recent_logs()
            .iter()
            .map(|entry| entry.line.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        if combined.contains("fabric loader 0.16.7")
            && combined.contains("sodium")
            && combined.contains("immediatelyfast")
        {
            verified_loading = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        verified_loading,
        "日志未确认 Fabric Loader 0.16.7 与整合包 Mod 实际加载"
    );
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(
        game.snapshot().expect("game snapshot").status,
        "running",
        "加载整合包 Mod 后游戏应保持运行"
    );
    assert!(game.stop().expect("stop game"));
    let stop_deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let current = game.snapshot().expect("game snapshot");
        if terminal(&current) {
            assert_eq!(current.status, "stopped");
            break;
        }
        assert!(Instant::now() < stop_deadline, "停止整合包 Minecraft 超时");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let final_logs = game.recent_logs();
    let combined = final_logs
        .iter()
        .map(|entry| entry.line.as_str())
        .collect::<String>();
    assert!(!combined.contains(TEST_ACCESS_TOKEN));
    assert!(combined.to_lowercase().contains("fabric loader 0.16.7"));
    assert!(combined.to_lowercase().contains("sodium"));
    assert!(combined.to_lowercase().contains("immediatelyfast"));
    if std::env::var_os("LUMEN_TEST_PRINT_LOGS").is_some() {
        for entry in &final_logs {
            println!("[{}/{}] {}", entry.stream, entry.sequence, entry.line);
        }
    }
    println!(
        "REAL MODPACK OK: {PROJECT_ID} {PACK_VERSION} / Fabric {LOADER_VERSION} / {jar_count} mods"
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "真实下载 Quilt Loader 并启动 Minecraft；由主线程显式运行"]
async fn installs_quilt_loader_and_launches_real_minecraft() {
    const INSTANCE_NAME: &str = "Quilt 模组工坊";
    const MINECRAFT_VERSION: &str = "1.21.1";
    const QUILT_VERSION: &str = "0.20.0-beta.9";

    let root = app_data_root();
    let instances = InstanceManager::new(root.clone());
    let vanilla = VanillaManager::new(root.clone());
    let fabric = FabricManager::new(root.clone());
    let java = JavaManager::new(root.clone());
    let game = GameManager::new(root);

    let input = InstanceInput {
        name: INSTANCE_NAME.to_string(),
        minecraft_version: MINECRAFT_VERSION.to_string(),
        memory_mb: 4096,
        java_path: String::new(),
        mod_loader: "quilt".to_string(),
        mod_loader_version: String::new(),
    };
    let state = instances.launcher_state().expect("launcher state");
    let instance_id = if let Some(existing) = state
        .instances
        .iter()
        .find(|instance| instance.name == INSTANCE_NAME)
    {
        instances
            .update_instance(existing.id.clone(), input)
            .expect("update Quilt verification instance");
        existing.id.clone()
    } else {
        instances
            .create_instance(input)
            .expect("create Quilt verification instance")
            .selected_instance_id
            .expect("new instance selected")
    };

    vanilla
        .install_without_events(&instances, &instance_id, MINECRAFT_VERSION)
        .await
        .unwrap_or_else(|error| panic!("安装 Vanilla {MINECRAFT_VERSION} 失败：{error}"));
    let quilt_result = fabric
        .install_without_events(&instances, &vanilla, &instance_id, Some(QUILT_VERSION))
        .await
        .unwrap_or_else(|error| panic!("安装 Quilt {QUILT_VERSION} 失败：{error}"));
    assert_eq!(quilt_result.loader_version, QUILT_VERSION);
    assert!(quilt_result.main_class.contains("quiltmc"));
    let loader_state = fabric
        .loader_state(&instances, &instance_id)
        .expect("Quilt loader state");
    assert!(loader_state.installed);
    assert_eq!(
        loader_state.installed_version.as_deref(),
        Some(QUILT_VERSION)
    );

    let snapshot = game
        .launch_without_events(&instances, &java, &instance_id, isolated_identity())
        .await
        .unwrap_or_else(|error| panic!("启动 Quilt Minecraft 失败：{error}"));
    assert_eq!(snapshot.version_id, MINECRAFT_VERSION);
    assert_eq!(snapshot.status, "running");

    let deadline = Instant::now() + Duration::from_secs(60);
    let mut verified_loading = false;
    while Instant::now() < deadline {
        let current = game.snapshot().expect("game snapshot");
        if terminal(&current) {
            let logs = game
                .recent_logs()
                .iter()
                .map(|entry| format!("[{}] {}", entry.stream, entry.line))
                .collect::<Vec<_>>()
                .join("\n");
            panic!(
                "Quilt Minecraft 提前结束：{} ({:?})\n{logs}",
                current.status, current.exit_code
            );
        }
        let combined = game
            .recent_logs()
            .iter()
            .map(|entry| entry.line.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        if combined.contains("quilt") && combined.contains(QUILT_VERSION) {
            verified_loading = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(verified_loading, "日志未确认 Quilt Loader 实际加载");
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        game.snapshot().expect("game snapshot").status,
        "running",
        "加载 Quilt 后游戏应保持运行"
    );
    assert!(game.stop().expect("stop game"));
    let stop_deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let current = game.snapshot().expect("game snapshot");
        if terminal(&current) {
            assert_eq!(current.status, "stopped");
            break;
        }
        assert!(Instant::now() < stop_deadline, "停止 Quilt Minecraft 超时");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    println!("REAL QUILT OK: {MINECRAFT_VERSION} / Quilt {QUILT_VERSION}");
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "访问真实 Modrinth API；由主线程显式运行"]
async fn quilt_searches_real_modrinth_fabric_compatible_mods() {
    let root = app_data_root();
    let instances = InstanceManager::new(root);
    let modrinth = ModrinthManager::new();
    let state = instances.launcher_state().expect("launcher state");
    let quilt = state
        .instances
        .iter()
        .find(|instance| {
            instance.mod_loader == "quilt"
                && instance.minecraft_version == "1.21.1"
                && !instance.mod_loader_version.is_empty()
        })
        .expect("缺少已验证的 Quilt 1.21.1 实例");

    let result = modrinth
        .search(&instances, &quilt.id, "Sodium", 0, 12)
        .await
        .expect("Quilt Modrinth 搜索");
    assert!(
        result.hits.iter().any(|hit| hit.project_id == "AANobbMI"),
        "Quilt 搜索应覆盖 Fabric 兼容的 Sodium 项目"
    );
    let versions = modrinth
        .versions(&instances, &quilt.id, "AANobbMI")
        .await
        .expect("Quilt 兼容版本列表");
    assert!(
        versions.iter().any(|version| version.id == "P6SEPTir"),
        "Quilt 版本列表应包含 Sodium 1.21.1 Fabric 文件"
    );
    let project = modrinth
        .project("AANobbMI")
        .await
        .expect("Modrinth 项目详情");
    assert!(project.follows > 0, "项目详情应映射真实 followers");
    assert!(
        !project.date_modified.is_empty(),
        "项目详情应映射真实更新时间"
    );
    println!(
        "REAL MODRINTH QUILT SEARCH OK: hits={}, sodium_versions={}, followers={}",
        result.hits.len(),
        versions.len(),
        project.follows
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "从 Mojang 官方清单下载 Java 21 Runtime；由主线程显式运行"]
async fn installs_real_mojang_java_runtime_and_restores_it() {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let root = std::env::temp_dir().join(format!(
        "lumen-real-java-runtime-21-{}-{nonce}",
        std::process::id()
    ));
    let manager = JavaManager::new(root.clone());
    let initial = manager
        .start_install(None, 21)
        .expect("start real Java Runtime install");
    let mut final_job = None;
    let deadline = Instant::now() + Duration::from_secs(600);
    while Instant::now() < deadline {
        if let Some(job) = manager.current_install_job() {
            if matches!(job.stage.as_str(), "completed" | "failed" | "cancelled") {
                final_job = Some(job);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let final_job = final_job.expect("real Java Runtime install timed out");
    assert_eq!(
        final_job.stage, "completed",
        "real Java Runtime install failed: {:?}",
        final_job.error
    );
    assert_eq!(final_job.job_id, initial.job_id);
    assert_eq!(final_job.downloaded_bytes, final_job.total_bytes);
    assert!(final_job.total_bytes > 10 * 1024 * 1024);

    let installed = manager
        .list_runtimes()
        .expect("list real runtimes")
        .into_iter()
        .find(|runtime| {
            runtime.managed
                && runtime.provider == "mojang"
                && runtime.component == "java-runtime-delta"
                && runtime.major_version == 21
                && runtime.available
        })
        .expect("installed Mojang Java 21 runtime should be available");
    assert_eq!(installed.source, "managed");
    assert!(installed.executable.is_file());
    assert!(installed.error.is_none());
    let metadata = std::fs::read_to_string(
        installed
            .executable
            .parent()
            .and_then(std::path::Path::parent)
            .unwrap()
            .join("lumen-runtime.json"),
    )
    .expect("runtime metadata");
    let metadata: serde_json::Value = serde_json::from_str(&metadata).expect("metadata JSON");
    assert_eq!(metadata["provider"], "mojang");
    assert_eq!(metadata["component"], "java-runtime-delta");
    assert_eq!(metadata["majorVersion"], 21);
    assert_eq!(metadata["manifestSha1"].as_str().map(str::len), Some(40));

    let restarted = JavaManager::new(root.clone());
    let restored = restarted
        .list_runtimes()
        .expect("restored runtime list")
        .into_iter()
        .find(|runtime| runtime.executable == installed.executable)
        .expect("installed runtime should remain after restart");
    assert!(restored.available);
    assert_eq!(restored.provider, "mojang");
    assert_eq!(restored.major_version, 21);
    assert_eq!(
        final_job.stage, "completed",
        "completed job must not be reported as cancelled"
    );

    let target_root = installed
        .executable
        .parent()
        .and_then(std::path::Path::parent)
        .unwrap();
    let metadata_modified = std::fs::metadata(target_root.join("lumen-runtime.json"))
        .and_then(|metadata| metadata.modified())
        .expect("metadata modified time");
    let repeat = restarted
        .start_install(None, 21)
        .expect("repeat Java Runtime install");
    let repeat_deadline = Instant::now() + Duration::from_secs(20);
    let repeat_job = loop {
        if let Some(job) = restarted.current_install_job() {
            if job.job_id == repeat.job_id
                && matches!(job.stage.as_str(), "completed" | "failed" | "cancelled")
            {
                break job;
            }
        }
        assert!(Instant::now() < repeat_deadline, "repeat install timed out");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(repeat_job.stage, "completed", "{:?}", repeat_job.error);
    assert_eq!(
        repeat_job.total_bytes, 0,
        "verified installed runtime should be reused without network downloads"
    );
    assert_eq!(
        std::fs::metadata(target_root.join("lumen-runtime.json"))
            .and_then(|metadata| metadata.modified())
            .expect("reused metadata modified time"),
        metadata_modified,
        "reused runtime files must not be rewritten"
    );

    println!(
        "REAL MOJANG JAVA RUNTIME OK: {} / {} bytes",
        installed.executable.display(),
        final_job.total_bytes
    );
    if std::env::var_os("LUMEN_TEST_KEEP_JAVA_RUNTIME").is_none() {
        let _ = std::fs::remove_dir_all(root);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "真实取消 Mojang Java Runtime 下载并验证临时目录清理；由主线程显式运行"]
async fn cancels_real_mojang_java_runtime_download_and_cleans_staging() {
    let root = std::env::temp_dir().join(format!("lumen-real-java-cancel-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let manager = JavaManager::new(root.clone());
    let initial = manager
        .start_install(None, 8)
        .expect("start cancellable Java Runtime install");
    let deadline = Instant::now() + Duration::from_secs(120);
    let mut requested = false;
    let mut final_job = None;
    while Instant::now() < deadline {
        let Some(job) = manager.current_install_job() else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        if matches!(job.stage.as_str(), "failed" | "cancelled" | "completed") {
            final_job = Some(job);
            break;
        }
        if !requested && job.stage == "downloading" && job.downloaded_bytes > 0 {
            let next = manager
                .cancel_install(None, &initial.job_id)
                .expect("cancel real Java Runtime download");
            assert_eq!(next.stage, "cancelling");
            requested = true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let final_job = final_job.expect("cancel verification timed out");
    assert!(
        requested,
        "download never reached a cancellable progress state"
    );
    assert_eq!(
        final_job.stage, "cancelled",
        "unexpected final stage: {} ({:?})",
        final_job.stage, final_job.error
    );
    let managed_root = root.join("shared").join("java");
    let leftovers = std::fs::read_dir(&managed_root)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".java-install-")
                })
                .count()
        })
        .unwrap_or(0);
    assert_eq!(leftovers, 0, "cancelled install left staging directories");
    assert!(!managed_root.join("mojang-jre-legacy-win-x64").exists());
    println!(
        "REAL JAVA RUNTIME CANCEL OK: downloaded={} bytes",
        final_job.downloaded_bytes
    );
    let _ = std::fs::remove_dir_all(root);
}
