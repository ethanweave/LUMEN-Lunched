# LUMEN Launcher

LUMEN 是面向 Windows 11 x64 的 Minecraft 桌面启动器，使用 Tauri 2、Rust、React、TypeScript 与 Tailwind CSS 构建。界面采用中性色设计体系和 Windows 系统字体，提供实例、Mods、整合包、下载与设置五个主页面。

当前源码以 **1.3.1** 为产品基线，包含 Phase 2 的五页界面与 Phase 2.4A 的可靠性修复。v1.3.0 新增自动内存 Resolver、Minecraft 原生 JVM 参数所有权与统一只读预览：新实例默认按可用物理内存自动分配，Mod 数量只提供负荷提示，实际启动前重新采样并执行压力校验；旧实例已保存的手动值原样保留。v1.3.1 是不改变界面或游戏能力的维护发行版，收紧可信签名发布门禁、最终产物校验与失败回滚，并继续通过同一 Tauri 更新链路交付。历史 0.10.0、1.0.0、1.1.0、1.2.0 与 1.3.0 发行包继续作为不可变交付保留。

v1.2.0 修正了新建实例仍显示旧版 Minecraft 快捷项的问题，补齐 Java 25 安装入口，并接入带签名校验的 Tauri 自动更新链路；从 v1.2.0 起，使用 NSIS 安装版的可信用户会在后续版本发布时收到更新提示并可从设置页安装，v1.1.0 及更早版本仍需手动安装一次兼容更新器的版本。

## 五个主页面

| 页面 | 已实现内容 |
| --- | --- |
| 实例 | 空实例库起步，创建、编辑、删除、搜索、按加载器筛选与排序；新建实例的快捷版本从 Mojang 官方清单动态读取最近正式版并默认最新版本，也可手动输入快照或旧版本；新实例默认使用自动内存，编辑时只读显示当前系统预计堆上限；旧实例已保存的手动值原样保留；卡片展示真实运行状态并可直接启动。 |
| Mods | 绑定当前实例的 Minecraft 版本与加载器；管理 Fabric、Quilt、Forge 安装；从 Modrinth 搜索、检查依赖与兼容性、校验文件、安装、启用、禁用和删除 Mod。 |
| 整合包 | 浏览与筛选 Modrinth 整合包；安装时创建独立实例；导入本地 `.mrpack`；检查更新并保留存档和自定义文件；导出现有实例为 `.mrpack`。 |
| 下载 | 从 Mojang 官方版本清单筛选、搜索版本；安装到选定实例；显示真实安装进度，支持取消、复验与缺失文件修复。 |
| 设置 | Light、Dark、System 三种主题模式；界面动效与 Windows 减少动态效果；Microsoft 账号管理；Java Runtime 检测、添加、安装与删除；应用版本、签名更新检查/下载/安装和本地数据目录。 |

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
- 历史真实账号验收只证明对应的 0.10.0 与 Phase 2 交付基线；v1.0.0 与 v1.1.0 构建均内嵌 LUMEN 公开应用标识，但没有重新执行真实正版账号交互登录，因此不能把历史账号结果改写成新构建的真实验收。

## Java 与游戏启动

- Java 探测会实际执行 `java.exe -XshowSettings:properties -version`，读取完整版本、主版本、架构与 Vendor，并拒绝不兼容的 32 位或非 x64 Runtime。
- 自动检测 PATH、`JAVA_HOME` 与常见系统目录；支持添加本地 Java，仅移除记录而不删除用户文件。
- 根据版本 JSON 的 `javaVersion.majorVersion` 选择受管 Runtime；优先从 Mojang 官方 Runtime Manifest 下载 Windows x64 组件，没有官方映射时使用 Eclipse Adoptium Temurin fallback。
- 设置页可一键安装 Java 8、17、21 与 25 独立 Runtime；当前 2026 年号 Minecraft 版本所需的 Java 25 与后端 `java-runtime-epsilon` 映射保持一致。
- Runtime 下载包含声明大小校验、SHA-1 校验、暂存目录实测、原子提交、取消清理与重启状态恢复。被实例引用的 Runtime 或正在安装的 Runtime 不能删除。
- Java Runtime 的兼容安装命令与删除命令共享运行时操作保护；Prism 实例导入也使用同一保护，禁止与游戏启动或 Java 维护并发执行。
- 新建实例与整合包实例默认保存 `memoryMb: 0`（自动）；旧实例已保存的手动值不会迁移、截断或被静默改写。
- 自动内存以真正构造 JVM 参数前重新采样的 Windows 可用物理内存为预算：先按 `min(4096 MiB, max(1024 MiB, 可用内存 × 15%))` 动态保留系统余量，再对剩余部分的前 8 GiB 取 80%、超出部分取 20%，按 256 MiB 取整并限制在 16 GiB 内。安全预算不足 512 MiB 时明确拒绝启动，不硬塞最低值。
- Mod 数量只生成 Vanilla、Light、Medium、Heavy、Very Heavy 负载建议与警告，不会把建议下限叠加到安全预算之上。自动路径不生成 `-Xms`；手动实例值在启动前仍会检查当前可用内存。
- 统一 `memory.rs` Resolver 同时服务实例弹窗预览、启动前校验和实际 JVM 参数构造。预览显示预计 Java 堆、当前系统已用/总内存；实际启动前会重新采样，且新实例或未安装版本会明确提示预览尚未包含版本原生参数。
- 版本原生 JVM 参数由同一策略解析：安全的 `-Xmx`、`-XX:MaxHeapSize`、`-XX:MaxRAMPercentage`、`-XX:ErgoHeapSizeLimit` 与 `-Xms` 会保留；超预算、重复硬上限或手动覆盖时会去掉竞争上限并生成唯一保护值。`-XX:MaxRAMPercentage` 以 JVM 可见总内存或显式 `-XX:MaxRAM` 为基准，不使用瞬时可用内存。含 `@argfile` 或冲突 GC 开关时拒绝启动，避免无法审计的参数绕过所有权检查。
- 自动模式在版本未指定 GC 时使用标准 `-XX:+UseG1GC`，不注入社区激进调优参数；版本已提供的 GC 策略会完整保留而不叠加第二套选择开关。ZGC/分代 ZGC 的内部版本回退规则保留在 Resolver 中，但当前界面不暴露这些高级预设，实际启动固定使用自动策略。
- 当前仍只支持 Windows x64 Java；32 位 Java 会在探测阶段被明确拒绝，因为现有安装计划与原生库也按 x64 选择。Resolver 对 32 位 Runtime 的 1 GiB 上限作为防御性规则保留，不表示 32 位启动链路已经验收。
- 启动前校验客户端 JAR、Libraries、Assets、旧版 Resources、Natives、加载器 profile 与已启用 Mod；可恢复的缺失或损坏会复用现有下载器修复并再次复验。
- Rust/Tokio 使用实例绑定的 Java 与真实 Microsoft 启动身份创建 Minecraft 进程，支持 Vanilla、Fabric、Quilt 与 Forge。

## 下载、Mods 与整合包

- Vanilla 下载使用 Mojang 官方 Version Manifest，校验 SHA-1 与声明大小，支持继承解析、系统规则、共享缓存、并发重试与取消。
- Modrinth 搜索与版本始终绑定当前实例的 Minecraft 版本和加载器；安装前解析必需依赖、版本冲突与兼容性声明。
- Mod 文件先写入实例暂存目录，SHA-1、SHA-512 与大小校验通过后原子提交；不会覆盖整合包托管或未由 LUMEN 跟踪的 JAR。
- 整合包 `.mrpack` 解析会校验格式、下载来源、哈希、大小、路径安全、大小写冲突、符号链接与解压边界。
- 整合包更新先检查同一 Minecraft 版本和加载器下的兼容版本，并备份受管文件、存档、状态与 `instance.json`；修改过的用户文件不会被静默覆盖。
- 更新在修改文件前原子写入 `backups/modpack-*/update-journal.json`。成功写入目标状态后删除恢复日志；异常退出后，启动阶段会按日志逆序恢复旧文件与状态，若目标状态已经提交则只清理日志，不会误回滚。恢复失败会保留日志并阻止后续更新覆盖现场。
- `.mrpack` 解析、overrides 解压、更新备份、导出扫描、哈希与 ZIP 打包均移入阻塞线程并设置取消检查点；启动时只清扫符合 LUMEN 自有命名规则的整合包 staging 目录，不触碰未知文件。
- 下载或安装失败会保留明确的错误状态；取消操作会清理暂存内容。当前没有全局暂停和跨会话下载队列。

## 进程与诊断

- 当前游戏快照原子保存到 `%APPDATA%\com.lumen.launcher\game\session.json`，包含实例、版本、状态、PID、Windows 进程创建时间、退出码与诊断摘要，不包含认证凭据。
- 桌面关闭不会终止游戏。重新打开后先校验 PID 与进程创建时间，再恢复监控、停止控制或安全结算状态；无法查询时不会把未知状态误判为退出。
- 标准输出与错误输出通过事件实时显示，并写入脱敏 JSONL 日志；日志按 8 MB 轮转并保留最近记录。启动恢复或整合包暂存清扫异常会明确输出到诊断标准错误流，同时保留现场供处理。
- 启动恢复或整合包暂存清扫异常同时追加到 `%APPDATA%\com.lumen.launcher\diagnostics\startup-diagnostics.jsonl`，记录类别、时间与错误；达到 1 MiB 时轮转为 `startup-diagnostics.previous.jsonl`，记录失败不会阻止主窗口启动。
- 异常退出或启动失败时，诊断会归档会话日志、Minecraft 崩溃报告、`latest.log`、`debug.log` 与适用的加载器日志，区分内存不足、图形驱动、Mod 加载器、Java 兼容性、一般 Java 异常与非零退出。
- 启动窗口支持复制当前日志、打开会话日志、诊断目录与崩溃报告，并支持重新启动、收起窗口和显式停止游戏。

## 自动更新

- 桌面版启动时会静默检查 GitHub Releases 的 `latest.json`；发现新版本后在现有 Toast 中提示，并可在“设置 → 应用信息”查看版本说明、下载进度和安装入口。更新不会强制安装。
- 更新包必须通过内嵌公钥的 Tauri minisign 签名校验，`requireSignedVersion` 同时要求签名绑定的版本与清单一致，拒绝未签名、被替换或伪造降级的更新包。该签名与应用 EXE 的 Windows Authenticode 签名是两套独立机制。
- 下载采用 15 分钟总超时并显示累计进度；安装会启动被动模式 NSIS 安装器并自动重启 LUMEN。启动中、运行中或游戏状态尚未从磁盘恢复时禁止安装，避免覆盖更新与游戏生命周期交叠。
- v1.2.0 安装包及后续版本的更新私钥只保存在仓库外并使用用户级加密保护；仓库只包含公钥。丢失私钥或保护密码后无法再向既有用户签名发布后续更新，因此必须单独安全备份。
- v1.3.0 是 v1.2.0 之后首个使用现有自动更新链路交付的版本；跨版本实际下载、安装与重启的验收结果单独记录在 `PROJECT_STATUS.md`，不以单元测试或本地构建结果替代真实验收。v1.3.1 继续使用同一签名更新链路和更新私钥。

## 技术架构

| 层 | 实现 |
| --- | --- |
| 桌面容器 | Tauri 2、single-instance、dialog、process 与 updater plugin |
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
| 实例 | `get_launcher_state`、`create_instance`、`update_instance`、`rename_instance`、`delete_instance`、`select_instance`、`preview_instance_memory`、`inspect_prism_instance`、`import_prism_instance` |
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
instances/<id>/backups/modpack-*/{backup.json,state.json,instance.json,files/,saves/}
instances/<id>/backups/modpack-*/update-journal.json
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

仅预览前端使用 `pnpm dev`。完整检查命令：

```powershell
pnpm install --frozen-lockfile
pnpm test
pnpm exec tsc --noEmit
pnpm exec vite build
cargo fmt --manifest-path src-tauri\Cargo.toml --check
cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri\Cargo.toml --all-targets
pnpm exec tauri build --no-bundle --ci
git diff --check
```

`.github/workflows/ci.yml` 在 Windows runner 上重复上述检查，执行前端交互回归和离线许可证语料生成，并用全零占位标识验证 Tauri 构建与发布脚本预演；CI 产物不对外发布。

修改页面后必须启动真实 Tauri 窗口，在 Light、Dark、System 三种模式和 Windows 减少动态效果下检查正常、悬停、按下、禁用、加载、成功与错误状态，并复验原有业务功能。真实 Minecraft 启动、账号与服务端下载测试默认被忽略，需要对应网络、Java、Minecraft 数据与凭据，不能由普通单元测试代替。

构建发行版本前按部署环境提供 LUMEN 自己的公开 Microsoft 应用标识：

```powershell
$env:LUMEN_MICROSOFT_CLIENT_ID = "<LUMEN_APPLICATION_ID>"
```

该值由构建环境管理，不得替换为其他启动器的应用标识；文档和 CLI 不记录具体值。

更新包另使用 Tauri updater 签名，不含在 Microsoft 标识或 Windows Authenticode 证书中。发行构建环境必须提供私钥与其保护密码，脚本不会把私钥写入仓库或输出：

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = "<UPDATER_PRIVATE_KEY_PATH_OR_CONTENT>"
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = "<UPDATER_PRIVATE_KEY_PASSWORD>"
```

正式构建默认要求可用的受信任代码签名证书。证书必须已安装到 `CurrentUser\My` 或 `LocalMachine\My`，带私钥、未过期并具备 Code Signing EKU；通过环境变量提供其公开 SHA-1 指纹：

```powershell
$env:LUMEN_SIGNING_CERT_THUMBPRINT = "<CODE_SIGNING_CERT_THUMBPRINT>"
./scripts/build-release.ps1
```

脚本会定位 `signtool.exe`（也可用 `LUMEN_SIGNTOOL_PATH` 指定），使用 SHA-256 与 RFC 3161 时间戳（默认 `http://timestamp.digicert.com`，可用 `LUMEN_TIMESTAMP_URL` 覆盖）签名；时间戳令牌本身携带密码学签名，HTTP 仅用于传输。脚本在签名后、复制到发布暂存目录后以及写入最终便携目录后都要求 `Get-AuthenticodeSignature` 返回 `Valid`、签名证书指纹与指定证书一致且存在时间戳证书；最终验证失败会回滚本次刚写入的输出。仅在明确制作本地未签名构建时才可传入 `-AllowUnsigned`；不得把该构建说成已签名公开 Release。`-DryRun` 不执行签名或构建；若同时提供 `LUMEN_SIGNING_CERT_THUMBPRINT`，会预先验证证书和 `signtool.exe` 可用性。

传入 `-IncludeInstaller` 时，脚本会先生成并校验主程序，使用 Tauri NSIS 封装单文件 Setup EXE，在 Authenticode 处理之后重新生成绑定应用版本的 updater `.sig`，并写出便携 ZIP、版本化 `latest-<version>.json`（发布时以同字节资产名 `latest.json` 上传）与联合校验文件。当前环境没有可信代码签名证书，因此 v1.3.0 与 v1.3.1 的 EXE 和 Setup EXE 仍明确标记为 Windows Authenticode `NotSigned`；这不影响独立校验的 Tauri 更新包签名。

### 手动 Authenticode 签名工作流

`.github/workflows/signed-release.yml` 提供默认关闭的手动签名发布入口。维护者先在受保护的 GitHub Environment `authenticode-signing` 中配置所需机密，再对已存在的版本标签手动运行 `Signed Release`。工作流先确认标签提交与 `package.json` 版本一致，再临时导入证书执行完整发布构建；`signtool.exe` 使用 SHA-256 与 RFC 3161 时间戳。完成主程序与 NSIS Setup EXE 的签名后，它会重新校验可信状态、签名者指纹与时间戳，并把 6 个发布资产整理为 Actions artifact（含同字节的 `latest.json`），不会自动覆盖标签或公开 Release。

该 Environment 需要的 secrets：

- `LUMEN_MICROSOFT_CLIENT_ID`：LUMEN 的公开 Microsoft 应用标识。
- `TAURI_SIGNING_PRIVATE_KEY` 与 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`：仓库外保存的更新私钥文件内容与保护密码。
- `LUMEN_SIGNING_PFX_BASE64` 与 `LUMEN_SIGNING_PFX_PASSWORD`：受信任 Code Signing 证书及其私钥、证书链导出的 PKCS#12（PFX）文件 Base64 与密码。

可选 Environment variable `LUMEN_TIMESTAMP_URL` 可覆盖默认时间戳服务。工作流在 `always()` 清理步骤中删除临时 PFX 与运行器证书，私钥内容不写入仓库、日志或 artifact。artifact 由维护者复核校验和与签名状态后再上传到对应 GitHub Release；当前仓库尚未配置该 Environment、证书 Secret 或受信任证书，所以它不会把现有 v1.3.0 或 v1.3.1 提交变成签名发布。

## 发行与签名

- v1.3.1 维护发行物沿用 `LUMEN-Launcher-1.3.1-Windows-x64-Setup.exe`（`6,594,074` 字节，SHA-256 `1c54c204f62a5f4921e5e943503dd88c1eaa8d6dd35b0fa11f6a0d7e0fa22d58`）、便携 ZIP（`10,443,497` 字节，SHA-256 `83098bec45e145f77d9b6b5efea03132878de93558704a55903c7138208d8d6e`）、未压缩便携目录、`SHA256SUMS-1.3.1.txt`、`latest-1.3.1.json` 与 Setup EXE updater `.sig`，并由 GitHub Release 上传同字节的 `latest.json` 供现有用户更新。便携目录中的主 EXE 为 `34,130,432` 字节，SHA-256 `7ae714235aa35fe98b1a0a36589a869b07cc37657c8e3f3db438825e84bf94ca`。
- v1.3.0 发行物为可直接下载运行的 `LUMEN-Launcher-1.3.0-Windows-x64-Setup.exe`、便携包 `LUMEN-Launcher-1.3.0-Windows-x64.zip`、未压缩便携目录、`SHA256SUMS-1.3.0.txt`、`latest-1.3.0.json` 与 Setup EXE 的 updater `.sig`。GitHub Release 同时保留版本化清单并上传同字节的 `latest.json`；程序固定从 `releases/latest/download/latest.json` 检查更新。
- v1.2.0 历史发行物保留为 `LUMEN-Launcher-1.2.0-Windows-x64-Setup.exe`、`LUMEN-Launcher-1.2.0-Windows-x64.zip`、未压缩便携目录、`SHA256SUMS-1.2.0.txt`、`latest-1.2.0.json` 与 Setup EXE 的 updater `.sig`，不覆盖、不修改。
- v1.1.0 Setup EXE 是 NSIS 单文件安装器，无需单独下载 WebView2Loader.dll；便携 ZIP 解压后需保持 `lumen-launcher.exe` 与 `WebView2Loader.dll` 同目录。
- 当前仓库和环境没有受信任的 Windows 代码签名证书，v1.3.0 与 v1.3.1 便携 EXE 和 Setup EXE 的 Authenticode 状态均为 `NotSigned`。Tauri updater 签名正常启用且拒绝未签名或版本不匹配的更新包，但不得把这两个版本描述为已通过 Authenticode 签名。
- v1.1.0 历史发行物保留为 `LUMEN-Launcher-1.1.0-Windows-x64-Setup.exe`、`LUMEN-Launcher-1.1.0-Windows-x64.zip`、便携目录与 `SHA256SUMS-1.1.0.txt`，不覆盖、不修改；其 Setup EXE 的 SHA-256 为 `74f978a43d0a6a6bd5fb9797b678cddd939f2553099b3f4609beb1404476a723`，便携 ZIP 的 SHA-256 为 `ab9430283649a16547debd65eae1e57e3a41444a4f86ee566229aed749064b39`。
- v1.0.0 历史发行物保留为 `LUMEN-Launcher-1.0.0-Windows-x64/`、`LUMEN-Launcher-1.0.0-Windows-x64.zip` 与 `SHA256SUMS-1.0.0.txt`，不覆盖、不修改。
- v1.0.0 EXE 大小 `31,489,536` 字节，SHA-256 为 `c451d5fdc8ed8a4e26253fca18e511b6aeccc960fd06511f15e86c8c8819c03e`；ZIP 大小 `9,667,482` 字节，SHA-256 为 `2d469fafa9c310c590e6aa96e76abd88cc5df37767b03bfe73df95286acb0451`。
- v1.0.0 EXE 文件版本与产品版本均为 `1.0.0`，已确认内嵌 LUMEN 公开 Microsoft 应用标识；便携包内附带完整锁定依赖许可正文、WebView2 许可、README 与校验说明。
- v1.0.0 仅包含未签名便携包，未生成 MSI/NSIS 安装器；该历史事实保持不变。
- 历史 0.10.0/Phase 2 交付物继续使用 `LUMEN-Launcher-0.10.0-Phase2-Windows-x64*` 与 `SHA256SUMS-0.10.0-Phase2.txt`，其 `9,532,791` 字节 ZIP、`0.10.0` 版本与 `NotSigned` 状态保持不变。
- `outputs/` 中既有的 0.9.0、0.10.0、0.10.0-final 与 0.10.0-Phase2 发行物属于不可变历史交付，不应覆盖或原地改写。
- `scripts\build-release.ps1` 会校验 `package.json`、`src-tauri\Cargo.toml` 与 `src-tauri\tauri.conf.json` 版本一致，要求构建环境提供 `LUMEN_MICROSOFT_CLIENT_ID`，`-IncludeInstaller` 还要求 `TAURI_SIGNING_PRIVATE_KEY`；默认强制 trusted Authenticode 签名并验证 `Valid`，先写入 `work/` 暂存目录，全部构建、签名、许可与打包成功后才移入 `outputs/`，并拒绝覆盖已有产物。Setup EXE 的 updater 签名总是由同一私钥重新生成，清单签名与安装器字节及版本绑定；失败时只清理本次创建的暂存或未发布产物；只有显式 `-AllowUnsigned` 才跳过 Authenticode 签名门禁。
- `scripts\generate-third-party-licenses.ps1` 按 Windows x64 锁定依赖生成完整许可正文；当前基线覆盖 303 个 Rust 外部包、9 个前端生产依赖与 205 份规范化去重正文。缺失许可文件的 5 份上游回退正文已固定在 `licenses/upstream/`，生成过程校验规范化正文 SHA-256 且不访问网络。
- 发布脚本生成并核验本机发行资产，但不会自行创建 Git 提交、标签或 GitHub Release；正式发布前仍需确认目标版本与同名资产未被发布或覆盖。

## 当前边界

- 不支持 NeoForge、CurseForge 与其他加载器生态。
- Windows 安装器当前只提供 NSIS Setup EXE，不提供 MSI；安装器与便携包均未进行 Authenticode 签名，但 Tauri updater 包签名强制启用。
- 整合包更新期间切换 Forge Loader 的安装器，以及 Fabric/Quilt Loader、前置 Vanilla 下载、元数据读取和依赖下载复用同一取消令牌；取消后会释放操作锁并恢复更新前的实例状态。
- v1.3.0 已使用现有 Windows 凭据完成真实正版账号恢复，并通过 Microsoft OAuth、Xbox Live、XSTS、Minecraft Services 与档案校验；全新的 Microsoft 交互登录仍需账号持有人在官方页面完成验证码或安全确认，不能由自动化代替。
- 受信任 Authenticode 签名仍需要有效证书及其私钥；手动签名工作流和本地门禁已就绪，但在配置证书前不会生成或宣称已签名 Release。
- 不支持跨 Minecraft 版本或跨加载器原地迁移整合包，也不支持整合包自动备份的一键恢复界面。
- 当前交付不包含资源包、Shader、世界存档或独立概览详情页；Mods、整合包、下载、账号、Java 与诊断能力分别位于现有页面和启动窗口。
- 当前普通实例弹窗不提供新的手动内存滑条或 GC 预设选择器；已保存的旧手动内存值继续只读保留。带能力探测的 ZGC、分代 ZGC 与 G1 调优界面属于后续可选能力，不属于当前交付。
- 不支持离线账号、自定义认证服务器、内置 Client Secret 或游戏内自动登录。
- 不支持云端同步、跨设备迁移、实例通用导入、Beta/自定义更新通道、强制静默安装、更新回滚界面，或跨会话日志搜索与崩溃趋势图。
- 下载页当前处理 Vanilla 安装任务，不提供全局暂停、历史任务队列或跨重启继续下载。

## 许可

系统字体由 Windows 提供，不随 LUMEN 分发。Lucide 的完整 ISC 许可位于 `licenses/Lucide-ISC.txt`，Microsoft WebView2 许可位于 `licenses/Microsoft-WebView2-LICENSE.txt`；v1.0.0 便携包还在 `licenses/THIRD-PARTY-LICENSES.txt` 中附带锁定 Rust 与前端依赖的许可正文及 MPL-2.0 源码获取信息。其他说明见 `THIRD_PARTY_NOTICES.md`。
