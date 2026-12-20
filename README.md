# LUMEN Launcher

一个面向 Windows 11 的全新 Minecraft 启动器，使用 **Rust + Tauri 2 + React + TypeScript + Tailwind CSS** 构建。

目标不是复刻传统启动器，而是把“选择世界并出发”做成一件足够安静、清晰、有期待感的事。

当前版本：**0.8.0 · Forge Edition**。在现有实例、Vanilla、Fabric / Quilt、Modrinth 模组与整合包功能之上，加入 Forge 版本查询、官方安装器集成和启动支持。

## 当前交付

0.8.0 已在 Windows 上使用 Minecraft 1.21.1、Forge 52.1.22 和 Modrinth Entity Culling 验证安装与真实 Java 进程加载。测试使用隔离的测试身份，尚未验证正版账号进入世界。Vanilla 1.21.1 / 1.5.2、Fabric 和 Quilt 的真实启动回归通过。

- **主页**：全屏本地方块世界场景、动态视差、产品理念、当前实例、Microsoft 账号状态与悬浮启动栏
- **Modrinth 整合包浏览**：真实搜索、详情、版本与发布类型筛选；支持 Fabric / Quilt / Forge，NeoForge 整合包仍会被明确阻止
- **整合包安装与持久化**：下载并校验 `.mrpack`，严格解析 `modrinth.index.json`，按 `overrides` / `client-overrides` 优先级准备配置、Mod、资源包，创建独立实例并保存 `.lumen-modpack.json`
- **整合包更新与保护**：检查 Modrinth 更新，先暂存并备份 `saves`、`options.txt` 与受管文件；保留用户存档、自定义文件和已修改配置，再原子提交受管文件与 Loader 升级
- **本地导入与实例导出**：导入本地 `.mrpack`；Vanilla / Fabric / Quilt / Forge 实例可导出为 `.mrpack`，Modrinth 来源 Mod 写入清单，其余配置与自定义文件写入 overrides，并排除存档、日志与运行库
- **整合包启动门禁**：逐文件校验整合包拥有的 `mods/*.jar`，与 Modrinth 模组状态共同检查重复文件、哈希、依赖与兼容性；损坏或不完整时拒绝启动
- **Fabric / Quilt Loader**：从官方 Meta 获取兼容版本，合并 Vanilla 与 Loader profile，下载并 SHA-1 校验 Maven 依赖，生成独立 `launch.json`
- **Forge**：从官方 Maven 查询版本，校验并运行官方客户端安装器，合并继承的启动配置并复用共享 Libraries；使用现有 Java 和进程管理
- **Modrinth 模组生态**：按当前实例的 Minecraft 版本与加载器搜索、查看详情与兼容版本；解析必需依赖、版本冲突与不兼容声明
- **Mod 完整性管理**：逐文件校验 SHA-1、SHA-512 与大小，检查 JAR 内 `fabric.mod.json` / `quilt.mod.json` / `META-INF/mods.toml` 约束；支持启用、禁用、删除与重复安装复用
- **启动前 Mod 门禁**：拒绝损坏文件、未跟踪 JAR、缺失依赖、依赖版本冲突、不兼容 Mod 与尚未安装的 Loader；校验通过后才允许启动
- **真实 Vanilla 启动**：从已安装并校验的版本 JSON 生成 Java / Minecraft 启动参数，由 Rust 启动真实 Java 进程
- **Java 环境管理**：检测版本、主版本、架构、Vendor 与可执行路径；优先读取版本 JSON 的 `javaVersion.majorVersion`
- **独立 Java Runtime**：缺少合适运行时时，从 Eclipse Adoptium 自动下载 Windows x64 Temurin JRE，SHA-256 校验、安全解压、实测后复用
- **启动前完整性门禁**：启动前重新校验客户端 JAR、Libraries、Assets、旧版 Resources、原生库与安装记录；不完整或损坏时拒绝启动
- **数据驱动启动规则**：支持旧版 `minecraftArguments` 与新版 `arguments.jvm` / `arguments.game`、规则与常见占位符，不为特定版本硬编码参数
- **Microsoft 身份接入**：使用当前活动账号的 Minecraft Access Token、UUID、用户名、XUID 与 `userType=msa` 启动；不提供离线账号或假 Token 回退
- **异步进程监控**：实时捕获 stdout / stderr、PID、启动时间、退出码与运行时长；区分运行、用户停止、正常退出、异常退出与启动失败
- **实时日志**：后台保留当前会话最近日志并通过事件推送；对 Access Token 和旧版 Session 参数精确脱敏，并兼容 Windows 代码页日志解码
- **运行时界面**：主页底部启动栏、真实阶段进度、实时日志控制台、收起窗口但保持游戏运行、显式停止、退出结果与重新启动
- **Microsoft 真实认证**：优先使用 Authorization Code Flow + PKCE 与系统浏览器一键登录，localhost 回调自动完成 Token 交换；保留 Device Code Flow 备用，并继续复用 Xbox Live、XSTS、Minecraft Services、游戏所有权与 Profile 链路
- **凭据安全**：Refresh Token 仅保存到 Windows 凭据管理器；JSON、日志与错误消息不写入 Token 或完整认证参数
- **实例管理**：每个实例拥有独立目录与 `instance.json`，支持创建、删除、重命名、切换、Minecraft 版本、内存与自定义 Java 路径
- **Vanilla 下载**：Mojang 官方 Version Manifest、正式版/快照版/历史版本筛选搜索、继承关系、系统规则、原生库、Assets、SHA-1、并发、重试、取消与共享缓存
- **探索精选**：保留编辑精选、分类筛选、搜索、愿望单收藏与空状态；真实下载与安装请前往整合包或模组页面
- **设置**：账号管理、动态背景、界面动效、默认内存分配、启动器偏好、恢复默认与系统信息
- **桌面集成**：无边框自定义标题栏、最小化/最大化/关闭、单实例保护、本地字体与静态视觉资源

## 界面预览

![LUMEN Launcher 0.7.0 整合包实例主页](docs/preview-modpacks-home.png)

主页 · 0.7.0 在保留既有视觉基线的基础上，将整合包实例、Fabric 版本与持久化状态接入主页和底部启动栏。

![Modrinth 整合包搜索与筛选](docs/preview-modpacks-browse.png)

整合包浏览 · 搜索、Fabric / Quilt 筛选、Minecraft 版本过滤与真实 Modrinth 结果。

![已安装整合包、更新状态与导出入口](docs/preview-modpacks-installed.png)

整合包管理 · 已安装实例、来源、文件体积、更新状态、导出入口与本地导入标识。

![LUMEN Launcher 0.6.0 Fabric 实例主页](docs/preview-mods-home.png)

0.6.0 模组管理基线 · Fabric / Quilt Loader 与 Modrinth 模组浏览、安装和启停。

![Modrinth 兼容模组浏览](docs/preview-mods-browse.png)

Modrinth 浏览 · 搜索与结果严格绑定当前实例的 Minecraft 版本和加载器，并展示真实下载量、分类与安装状态。

![已安装 Mod 管理](docs/preview-mods-installed.png)

Mod 管理 · 展示真实文件名、版本、安装日期与 SHA-1，支持启用、禁用、删除和重新校验。

![Quilt 实例创建](docs/preview-create-quilt.png)

实例创建 · Vanilla、Fabric、Quilt 三条路径共享实例配置；Loader 版本可选择，实际安装状态与期望配置分开校验。

![未登录时拒绝启动](docs/preview-runtime-signed-out.png)

真实启动命令在未登录 Microsoft 账号时明确拒绝，不创建假状态或假日志。

![运行时与实时日志界面预览](docs/preview-runtime-running.png)

运行中界面状态预览（使用隔离事件夹具验证视觉效果，不代表真实 Microsoft 账号登录结果）。

![正常退出界面预览](docs/preview-runtime-exit.png)

正常退出界面状态预览（使用隔离事件夹具验证视觉效果）。

![LUMEN Launcher Vanilla 版本安装](docs/preview-vanilla.png)

## 真实 Vanilla 启动流程

```text
读取实例与 selected version
  → 检查 vanilla-installations.json 对应记录
  → 校验客户端 JAR / Libraries / Assets / Resources / Natives
  → Fabric / Quilt / Forge 实例校验 Loader launch.json 与已启用 Mod
  → 解析 resolved version JSON、规则、继承结果与 asset index
  → 判断 javaVersion.majorVersion 并检测/安装合适 Java
  → 验证当前 Microsoft 账号并取得短期 Minecraft 启动身份
  → 生成 JVM 参数、Classpath、Native 路径与游戏参数
  → Rust 异步启动 Java，隐藏 Java 控制台但显示 Minecraft 窗口
  → 实时读取 stdout / stderr、推送日志并监控退出状态
```

## Fabric、Quilt、Forge 与 Modrinth

### Loader 安装与实例集成

- 新建或编辑实例时可选择 Vanilla、Fabric、Quilt 或 Forge；实例配置持久化 `modLoader` 与期望的 `modLoaderVersion`。
- “Loader 是否已安装”与“配置了什么版本”分开判断。后端会验证 `game/modloaders/<loader>/<version>/launch.json` 与 `profile.json` 真实存在且可解析，前端不会把期望版本误当作已安装版本。
- Fabric 使用官方 Meta v2，Quilt 使用官方 Meta v3；Loader profile 与 Vanilla resolved JSON 合并后保存到实例自己的游戏目录，不修改共享 Vanilla 元数据。
- Profile 中的 Maven 依赖来自受信任主机，逐文件计算 SHA-1；若 Meta profile 未提供哈希，则读取对应 Maven `.sha1` 侧车文件后校验。
- 安装 Loader 时若当前实例尚未安装对应 Minecraft 基础版本，会先复用 Vanilla 下载引擎完成安装；公共 Libraries 与 Assets 继续跨实例共享。
- 启动时按实例 Loader 类型读取对应的 `launch.json`，保留 Vanilla 实例原有启动路径。`launch.json` 缺失、损坏或与实例版本不匹配时拒绝启动。

### Modrinth 搜索、依赖与文件管理

- Modrinth 搜索和版本列表始终绑定当前实例的 Minecraft 版本与加载器；Quilt 实例同时考虑 Quilt 与 Fabric 兼容生态。
- 项目详情、兼容版本、发布类型、文件大小、SHA-1 与 SHA-512 均由真实 Modrinth v2 API 获取，不使用模拟项目或占位下载结果。
- 安装前先生成计划：递归解析 `required` 依赖、处理指定版本与可选版本、检测循环依赖、重复文件名、缺失依赖、版本冲突与 `incompatible` 声明。
- 不兼容当前 Minecraft / Loader、缺少依赖或与已启用 Mod 冲突时会明确报错，不会静默安装或跳过校验。
- 下载先进入实例 `mods/` 下的临时暂存目录；大小、SHA-1、SHA-512 全部匹配后，才原子提交 JAR 与 `.lumen-mod-state.json`。
- 除 Modrinth 依赖元数据外，还会检查 JAR 内的 `depends` / `breaks` 等兼容性约束；同一 Mod 重复安装时复用已校验文件，不产生重复 JAR。
- 已安装 Mod 可启用、禁用或删除。禁用通过 `.jar.disabled` 完成；被其他启用 Mod 依赖的项目不能被直接禁用或删除，启动前也会再次检查依赖关系。
- 启动前会枚举实例 `mods/` 中全部活动 JAR：未跟踪文件、禁用记录却仍存在活动 JAR、哈希不符、损坏或缺少依赖都会阻止启动。

## 整合包管理

### Modrinth 整合包与 `.mrpack`

- 整合包搜索、详情与版本列表来自真实 Modrinth v2 API，支持 Fabric / Quilt / Forge 与 Minecraft 版本筛选；NeoForge 整合包会在检查或安装前明确拒绝。
- `.mrpack` 必须包含格式版本 1 的 `modrinth.index.json`；严格校验项目类型、Minecraft / Loader 依赖、下载 URL 白名单、文件大小与 SHA-1 / SHA-512。
- 归档路径会拒绝绝对路径、`..`、反斜杠逃逸、Windows 保留名、尾随点/空格、重复大小写路径、符号链接、异常文件数量与解压体积，避免路径穿越和 ZIP 炸弹。
- 下载先进入共享 `shared/modpacks` 缓存与任务暂存目录；全部哈希通过后才创建独立实例并原子提交 `mods`、资源包、配置和 `.lumen-modpack.json`。失败会删除新实例并恢复之前选中的实例。
- 客户端支持的文件按 `env.client` 筛选，`overrides` 与 `client-overrides` 按规范优先级合并；`server-overrides` 与仅服务端文件不会写入客户端实例。
- 自动配置 Minecraft、Fabric / Quilt / Forge 与实例；基础 Vanilla 文件、公共 Libraries 和 Assets 继续复用共享缓存。

### 更新、备份与导入导出

- 更新检查只选择同一 Minecraft 版本、同一 Loader 类型且兼容当前实例的 Modrinth 版本；允许 Loader 版本升级，跨 Minecraft 或跨 Loader 的更新会要求创建新实例。
- 更新前把 `saves`、`options.txt`、旧状态与待替换文件写入 `instances/<id>/backups/modpack-<timestamp>/`；失败时回滚已提交文件。
- 未修改的受管文件按目标版本更新；用户修改过的受管文件、自定义文件和 `saves` / `logs` 不会被覆盖或重新创建，冲突项会在结果警告中列出。
- 任意现有 Vanilla / Fabric / Quilt / Forge 实例都可导出为 `.mrpack`：来自 Modrinth 且未修改的 Mod 写入清单，其余 Mod、配置、资源包与自定义文件写入 overrides；`saves`、日志、版本、Loader、Libraries 与 Runtime 会被排除。
- 本地 `.mrpack` 导入与导出包重新导入都会创建新实例，校验归档和全部下载文件后保存状态；本地导入实例保留“无 Modrinth 更新源”标识，但可继续导出。
- 整合包启动前由 `ModrinthManager::prepare_launch` 统一检查整合包拥有的活动 JAR：文件哈希、大小、JAR 内加载器约束、依赖关系与重复文件名全部通过后，才允许继续账号与 Java 启动流程。

## Java 要求与自动管理

- 版本 JSON 的 `javaVersion.majorVersion` 是权威要求；旧版本 JSON 缺少该字段时，再根据版本号与发布时间回退推断。
- 实例配置中的自定义 Java 路径优先；支持 `java.exe`、Java Home 目录或 `JAVA_HOME` 风格路径，但版本低于要求时拒绝启动。
- 未配置自定义路径时，依次检查自管理 Runtime、`JAVA_HOME`、`PATH` 与常见系统目录。
- 缺少匹配版本时，通过官方 Adoptium API 获取 JRE：Windows x64、Hotspot、Eclipse Temurin，并校验 API 返回的 SHA-256。
- Runtime 安装到 `%APPDATA%\com.lumen.launcher\shared\java\temurin-<major>-win-x64`；已有且探测通过时直接复用。
- Java 探测使用 `-XshowSettings:properties -version`，同时支持 Java 8 与 Java 9+ 的输出格式，并拒绝 32 位或非 Windows x64 Runtime。
- Tauri 提供 `get_java_runtimes` 与 `install_java_runtime` 用于查看和准备独立 Runtime；正常启动流程会在需要时自动完成这一过程。

### 启动计划与兼容性

- 只启动 `instance.minecraftVersion` 对应的已安装记录；未安装、安装状态损坏或任一文件哈希不匹配时拒绝启动。
- 复用已有 Metadata / 安装计划能力重建 Classpath，排除仅用于 Native 的 classifier JAR，并包含客户端 JAR。
- 新版读取 `arguments.jvm` 与 `arguments.game`，旧版读取 `minecraftArguments`；规则支持操作系统、架构与 `features` 条件。
- 支持 `auth_player_name`、`auth_uuid`、`auth_access_token`、`auth_xuid`、`auth_session`、`user_type`、`version_name`、`version_type`、`game_directory`、`assets_root`、`game_assets`、`assets_index_name`、`natives_directory`、`launcher_name`、`launcher_version`、`classpath` 等占位符。
- `map_to_resources` / 旧版虚拟资源使用实例 `game/resources`；现代版本使用共享 Assets 目录。
- 启动前会补齐版本 JSON 中 `logging.client` 指定的官方日志配置，校验后注入 `-Dlog4j.configurationFile=...`。
- 实例 `memoryMb` 映射为 `-Xmx`，同时设置合理的初始堆参数；JVM 参数不会重复添加已由版本 JSON 定义的 Classpath 或 Native 路径。

### 进程与日志安全

- 使用 Rust 与 Tokio 异步启动和监控 Java 子进程，不阻塞 React 界面。
- 同一时间只允许一个启动中或运行中的游戏进程；重复启动会被拒绝。
- 状态包括 `validating`、`preparing_java`、`preparing`、`starting`、`running`、`stopping`、`normal_exit`、`abnormal_exit`、`stopped`、`failed`。
- 实时日志保留在后台内存环形缓冲区并推送给前端；界面可自动跟随、手动回看、清空当前显示或复制文本。
- Access Token、旧版拼接 Session 与完整启动参数不进入日志、错误、快照或前端事件；日志写入前会按当前会话密钥精确替换。
- Windows 下非 UTF-8 子进程输出按系统 ANSI 代码页回退解码，避免 Java 8 的本地化日志乱码。
- 关闭/收起启动窗口不会结束游戏；只有显式点击“停止游戏”或进程自行退出才会结束本次生命周期。

## Microsoft 应用配置

普通用户不再需要在界面中填写 Client ID。发行构建把 LUMEN 自有的公开 Microsoft 应用标识编译进程序，点击登录即可直接进入系统浏览器授权。

构建发行版前，需要在 Microsoft Entra 管理中心注册 LUMEN 自己的应用：

官方入口：

- [Microsoft Azure 门户 · 应用注册](https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade)
- [Microsoft Entra 管理中心](https://entra.microsoft.com/)
- [Microsoft Learn · 注册应用快速入门](https://learn.microsoft.com/entra/identity-platform/quickstart-register-app)
- [Microsoft Learn · localhost 回环重定向 URI 规则](https://learn.microsoft.com/entra/identity-platform/reply-url#localhost-exceptions)

最简配置步骤：

1. 在 Azure 门户或 Microsoft Entra 管理中心进入“应用注册”，选择“新注册”，为 LUMEN 新建应用。
2. 在“支持的账户类型”中选择**仅个人 Microsoft 账户**，或**任何组织目录中的账户和个人 Microsoft 账户**；当前授权端点固定为 `consumers`，真实验收使用个人 Microsoft 账号。
3. 打开“身份验证” → “添加平台” → “移动和桌面应用程序”，添加自定义重定向 URI `http://localhost/callback`。Microsoft 对 localhost 回环地址忽略运行时的动态端口。
4. 在“身份验证” → “高级设置”中将 **允许公共客户端流** 设为“是”，不要创建或内置 Client Secret。
5. LUMEN 的 OAuth 请求会使用 `XboxLive.signin` 与 `offline_access`。若 Entra 门户的常规委托权限列表不显示 `XboxLive.signin`，不要把其他应用的权限或 Client ID 复制进来；应按 <https://aka.ms/AppRegInfo> 的当前指引核对应用注册状态，并在第 6 步提交应用审核。
6. 进入 Mojang / Minecraft 官方审核页面提交 LUMEN 自有 Client ID：<https://aka.ms/mce-reviewappid>，官方应用注册说明入口为 <https://aka.ms/AppRegInfo>。
7. 在发行构建环境中设置 LUMEN 自有应用的 GUID：

```powershell
$env:LUMEN_MICROSOFT_CLIENT_ID="<LUMEN 自有应用 GUID>"
pnpm tauri build --no-bundle
```

Client ID 是公开标识，不是密码。构建脚本会监听该环境变量变化，并通过 `option_env!` 嵌入二进制。读取优先级为：

1. 运行时环境变量 `LUMEN_MICROSOFT_CLIENT_ID`（开发覆盖）
2. 编译时内置的 LUMEN Client ID
3. 旧版 `%APPDATA%\com.lumen.launcher\accounts\oauth-config.json`（仅为兼容旧开发构建保留）

当前认证测试构建已使用 LUMEN 自有 Client ID `f9f983dc-c679-4528-b2ea-76230e429351` 编译，并确认该 GUID 嵌入 Release 二进制。Entra 应用配置为仅个人 Microsoft 账户、公共客户端/本机平台、重定向 URI `http://localhost/callback`、允许公共客户端流，且没有 Client Secret。未传入该环境变量的普通构建仍会在发起网络请求前明确提示“构建尚未内置 Client ID”；不得使用其他启动器的 Client ID 代替。

Entra 注册成功只代表 OAuth、Xbox Live 与 XSTS 前置条件具备。真实账号测试已通过 Microsoft 网页授权、localhost 回调、Token 交换、Xbox Live 与 XSTS，随后在 Minecraft Services `authentication/login_with_xbox` 阶段收到 403。Minecraft 官方[Java Edition Game Service API Review or Application Process](https://help.minecraft.net/hc/en-us/articles/16254801392141-New-Java-Edition-Game-Service-API-Review-or-Application-Process)要求新应用通过 <https://aka.ms/mce-reviewappid> 人工加入允许列表；在审核通过前，LUMEN 会明确显示“Minecraft Services 身份认证阶段失败”，不会借用其他启动器的 Client ID，也不会绕过该限制。

## 认证流程与安全

```text
Microsoft Authorization Code Flow + PKCE（系统浏览器）
  → localhost 回调与 state / PKCE 校验
  → Microsoft Token Endpoint
  → Xbox Live User Authentication
  → XSTS Authorization（校验 uhs 一致并读取 XUID）
  → Minecraft Services login_with_xbox
  → Minecraft Store Entitlements
  → Minecraft Profile（UUID、用户名、皮肤、披风）
```

- 点击登录后创建一次性 S256 PKCE challenge，自动打开系统默认浏览器，并等待本地回环回调。
- 回调只监听 `127.0.0.1` 与可用时的 `::1` 系统分配端口；重定向地址为 `http://localhost:{port}/callback`。只接受 GET、校验 Host、state、重复参数和 `code`/`error` 冲突。
- 授权码默认 10 分钟有效；浏览器结果页在 Token 交换、Xbox/Minecraft 链路与凭据保存结束后才返回明确成功或失败，不回显授权码、state、verifier 或 Token。
- 回环服务启动失败、用户拒绝、等待超时、网络错误、授权码交换失败和取消都会清理监听器、流程和 PKCE verifier，并可在 UI 内重试或切换至 Device Code Flow。
- Device Code Flow 作为备用方案完整保留，仍由 `oauth2` crate 处理设备码、轮询、`slow_down`、拒绝与过期。
- Xbox Live 与 XSTS 请求显式携带 `x-xbl-contract-version: 1` 和 JSON `Accept` 头，并校验两阶段用户标识一致。
- 用户在浏览器中完成 Microsoft 授权；LUMEN 不处理密码，也不内嵌浏览器登录表单。
- “打开登录页面”只打开当前流程由 Microsoft 返回并记录的官方地址，域名受白名单校验。
- Refresh Token 由 `keyring` 写入 Windows 凭据管理器，服务名为 `com.lumen.launcher.microsoft`，用户名使用 Minecraft UUID。
- `accounts.json` 只保存 UUID、用户名、皮肤/披风 URL、时间戳与当前账号选择，不包含 Access Token、Refresh Token、Device Code、Authorization Code、state 或 PKCE verifier。
- Minecraft Access Token、PKCE verifier 与 XUID 只存在进程内存会话中；错误消息不包含 Token、Authorization Header、Refresh Token、Device Code 或授权码。
- 启动时若会话临近过期，会先通过已有刷新链路取得新 Access Token，再转换为一次性 `GameIdentity` 传入启动器。
- 账号刷新、切换、登录保存与退出通过异步操作锁串行执行；启动器采用单实例保护，避免多进程竞态。

启动恢复时会读取本地账号元数据并尝试刷新当前账号。`invalid_grant` 等永久失效会标记为“需要重新登录”；临时网络或服务端错误保留账号并允许重试。切换账号失败时保留切换前的活动账号。

## 技术栈

| 层 | 选型 |
| --- | --- |
| 桌面容器 | Tauri 2 + single-instance plugin + dialog plugin |
| 原生后端 | Rust + Tokio 异步进程/IO |
| 前端 | React 19 + TypeScript 5 |
| 样式 | Tailwind CSS 4 |
| 构建 | Vite 7 |
| 图标 | Lucide React |
| 字体 | Manrope Variable、Noto Sans SC Variable（Fontsource 本地打包） |
| OAuth / 凭据 / 浏览器 | oauth2 5、Windows Credential Manager（keyring 3）、open 5 |
| Java Runtime | Eclipse Adoptium Temurin JRE（按需下载，不随安装包分发） |
| 模组加载器 | Fabric Meta v2、Quilt Meta v3（按需下载，不随安装包分发） |
| 模组与整合包生态 | Modrinth API v2（Mod 搜索、项目、版本、文件与整合包） |

## 运行与构建

环境要求：Node.js 20+、pnpm、Rust stable、Windows 11 WebView2 Runtime，以及 Tauri 官方文档列出的 Windows C++ 构建工具。系统无需预装 Java；LUMEN 可以自动安装。

```powershell
pnpm install
pnpm tauri dev
```

仅预览前端：

```powershell
pnpm dev
```

生产构建：

```powershell
pnpm tauri build
```

构建产物位于 `src-tauri/target/release/`。`outputs/` 中提供实际启动验证过的 Windows x64 便携版本与压缩包；便携目录内需保持 `lumen-launcher.exe` 与 `WebView2Loader.dll` 位于同一文件夹。

## 测试与验证

```powershell
pnpm build
cargo test --manifest-path src-tauri\Cargo.toml
pnpm tauri build --no-bundle
```

真实进程测试需要网络、本机 Java 与对应 Minecraft 数据，默认不会随单元测试执行。可由主线程显式运行：

```powershell
cargo test --manifest-path src-tauri\Cargo.toml `
  launch_real_tests::launches_real_modern_and_legacy_vanilla_instances `
  -- --ignored --nocapture

cargo test --manifest-path src-tauri\Cargo.toml `
  launch_real_tests::installs_fabric_and_modrinth_mod_and_launches_real_minecraft `
  -- --ignored --nocapture

cargo test --manifest-path src-tauri\Cargo.toml `
  launch_real_tests::launches_real_installed_modpack_and_verifies_mod_loading `
  -- --ignored --nocapture

cargo test --manifest-path src-tauri\Cargo.toml `
  launch_real_tests::installs_quilt_loader_and_launches_real_minecraft `
  -- --ignored --nocapture

cargo test --manifest-path src-tauri\Cargo.toml `
  launch_real_tests::quilt_searches_real_modrinth_fabric_compatible_mods `
  -- --ignored --nocapture
```

当前验证结果：

- 前端 TypeScript 检查与 Vite 生产构建通过。
- Rust 默认测试覆盖实例、Vanilla 下载、OAuth 与凭据安全、Java、启动参数、Loader profile、Modrinth 兼容性、依赖计划、JAR 完整性、启停与删除规则。
- 浏览器 PKCE 专项测试覆盖授权 URL、S256 challenge、localhost 回调解析、CSRF state 校验、重复参数拒绝、用户拒绝授权、等待超时、快速取消、系统浏览器打开失败重试、Token 交换失败不落盘，以及从回调到 Xbox Live → XSTS → Minecraft 所有权 → Profile → 凭据保存的完整模拟链路。
- 整合包单元测试覆盖 `.mrpack` 清单与归档安全、路径穿越/ZIP 炸弹/符号链接、`overrides` 优先级、更新备份、受保护路径、修改冲突、回滚、导出、本地重新导入与状态恢复。
- Modrinth 真实整合包链路：安装 FPS Modpack 2.5（Minecraft 1.21.1 / Fabric 0.16.3 / 10 个 Mod），逐文件校验 SHA-1、SHA-512 与大小；检查并更新到 2.6（Fabric 0.16.7），验证旧 Mod 清理、新文件哈希、更新备份，以及存档、`options.txt`、已修改配置与自定义文件全部保留。
- 真实 `.mrpack` 往返：将更新后的实例导出，确认 10 个 Mod 进入清单、自定义配置进入 overrides、存档被排除；重新导入为独立实例并校验全部文件，重启应用后两个实例、版本、Loader 与选中状态均恢复。
- 整合包真实启动：先通过启动前 JAR/依赖/兼容性门禁，再启动 FPS Modpack 2.6；游戏日志确认 `Fabric Loader 0.16.7`、Sodium 与 ImmediatelyFast 实际加载，进程保持运行并正常停止。
- Fabric 真实链路：安装 Minecraft 1.21.1 与 Fabric Loader 0.20.1，从 Modrinth 安装 Sodium 0.8.15+mc1.21.1 并验证 SHA-1；重复安装复用本地文件，禁用/启用后重新校验通过。
- Fabric 真实启动：游戏日志确认 `Loading Minecraft 1.21.1 with Fabric Loader 0.20.1`、`sodium 0.8.15+mc1.21.1`、Sodium 配置加载与显卡探测，进程保持运行并由管理器正常停止。
- Quilt 真实链路：安装 Minecraft 1.21.1 与 Quilt Loader 0.20.0-beta.9，验证 profile 与 Maven 依赖校验、真实启动日志和进程生命周期；真实 Modrinth 搜索同时返回 Fabric 兼容的 Sodium 项目与 1.21.1 版本，并正确映射项目详情字段。
- 已从 Eclipse Adoptium 实际下载、SHA-256 校验并探测 Java 8（`1.8.0_514`）与 Java 21（`21.0.13.1`）独立 JRE。
- 已完整安装并重新校验 Minecraft 1.21.1 与 1.5.2，实际启动两个 Vanilla Java 进程并捕获游戏输出、LWJGL 初始化日志和 PID，随后由进程管理器停止。
- 前端事件夹具验证了下载、Loader 安装、Mod 安装、启动日志与退出状态交互；生产命令不包含测试身份或假 Token。

**真实账号验收说明**：已使用 LUMEN 自有 Client ID 和真实 Microsoft 账号验证 Authorization Code Flow + PKCE、localhost 回调、Token 交换、Xbox Live 与 XSTS；Minecraft Services 在身份认证阶段返回 403。按 Mojang 官方说明，新增第三方启动器应用必须完成人工审核和允许列表配置，因此当前阻塞是外部应用授权，不是 Microsoft OAuth。失败路径未保存账号元数据或 Refresh Token，也未声称取得 Minecraft Profile、通过所有权验证或启动正版游戏。审核通过后应重新执行完整验收。

## 实例、Java 与下载数据

Windows 默认数据目录为 `%APPDATA%\com.lumen.launcher\`：

```text
accounts/
  accounts.json                          # 公开账号元数据与活动账号，不含 Token
  oauth-config.json                      # 旧开发构建兼容配置，普通用户无需创建
instances/<实例 ID>/instance.json
instances/<实例 ID>/game/{saves,mods,config}
instances/<实例 ID>/game/versions/<版本>/   # client JAR、resolved JSON、natives
instances/<实例 ID>/game/vanilla-installations.json
instances/<实例 ID>/game/modloaders/<loader>/<version>/
  launch.json                              # 合并后的 Loader 启动配置
  profile.json                             # 官方 Loader profile
instances/<实例 ID>/game/.lumen-modpack.json  # 整合包来源、受管文件与哈希
instances/<实例 ID>/backups/modpack-<时间>/   # 更新前存档、配置与旧状态备份
instances/<实例 ID>/game/mods/
  *.jar / *.jar.disabled                   # 已校验的活动或禁用 Mod
  .lumen-mod-state.json                    # Mod 哈希、版本与依赖记录
shared/java/temurin-<major>-win-x64/     # 按需下载的独立 Java Runtime
shared/modpacks/                          # 按哈希缓存的 .mrpack 与已校验文件
shared/vanilla/{manifest,versions,libraries,assets,clients}/
launcher-state.json
```

Refresh Token 不在上述明文目录中，仅保存在 Windows 凭据管理器。首次启动会创建「暮光山谷」「霜脊雪原」「赤岩原野」三个种子实例；全部删除后不会再次自动生成。开发验收额外创建了 `1.5.2` 的「旧版验证世界」，而「暮光山谷」保留 `1.21.1` 安装。

Vanilla 下载需要访问 Mojang 官方服务；Loader 安装需要访问 Fabric / Quilt Meta 或 Forge Maven，Forge 安装器还会下载并运行其处理程序。模组与整合包功能需要访问 Modrinth API 与 CDN。清单与已验证文件会缓存到本机。Loader 依赖存入共享 Libraries，Mod JAR 与配置保持实例隔离。

## 交互说明

- 左侧导航切换主页、实例、模组、整合包、下载、设置
- 标题栏、主页账号卡与设置页共用真实账号状态；点击标题栏账号入口跳转设置
- 设置页点击登录后自动打开系统浏览器并完成网页授权；等待页显示倒计时、重新打开浏览器与取消入口，失败时可重试或切换 Device Code Flow
- 实例页支持新建、编辑、删除与切换；底部启动栏实时同步当前实例
- 点击“启动游戏”会执行真实校验、Java 准备与进程启动；已运行时可从启动栏重新打开日志窗口
- 启动窗口显示真实阶段、PID、耗时、退出码和实时日志；`Esc` 或关闭按钮只收起窗口，不会终止游戏
- “停止游戏”向当前 Java 进程发送终止请求并等待退出收尾，防止重复启动
- 下载页默认为“官方版本”，可搜索并安装 Vanilla、重新校验/修复安装
- 模组页按当前实例的 Minecraft 版本与 Loader 浏览 Modrinth；安装 Loader 后可搜索、查看详情、选择兼容版本并确认依赖计划
- 已安装 Mod 页支持启用、禁用和删除；缺少依赖、文件损坏或存在冲突时展示后端返回的明确错误
- 整合包页支持真实 Modrinth 搜索、Loader / Minecraft 筛选、详情与版本选择、安装进度与取消；已安装页可检查更新、查看备份结果、打开实例和导出 `.mrpack`
- “导入 .mrpack”使用系统文件选择器；导出使用系统保存对话框，冲突路径会给出明确错误
- “探索精选”仍为编辑内容预览；真实下载与安装请使用整合包或模组页面
- 设置页的“动态场景背景”“界面过渡动效”会立即生效并记住选择
- 快捷键：`Ctrl+1` 主页、`Ctrl+2` 实例、`Ctrl+3` 下载、`Ctrl+4` 或 `Ctrl+,` 设置、`Ctrl+5` 模组、`Ctrl+6` 整合包；模态弹窗打开时不会切换后台导航

## Tauri 命令

| 模块 | 命令 |
| --- | --- |
| 系统 | `get_system_info` |
| 实例 | `get_launcher_state`、`create_instance`、`update_instance`、`rename_instance`、`delete_instance`、`select_instance` |
| Vanilla | `get_vanilla_manifest`、`get_vanilla_install_state`、`install_vanilla_version`、`cancel_vanilla_install` |
| Loader | `list_fabric_loaders`、`list_quilt_loaders`、`list_forge_loaders`、`get_mod_loader_state`、`install_fabric_loader`、`install_forge_loader` |
| Modrinth | `search_modrinth_mods`、`get_modrinth_project`、`get_modrinth_versions`、`list_installed_mods`、`plan_modrinth_install`、`install_modrinth_version`、`set_mod_enabled`、`delete_installed_mod` |
| 整合包 | `search_modrinth_modpacks`、`get_modrinth_modpack`、`get_modrinth_modpack_versions`、`inspect_modrinth_modpack_version`、`install_modrinth_modpack`、`inspect_modpack_archive`、`import_modpack_archive`、`list_installed_modpacks`、`get_instance_modpack`、`check_modpack_updates`、`update_modpack`、`export_modpack`、`cancel_modpack_operation` |
| Java | `get_java_runtimes`、`install_java_runtime` |
| 启动 | `get_game_state`、`get_game_logs`、`launch_instance`、`stop_game_process` |
| 账号 | `get_account_state`、`restore_microsoft_session`、`get_microsoft_oauth_config`、`set_microsoft_client_id`（兼容/开发）、`start_microsoft_browser_login`、`complete_microsoft_browser_login`、`start_microsoft_device_login`、`complete_microsoft_device_login`、`cancel_microsoft_login`、`cancel_microsoft_device_login`、`open_microsoft_login_page`、`switch_microsoft_account`、`logout_microsoft_account` |

### 事件

| 事件 | 载荷 | 用途 |
| --- | --- | --- |
| `microsoft-auth-progress` | `AuthProgressEvent` | 浏览器 PKCE / Device Code 与 Xbox、Minecraft 认证阶段进度 |
| `vanilla-install-progress` | `InstallJobSnapshot` | Vanilla 下载、校验与解压进度 |
| `fabric-install-progress` | `FabricInstallSnapshot` | Fabric / Quilt Meta、依赖下载与校验进度 |
| `mod-install-progress` | `ModInstallSnapshot` | Modrinth 依赖计划、下载、哈希校验与提交进度 |
| `modpack-progress` | `ModpackInstallSnapshot` | 整合包安装、导入、更新、导出、取消与完成进度 |
| `game-launch-progress` | `GameLaunchSnapshot` | 启动阶段、PID、退出状态与耗时 |
| `game-log` | `GameLogEntry` | 实时 stdout / stderr / launcher 日志 |

现有 capabilities 已覆盖所需事件监听/取消监听、窗口控制与 `.mrpack` 文件打开/保存对话框权限。

## 目录

```text
src/
  components/                 桌面壳、页面、账号/下载/启动窗口与日志控制台
  lib/accountApi.ts           Microsoft 账号 Tauri 调用与进度事件
  lib/gameApi.ts              启动、日志、停止与游戏事件调用层
  lib/instanceApi.ts          Rust 实例命令调用层
  lib/modApi.ts               Loader、Modrinth、Mod 管理与进度事件调用层
  lib/modpackApi.ts           整合包搜索、安装、更新、导入导出调用层
  lib/vanillaApi.ts           Vanilla 下载调用与事件层
  accountPresentation.ts      账号状态与展示映射
  instancePresentation.ts     实例视觉映射与本地化展示
  App.tsx                     全局状态、启动桥接、导航与偏好
  index.css                   Tailwind 主题、动效与日志控制台样式
public/art/                   本地场景画面与站点图标
art-source/                   Three.js 程序化场景生成源码
docs/                         实机与 UI 状态预览截图
src-tauri/
  src/lib.rs                  命令注册、状态管理与 Tauri 入口
  src/instances.rs            实例仓库、独立目录与 JSON 持久化
  src/accounts/               OAuth、localhost 回调、Xbox/XSTS/Minecraft、凭据存储与启动身份
  src/vanilla/                Manifest、解析、规则、并发下载、校验与缓存
  src/modloaders.rs           Fabric / Quilt Meta、profile 合并、依赖校验与状态检测
  src/forge.rs                Forge 版本查询、官方安装器与实例配置
  src/modrinth.rs             Modrinth API、依赖解析、JAR 校验、安装与启停管理
  src/modpacks.rs             整合包 API、mrpack 解析、安装、更新、备份、导入导出
  src/java.rs                 Java 探测、版本要求、Temurin 下载与 Runtime 管理
  src/game.rs                 完整性门禁、启动参数、进程监控与日志
  src/launch_real_tests.rs    仅 cfg(test) 的真实 Vanilla / Fabric+Mod / Modpack / Quilt 启动验收
  capabilities/               主窗口权限
  icons/                      桌面图标与源 SVG
  tauri.conf.json             窗口、构建与打包配置
```

## 当前边界

本版本包含本地实例管理、Vanilla 下载、Microsoft 账号认证、Java 管理、游戏启动与日志监控、Fabric / Quilt / Forge、Modrinth 模组与整合包管理。当前尚未实现：

- NeoForge、CurseForge 与其他第三方加载器 / 生态
- 跨 Minecraft 版本或跨 Loader 的原地整合包迁移；此类更新会要求创建新实例
- 整合包自动备份的一键恢复 UI、云端整合包同步或服务端整合包管理
- Modrinth 账号、收藏同步、自动更新检查或服务端 Mod 管理
- 离线账号或自定义认证服务器
- 密码登录、内嵌 Microsoft 登录页或内置 Client Secret
- 游戏内自动登录到世界、登录 UI 自动化或账号 Cookie 注入
- 实例导入、云端同步、跨设备迁移与自动更新通道

## 资源与许可

- 场景背景为原创程序化体素场景，生成源码保存在 `art-source/`
- 字体来自 Fontsource 分发的 Manrope 与 Noto Sans SC，遵循各自 OFL 许可
- 图标来自 Lucide，遵循 ISC 许可
- 按需下载的 Eclipse Temurin JRE 不随安装包分发，遵循 GPLv2 with Classpath Exception
- 第三方组件与许可证摘要见 `THIRD_PARTY_NOTICES.md`
