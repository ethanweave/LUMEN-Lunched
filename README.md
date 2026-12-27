# LUMEN Launcher

LUMEN 是面向 Windows 11 x64 的 Minecraft 桌面启动器，使用 Tauri 2、Rust、React、TypeScript 与 Tailwind CSS 构建。界面采用中性色设计体系和 Windows 系统字体，提供实例、Mods、整合包、下载与设置五个主页面。

当前源码以 **1.0.0** 为产品基线，包含 Phase 2 的五页界面与 Phase 2.4A 的可靠性修复。0.10.0 及其旧发行包是已冻结的历史交付；当前发行物为未签名的 Windows x64 便携包。

## 五个主页面

| 页面 | 已实现内容 |
| --- | --- |
| 实例 | 空实例库起步，创建、编辑、删除、搜索、按加载器筛选与排序；每个实例独立保存 Minecraft 版本、内存、Java 与加载器配置；卡片展示真实运行状态并可直接启动。 |
| Mods | 绑定当前实例的 Minecraft 版本与加载器；管理 Fabric、Quilt、Forge 安装；从 Modrinth 搜索、检查依赖与兼容性、校验文件、安装、启用、禁用和删除 Mod。 |
| 整合包 | 浏览与筛选 Modrinth 整合包；安装时创建独立实例；导入本地 `.mrpack`；检查更新并保留存档和自定义文件；导出现有实例为 `.mrpack`。 |
| 下载 | 从 Mojang 官方版本清单筛选、搜索版本；安装到选定实例；显示真实安装进度，支持取消、复验与缺失文件修复。 |
| 设置 | Light、Dark、System 三种主题模式；界面动效与 Windows 减少动态效果；Microsoft 账号管理；Java Runtime 检测、添加、安装与删除；应用版本和本地数据目录。 |

账号状态同时显示在标题栏和设置页。启动游戏后，启动窗口负责显示真实阶段、实时日志、进程状态与退出诊断，不另设模拟页面。

## 设计系统

- 使用中性色 Design Tokens，不在组件中建立固定的彩色品牌强调色。
- Light 与 Dark 主题均使用统一 Tokens；System 默认跟随 Windows 主题，并在系统主题变化时自动更新。
- 主题选择持久化到本地，重启后恢复；页面在首次绘制前写入解析结果，避免明显的主题闪烁。
- 系统减少动态效果优先于应用偏好；Windows 设置变化后立即关闭或恢复允许的界面过渡。
- 英文界面字体使用 Segoe UI Variable，中文使用 Microsoft YaHei UI，日志使用 Cascadia Code 与系统等宽回退。字体不随安装包分发。
- 图标使用 Lucide 线性图标；界面只保留有实际信息或操作价值的文字与控件。
- 新实例库不生成演示实例；首次启动显示真实空状态。

## 账号与安全

- 默认登录使用 Microsoft Authorization Code Flow 与 PKCE，通过系统浏览器完成授权并使用 localhost 回调；Device Code Flow 保留为备用方式。
- LUMEN 只使用自身注册的 Microsoft 应用。开发或发行构建可通过 `LUMEN_MICROSOFT_CLIENT_ID` 注入应用标识；文档和命令不保存具体标识。应用不包含 Client Secret，也不提供密码登录、内嵌登录页或离线账号回退。
- Refresh Token 仅保存到 Windows Credential Manager。`accounts.json` 只保存公开账号元数据；日志、错误消息和会话文件不写入 Token 或完整认证参数。
- 登录链路执行 Xbox Live、XSTS、Minecraft Services、游戏所有权与 Minecraft Profile 验证。账号支持添加、切换、刷新、重新登录与退出。
- 历史真实账号验收只证明对应的 0.10.0 与 Phase 2 交付基线；v1.0.0 构建已恢复内嵌 LUMEN 公开应用标识，但本轮没有重新执行真实正版账号交互登录，因此不能把历史账号结果改写成 v1.0.0 真实验收。

## Java 与游戏启动

- Java 探测会实际执行 `java.exe -XshowSettings:properties -version`，读取完整版本、主版本、架构与 Vendor，并拒绝不兼容的 32 位或非 x64 Runtime。
- 自动检测 PATH、`JAVA_HOME` 与常见系统目录；支持添加本地 Java，仅移除记录而不删除用户文件。
- 根据版本 JSON 的 `javaVersion.majorVersion` 选择受管 Runtime；优先从 Mojang 官方 Runtime Manifest 下载 Windows x64 组件，没有官方映射时使用 Eclipse Adoptium Temurin fallback。
- Runtime 下载包含声明大小校验、SHA-1 校验、暂存目录实测、原子提交、取消清理与重启状态恢复。被实例引用的 Runtime 或正在安装的 Runtime 不能删除。
- 启动前校验客户端 JAR、Libraries、Assets、旧版 Resources、Natives、加载器 profile 与已启用 Mod；可恢复的缺失或损坏会复用现有下载器修复并再次复验。
- Rust/Tokio 使用实例绑定的 Java 与真实 Microsoft 启动身份创建 Minecraft 进程，支持 Vanilla、Fabric、Quilt 与 Forge。

## 下载、Mods 与整合包

- Vanilla 下载使用 Mojang 官方 Version Manifest，校验 SHA-1 与声明大小，支持继承解析、系统规则、共享缓存、并发重试与取消。
- Modrinth 搜索与版本始终绑定当前实例的 Minecraft 版本和加载器；安装前解析必需依赖、版本冲突与兼容性声明。
- Mod 文件先写入实例暂存目录，SHA-1、SHA-512 与大小校验通过后原子提交；不会覆盖整合包托管或未由 LUMEN 跟踪的 JAR。
- 整合包 `.mrpack` 解析会校验格式、下载来源、哈希、大小、路径安全、大小写冲突、符号链接与解压边界。
- 整合包更新先检查同一 Minecraft 版本和加载器下的兼容版本，并备份受管文件、存档和配置；修改过的用户文件不会被静默覆盖。
- 下载或安装失败会保留明确的错误状态；取消操作会清理暂存内容。当前没有全局暂停和跨会话下载队列。

## 进程与诊断

- 当前游戏快照原子保存到 `%APPDATA%\com.lumen.launcher\game\session.json`，包含实例、版本、状态、PID、Windows 进程创建时间、退出码与诊断摘要，不包含认证凭据。
- 桌面关闭不会终止游戏。重新打开后先校验 PID 与进程创建时间，再恢复监控、停止控制或安全结算状态；无法查询时不会把未知状态误判为退出。
- 标准输出与错误输出通过事件实时显示，并写入脱敏 JSONL 日志；日志按 8 MB 轮转并保留最近记录。
- 异常退出或启动失败时，诊断会归档会话日志、Minecraft 崩溃报告、`latest.log`、`debug.log` 与适用的加载器日志，区分内存不足、图形驱动、Mod 加载器、Java 兼容性、一般 Java 异常与非零退出。
- 启动窗口支持复制当前日志、打开会话日志、诊断目录与崩溃报告，并支持重新启动、收起窗口和显式停止游戏。

## 技术架构

| 层 | 实现 |
| --- | --- |
| 桌面容器 | Tauri 2、single-instance plugin、dialog plugin |
| 原生后端 | Rust、Tokio、Reqwest |
| 前端 | React 19、TypeScript 5、Tailwind CSS 4、Vite 7 |
| 图标 | Lucide React |
| 字体 | Windows 系统字体，不打包任何字体文件 |
| 账号与凭据 | oauth2、open、Windows Credential Manager（keyring） |
| Java | Mojang Runtime Manifest 优先，Eclipse Adoptium fallback |
| 游戏生态 | Mojang、Fabric Meta、Quilt Meta、Forge Maven、Modrinth API v2 |

前端入口为 `src/App.tsx`，五个主页面位于 `src/components/`。主题读取、解析、持久化与动态效果状态集中在 `src/lib/theme.ts`。Rust 命令注册和状态管理位于 `src-tauri/src/lib.rs`；实例、账号、Vanilla、加载器、Modrinth、整合包、Java 与游戏进程分别位于独立模块。

### 主要 Tauri 命令

| 模块 | 命令 |
| --- | --- |
| 系统与窗口 | `get_system_info`、`show_main_window` |
| 实例 | `get_launcher_state`、`create_instance`、`update_instance`、`rename_instance`、`delete_instance`、`select_instance`、`inspect_prism_instance`、`import_prism_instance` |
| Vanilla | `get_vanilla_manifest`、`get_vanilla_install_state`、`install_vanilla_version`、`cancel_vanilla_install` |
| 账号 | `get_account_state`、`restore_microsoft_session`、`start_microsoft_browser_login`、`complete_microsoft_browser_login`、`start_microsoft_device_login`、`complete_microsoft_device_login`、`cancel_microsoft_login`、`cancel_microsoft_device_login`、`open_microsoft_login_page`、`switch_microsoft_account`、`logout_microsoft_account` |
| Java | `get_java_runtimes`、`add_local_java_runtime`、`remove_java_runtime`、`start_java_runtime_install`、`cancel_java_runtime_install`、`get_java_runtime_job`、`install_java_runtime` |
| 加载器与 Mods | `list_fabric_loaders`、`list_quilt_loaders`、`list_forge_loaders`、`get_mod_loader_state`、`install_fabric_loader`、`install_forge_loader`、`search_modrinth_mods`、`get_modrinth_project`、`get_modrinth_versions`、`list_installed_mods`、`plan_modrinth_install`、`install_modrinth_version`、`set_mod_enabled`、`delete_installed_mod` |
| 整合包 | `search_modrinth_modpacks`、`get_modrinth_modpack`、`get_modrinth_modpack_versions`、`inspect_modrinth_modpack_version`、`install_modrinth_modpack`、`inspect_modpack_archive`、`import_modpack_archive`、`list_installed_modpacks`、`get_instance_modpack`、`check_modpack_updates`、`update_modpack`、`export_modpack`、`cancel_modpack_operation` |
| 游戏与诊断 | `get_game_state`、`get_game_logs`、`launch_instance`、`stop_game_process`、`open_game_artifact` |

兼容接口 `get_microsoft_oauth_config` 与 `set_microsoft_client_id` 仍保留给旧开发流程；普通用户界面不要求填写应用标识。

### 事件

`microsoft-auth-progress`、`vanilla-install-progress`、`fabric-install-progress`、`mod-install-progress`、`modpack-progress`、`java-install-progress`、`game-launch-progress` 与 `game-log` 分别推送认证、安装、游戏启动状态和实时日志。

## 数据目录

Windows 默认应用数据目录为 `%APPDATA%\com.lumen.launcher\`：

```text
accounts/accounts.json
instances/<id>/instance.json
instances/<id>/game/{saves,mods,config}
instances/<id>/game/versions/
instances/<id>/game/modloaders/
instances/<id>/game/.lumen-modpack.json
instances/<id>/backups/modpack-*/
shared/java/
shared/modpacks/
shared/vanilla/
game/session.json
game/logs/<jobId>.jsonl
game/diagnostics/<jobId>/
launcher-state.json
```

Refresh Token 不写入上述目录，只保存在 Windows Credential Manager。

## 开发与验证

环境需要 Node.js 20+、pnpm、Rust stable、Windows 11 WebView2 Runtime，以及 Tauri Windows 构建所需工具链。

```powershell
pnpm install
pnpm tauri dev
```

仅预览前端使用 `pnpm dev`。基础检查命令：

```powershell
pnpm build
cargo test --manifest-path src-tauri\Cargo.toml
pnpm tauri build --no-bundle
```

修改页面后必须启动真实 Tauri 窗口，在 Light、Dark、System 三种模式和 Windows 减少动态效果下检查正常、悬停、按下、禁用、加载、成功与错误状态，并复验原有业务功能。真实 Minecraft 启动、账号与服务端下载测试默认被忽略，需要对应网络、Java、Minecraft 数据与凭据，不能由普通单元测试代替。

构建发行版本前按部署环境提供 LUMEN 自己的公开 Microsoft 应用标识：

```powershell
$env:LUMEN_MICROSOFT_CLIENT_ID = "<LUMEN_APPLICATION_ID>"
```

该值由构建环境管理，不得替换为其他启动器的应用标识；文档和 CLI 不记录具体值。

## 发行与签名

- v1.0.0 当前发行物为 `LUMEN-Launcher-1.0.0-Windows-x64/`、`LUMEN-Launcher-1.0.0-Windows-x64.zip` 与 `SHA256SUMS-1.0.0.txt`。
- v1.0.0 EXE 大小 `31,489,536` 字节，SHA-256 为 `c451d5fdc8ed8a4e26253fca18e511b6aeccc960fd06511f15e86c8c8819c03e`；ZIP 大小 `9,667,482` 字节，SHA-256 为 `2d469fafa9c310c590e6aa96e76abd88cc5df37767b03bfe73df95286acb0451`。
- v1.0.0 EXE 文件版本与产品版本均为 `1.0.0`，已确认内嵌 LUMEN 公开 Microsoft 应用标识；便携包内附带完整锁定依赖许可正文、WebView2 许可、README 与校验说明。
- 当前仓库和环境没有受信任的 Windows 代码签名证书，v1.0.0 EXE 的 Authenticode 状态为 `NotSigned`。本轮仅发布未签名 Windows x64 便携包，未生成或发布 MSI/NSIS 安装器；在配置可信证书并通过验证前，不得标记为已签名 Release。
- 历史 0.10.0/Phase 2 交付物继续使用 `LUMEN-Launcher-0.10.0-Phase2-Windows-x64*` 与 `SHA256SUMS-0.10.0-Phase2.txt`，其 `9,532,791` 字节 ZIP、`0.10.0` 版本与 `NotSigned` 状态保持不变。
- `outputs/` 中既有的 0.9.0、0.10.0、0.10.0-final 与 0.10.0-Phase2 发行物属于不可变历史交付，不应覆盖或原地改写。

## 当前边界

- 不支持 NeoForge、CurseForge 与其他加载器生态。
- 不支持跨 Minecraft 版本或跨加载器原地迁移整合包，也不支持整合包自动备份的一键恢复界面。
- 当前交付不包含资源包、Shader、世界存档或独立概览详情页；Mods、整合包、下载、账号、Java 与诊断能力分别位于现有页面和启动窗口。
- 不支持离线账号、自定义认证服务器、内置 Client Secret 或游戏内自动登录。
- 不支持云端同步、跨设备迁移、实例通用导入、自动更新通道，或跨会话日志搜索与崩溃趋势图。
- 下载页当前处理 Vanilla 安装任务，不提供全局暂停、历史任务队列或跨重启继续下载。

## 许可

系统字体由 Windows 提供，不随 LUMEN 分发。Lucide 的完整 ISC 许可位于 `licenses/Lucide-ISC.txt`，Microsoft WebView2 许可位于 `licenses/Microsoft-WebView2-LICENSE.txt`；v1.0.0 便携包还在 `licenses/THIRD-PARTY-LICENSES.txt` 中附带锁定 Rust 与前端依赖的许可正文及 MPL-2.0 源码获取信息。其他说明见 `THIRD_PARTY_NOTICES.md`。
