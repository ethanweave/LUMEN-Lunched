# LUMEN Launcher 项目状态

## 当前基线

- 产品基线版本：`1.3.2`。
- 当前开发阶段：在 Phase 2 五页界面、Phase 2.4A 可靠性修复与 v1.2.0 自动更新链路基础上，v1.3.0 接入自动内存 Resolver、Minecraft 原生 JVM 参数治理和统一只读预览；v1.3.1 是发布工程维护版本；v1.3.2 是安全与运维维护版本，升级 ZIP 解析并拒绝不一致归档头，完善更新私钥备份/恢复验证，不改变界面、账号、下载或游戏启动行为。v1.3.2 提供 Windows x64 Setup EXE、便携 ZIP、校验清单与静态更新清单；当前主分支明确放弃 Windows Authenticode 签名，只强制保留 Tauri 更新包签名。
- `v1.2.0` 及其更早发行物保持为不可变历史交付；仓库外的同一把更新私钥继续用于 v1.3.0、v1.3.1 与 v1.3.2 的 Tauri 更新包签名。GitHub Release 资产状态以仓库 Releases 为准。
- ZIP 解析与归档依赖已升级至 `zip 9.10.1`，修复 GitHub Dependabot 对旧版解析器差分、符号链接目标处理与 AES HMAC 报告的安全告警；4 处条目名称读取已适配返回 `Result` 的新 API，6 个不可信 `ZipArchive` 入口均调用 `validate_header_consistency` 拒绝本地头与中央目录不一致、重叠条目、重复名称或未登记本地头的归档。新增双头部名称不一致回归测试，确认解压失败且不会写入任何一个目标名。
- 当前界面包含实例、Mods、整合包、下载与设置五个主页面。
- 当前源码没有新增 Mock 页面或演示实例；首次启动的实例库为空。
- 既有 0.9.0、0.10.0、0.10.0-final 与 0.10.0-Phase2 发行包仅作为不可变历史交付，不应覆盖。

## Phase 2 已完成项（0.10.0 历史，并入 1.0.0）

### Design System

- 已用统一中性色 Tokens 替换旧深色绿色视觉体系，建立 Light 与 Dark 两套语义颜色。
- 默认主题为 System；Light、Dark、System 三态选择持久化到 `localStorage`，选择后立即应用并在重启后恢复。
- System 模式监听 `prefers-color-scheme` 变化；首次绘制前由 `index.html` 写入主题结果，主窗口初始隐藏，前端应用主题后再显示，避免明显闪白或闪黑。
- 监听 Windows `prefers-reduced-motion`，系统开启减少动态效果时禁用界面过渡并在设置页如实显示状态。
- 改为 Segoe UI Variable、Microsoft YaHei UI 与 Cascadia Code 系统字体栈；移除 Manrope、Noto Sans SC、Fontsource 相关依赖与许可文件。
- 移除旧主页、全屏场景背景、动态粒子、底栏、探索精选、装饰性英文副标题、营销文案与旧版预览截图。
- 清除未接线的“默认内存、启动后隐藏、自动检查更新、检查更新”等伪设置；设置页只保留真实主题、动效、账号、Java 与应用信息能力。

### Main UI 与 Core UX

- 导航收敛为实例、Mods、整合包、下载、设置五页。
- 实例页使用中性实例库布局，支持空状态、创建、编辑、删除、搜索、加载器筛选、排序、直接启动与真实运行状态。
- 实例创建与编辑仍保存到独立实例目录，支持 Minecraft 版本、内存、Vanilla/Fabric/Quilt/Forge、Loader 版本与 Java Runtime。
- 旧实例种子数据已移除，新增空实例库测试；已有用户数据仍按实例目录加载，不会因升级自动删除。
- 启动入口合并到实例卡片；真实启动流程继续使用现有参数解析、Java 选择、认证身份、进程监控与互斥锁，不创建第二套启动实现。
- 启动窗口保留真实阶段、实时日志、退出码、收起、停止、重新启动与诊断入口。

### Functional Polish

- 账号管理保留系统浏览器 PKCE 主流程与 Device Code 备用流程，支持添加、切换、刷新、重新登录和退出。
- 账号、Java、Mods、整合包与 Vanilla 下载页面已改用中性组件与功能性文案，原有真实 Tauri 命令和事件协议保持不变。
- 下载页继续使用 Mojang 官方版本清单并绑定选定实例，显示真实进度、取消与复验状态。
- Mods 页继续校验当前 Minecraft 版本、Loader、依赖、冲突与 JAR 哈希，支持启用、禁用与删除。
- 整合包页继续支持 Modrinth 搜索、安装、更新、本地导入与 `.mrpack` 导出。
- Java 设置继续支持系统检测、本地注册、Mojang/Adoptium 安装、取消、损坏识别与实例引用保护。
- 移除 2.8 MB 以上的旧场景图片、原图生成源码及失效字体声明，为发行体积目标释放余量。

### 文档与许可

- README 已改为当前五页结构、真实能力、开发验证和发行边界。
- 第三方声明已移除 Manrope、Noto Sans SC、Three.js、Playwright 与 `art-source`；补充了 WebView2Loader、MPL-2.0 源码获取与完整锁定依赖许可说明。
- 文档、示例命令和状态文件不记录具体 Microsoft 应用标识。

## Phase 2.4A 可靠性修复

- 启动准备从账号身份请求、Mod/Java 校验和启动参数生成开始即持有实例操作保护；准备期间禁止修改或删除实例、Mod 与绑定 Java Runtime，并有并发命令回归测试。
- 整合包更新与游戏启动、实例运行变更共享现有生命周期保护；运行中禁止覆盖或改写相关文件，竞态失败会释放保留并给出明确状态。
- Vanilla/Forge/Java 下载链路支持连接、读取与响应总超时以及分块取消；Forge 安装器支持超时/取消与进程树终止；解压过程增加取消检查点；取消会清理 staging，原子提交失败保留原文件，超时与普通错误分类明确。
- 游戏进程改为保持挂起直至会话快照持久化成功，失败时终止子进程并释放状态；恢复使用 PID 与进程创建时间联合校验，损坏或缺失进程身份会明确结算，仍运行的真实 Minecraft 不会被误判为已停止，停止前再次验证身份。
- 损坏的 `instance.json` 被单独隔离并记录错误，不自动覆盖或删除原字节，其他正常实例继续加载；实例配置更新采用原子替换。
- Prism 实例导入全生命周期复用游戏运行时操作保护；兼容的 Java Runtime 安装命令与删除、游戏启动共享互斥，避免并发绕过保护。
- Fabric/Quilt Loader 安装已接入整合包更新的取消令牌，前置 Vanilla 下载、元数据请求与依赖下载共享同一取消信号；失败或取消后会释放操作锁和活动任务状态。
- 整合包更新在备份 `saves`、`options.txt`、`.lumen-modpack.json`、`instance.json` 与受保护文件后，原子写入 `update-journal.json` 再执行文件变更。正常失败会立即幂等回滚；崩溃后启动时按日志结算，目标状态已提交时只删除日志，否则逆序恢复旧文件、状态与实例配置；单个损坏或不安全路径日志会被保留并报告，不阻止其他有效日志恢复，也不会写入越界目标；无法安全结算时阻止后续更新。
- `.mrpack` 解析、overrides 解压、备份、计划应用、导出扫描/哈希/ZIP 打包已移入阻塞线程并加入分块取消检查；启动时只清理严格匹配 `modpack-<digits>-<digits>` 的自有 staging 目录。
- 三个整合包弹窗复用同一取消状态 hook，在任务结束或重试时重置取消状态；3 项 Vitest + jsdom 交互测试覆盖取消后重试、`false` 返回和取消失败。
- 启动恢复或过期 staging 清扫异常除输出标准错误流外，还追加到 `diagnostics/startup-diagnostics.jsonl`；诊断文件达到 1 MiB 时轮转，写入失败不会阻止主窗口启动。

## 保留的第一阶段真实能力

- Minecraft Launch Core：Vanilla、Fabric、Quilt、Forge 的真实安装、校验与启动。
- Microsoft 正版身份：系统浏览器 PKCE、Xbox Live、XSTS、Minecraft Services、所有权与 Profile；Refresh Token 仅进入 Windows Credential Manager。
- Java Runtime：系统与本地探测、Mojang/Adoptium 下载、校验、恢复、引用保护与实例绑定。
- Modrinth Mods：兼容性、依赖计划、SHA-1/SHA-512、大小、JAR 约束、启停与删除保护。
- 整合包：`.mrpack` 安全解析、安装、更新备份、保留用户文件、导入与导出。
- 游戏进程：持久化快照、PID 创建时间校验、重启恢复、安全停止、日志轮转、脱敏归档与基础诊断。

## 验证状态

### 第一阶段基线

- 0.10.0 基线的完整测试记录为 Rust 默认测试 `127 passed / 0 failed / 10 ignored`。
- 第一阶段真实回归覆盖 Vanilla 1.21.1/1.5.2、Fabric、Quilt、Forge、Modrinth Mod 与整合包加载。
- 第一阶段完成过真实 Microsoft 正版账号认证、Refresh Token 重启恢复与 Forge 单人世界启动。
- 0.10.0 与 0.10.0-final 发行包分别完成文件哈希、版本号、便携内容与桌面启动验证。
- 上述结果属于 0.10.0 与 Phase 2 历史基线；v1.0.0 的独立验证见下方，历史真实账号与 Minecraft 启动结果不自动等同于新构建验收。

### Phase 2 最终验证

- 五个主页面、核心弹窗、加载与错误状态已在真实 Tauri 窗口中检查，覆盖 Light、Dark、System 与最小窗口尺寸；修改后再次核对设置、主题与启动窗口。
- 最终 `pnpm exec tsc --noEmit`、`pnpm build`、`git diff --check` 与单线程 Rust 全量测试完成；Rust 结果为 `127 passed / 0 failed / 10 ignored`。构建保留既有的 `@tauri-apps/api/core` 动态/静态导入提示与 `prism_import.rs` 未使用函数警告。
- 从 Phase 2 ZIP 解压后的 EXE 实际启动真实桌面窗口，恢复真实 Microsoft 正版账号状态，验证深色主题并恢复 System。
- 同一解压版 EXE 真实启动 Forge `52.1.22` / Minecraft `1.21.1`，捕获 `ModLauncher`、Forge 初始化、OpenGL、OpenAL 与纹理加载日志，游戏窗口响应对应实例；通过 LUMEN 停止后 Java 进程退出，会话 `status` 为 `stopped`，诊断为 `user_stopped`，脱敏 JSONL 日志落盘。
- ZIP 大小 `9,532,791` 字节，满足 20 MB 以内目标及其余量检查；EXE 文件版本与产品版本均为 `0.10.0`，并确认内嵌 LUMEN 公开 Microsoft 应用标识。

### Phase 2.4A / v1.0.0 最终验证

- Rust 全量目标测试：`146 passed / 0 failed / 10 ignored`；覆盖启动准备并发修改与删除 Java、运行中整合包更新、下载等待/解压取消、Forge 安装器超时与取消、取消清理 staging、失败提交保留原文件、进程创建后会话保存失败、PID 复用、损坏与正常实例混合加载及多命令并发保护。
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets` 退出码为 0，仍报告 37 条既有 warning（23 条为重复诊断）；`cargo fmt --manifest-path src-tauri/Cargo.toml --check` 退出码为 1，唯一差异位于本轮未修改的既有文件 `src-tauri/src/prism_import.rs`。
- `tsc --noEmit` 与 Vite Release 构建通过；Vite 保留既有的 `@tauri-apps/api/core` 静态/动态混合导入提示。`git diff --check` 退出码为 0，仅出现既有行尾转换提示。
- 带公开 Microsoft 应用标识的 `tauri build --no-bundle --ci` 构建通过；`lumen-launcher.exe` 文件版本与产品版本均为 `1.0.0`，标识嵌入校验通过，Authenticode 为 `NotSigned`。
- 新 ZIP 解压后的 7 个文件与便携目录逐文件 SHA-256 一致；解压版 EXE 在真实桌面打开可见 `LUMEN Launcher` Tauri 窗口，保持运行并以正常窗口关闭退出码 0，现有 `%APPDATA%\com.lumen.launcher` 文件计数与最新修改时间保持不变。
- Phase 2.4A 真实验证使用隔离数据副本与隔离测试身份 `RuntimeProbe`：Vanilla 1.21.1、1.5.2 与 Forge 1.21.1（Entity Culling）真实启动和停止通过；通过终止测试宿主模拟 Launcher 崩溃后，Release 桌面版成功重连仍在运行的 Minecraft，停止后会话为 `stopped` / `user_stopped`，日志序号连续唯一。上述结果不等同于 v1.0.0 真实正版账号交互登录验收，v1.0.0 本轮未重新执行该交互链路。

### Phase 2.4A / v1.1.0 后续可靠性加固验证

- Rust 全量目标测试：`156 passed / 0 failed / 10 ignored`。相对 v1.0.0 新增 10 项自动化回归：Prism 导入运行时互斥、Fabric/Quilt 取消后释放操作锁、前置 Vanilla 下载共享取消并清理活动任务、更新日志半更新回滚、已提交目标只清日志、损坏日志隔离且不阻止有效日志恢复、不安全路径拒绝且不触碰目标、过期 staging 精确清扫、overrides 解压取消、启动诊断持久化与轮转。
- 前端交互测试：`pnpm test` 通过 1 个测试文件、3 个用例，覆盖取消成功后任务结算恢复重试、取消函数返回 `false` 恢复按钮、取消失败显示错误并恢复按钮。
- `cargo clippy --manifest-path src-tauri\Cargo.toml --all-targets -- -D warnings` 通过且无 warning；`cargo fmt --manifest-path src-tauri\Cargo.toml --check` 通过。
- `tsc --noEmit` 与 Vite Release 构建通过；Vite 仅保留既有 `@tauri-apps/api/core` 动态/静态混合导入提示。
- `tauri build --no-bundle --ci` 使用 LUMEN 公开应用标识构建通过；v1.1.0 主程序文件版本与产品版本均为 `1.1.0`，内嵌公开标识校验匹配既有 `E13A29C0` 前缀，Authenticode 为 `NotSigned`。现有 `outputs/` 中 v1.0.0 与历史发行物未被覆盖。
- 使用隔离应用标识构建的当前源码 EXE 已打开真实 `LUMEN Launcher` Tauri 桌面窗口并以退出码 0 正常关闭；真实 `%APPDATA%\com.lumen.launcher` 的文件数量与最新修改时间保持不变。
- `git diff --check` 通过，仅报告 Git 的 LF/CRLF 工作区转换提示。
- `scripts\generate-third-party-licenses.ps1` 已在隔离输出目录成功生成 294 个 Rust 包、7 个前端生产依赖、202 份规范化许可正文；5 份上游回退正文已固定在 `licenses/upstream/` 并校验规范化 SHA-256，生成过程不再调用网络。
- `scripts\build-release.ps1 -IncludeInstaller` 生成并核验 v1.1.0 便携 ZIP、单文件 NSIS Setup EXE 与联合校验清单；正式构建默认要求证书存储中的可信 Code Signing 证书、`signtool.exe` 与验证为 `Valid` 的 Authenticode 结果。本机没有可信证书，因此本次明确使用 `-AllowUnsigned`；两个 EXE 的 Authenticode 均为 `NotSigned`，未将其描述为已签名构建。
- `.github/workflows/ci.yml` 已加入 Windows CI 的前端测试、TypeScript、Vite、fmt、Clippy 严格模式、Rust 测试、离线许可证生成、Tauri Release、发布脚本预演与空白检查；v1.1.0 发布提交后的 `main` 提交 `4db0172` 已在远程 Windows runner 完整通过（run `52736823926`）。
- 当前工作区源码已在隔离 `APPDATA` 中使用真实 Java 与 `RuntimeProbe` 测试身份启动并正常停止 Vanilla 1.21.1 与 1.5.2，确认真实进程创建、运行日志和停止链路；该测试不经过 Tauri 桌面外壳，不能替代正版账号或发行包验收。
- 当前源码的 Forge 1.21.1 真实回归未完成：官方安装器下载链路实测约 5 KB/s，20 秒仅收到 98,304 / 9,105,353 字节；未将尝试结果记录为通过。
- 完整业务页面与主题回归沿用上方 v1.0.0 与 Phase 2.4A 记录；当前源码此前已完成隔离构建 EXE 的桌面外壳启动/关闭冒烟。v1.1.0 完成了 TypeScript、Vite、Rust、Tauri Release 与 NSIS Setup EXE 构建，但未再次操作桌面窗口；真实 Microsoft 正版账号交互登录与可信 Authenticode 签名仍未完成。

### v1.2.0 版本兼容与自动更新

- 新建实例弹窗不再硬编码 `1.21.4 / 1.21.1 / 1.20.6 / 1.20.4` 且默认 `1.21.1`；现在从 `get_vanilla_manifest` 读取 Mojang 官方清单，按 `releaseTime` 生成最近 4 个正式版快捷项并默认最新正式版，同时保留手动输入快照或任意历史版本。清单读取失败时显示明确错误且不阻止手动输入。
- 设置页 Java Runtime 安装入口补齐 Java 25，与后端 `official_component_for_major(25) = java-runtime-epsilon` 及 2026 年号版本所需主版本一致。
- Vanilla 下载页搜索占位示例改为跟随当前清单的 `latestRelease`，不再固定显示旧版本号。
- 新增 `InstanceDialogs` 与 `JavaRuntimePanel` 前端回归测试，覆盖动态版本、默认最新正式版、手动版本不被异步结果覆盖、Java 25 安装入口；Modrinth 约束测试增加 `26.4.1` 版本号断言。
- 自动更新接入 Tauri 官方 updater 与 process 插件；启动后静默检查 `https://github.com/ethanweave/LUMEN-Lunched/releases/latest/download/latest.json`，发现新版本时通过现有 Toast 提示，并在设置页“应用信息”显示版本说明、下载进度与安装按钮。
- 更新检查设置 30 秒超时，下载安装设置 15 分钟总超时；下载期间显示分段累计字节和百分比。启动中、已运行或进程状态尚未从磁盘恢复时禁止安装，避免更新与应用游戏生命周期重叠。
- 更新包使用仓库外保存的 Tauri 更新私钥签名，应用只内嵌公钥；`requireSignedVersion` 强制签名中的版本与清单一致，防止未签名包或旧包降级替换。私钥不写入仓库、日志或发行包。
- 更新签名与应用 EXE 的 Windows Authenticode 签名相互独立；本机仍无受信任代码签名证书，因此 v1.2.0 的 EXE 与 Setup EXE 仍为 `NotSigned`，没有把 updater 签名描述为 Authenticode 签名。
- v1.1.0 及更早版本没有更新器，无法通过该机制原地升级，必须先手动安装一次 v1.2.0；v1.3.0 是 v1.2.0 之后首个真实后续更新包，跨版本下载、安装与重启验收单独记录在 v1.3.0 小节，不由单元测试或本地构建替代。
- 构件验证：前端 `6` 个测试文件、`18` 个用例通过；Rust 全量目标测试 `156 passed / 0 failed / 10 ignored`；真实 Mojang 清单测试确认 `26.4.1` 可规划 `65` 个库与 `5404` 个资源；TypeScript、Vite、Clippy `-D warnings`、fmt、Tauri Release 构建均通过。
- 发布脚本新增升级包签名、绑定版本的 `.sig`、静态 `latest.json` 与联合校验；许可证语料更新为 `303` 个 Rust 外部包、`9` 个前端生产依赖与 `205` 份去重正文。

### v1.3.0 自动内存与 JVM 参数治理

- 新增 `src-tauri/src/memory.rs` 作为唯一 Resolver；Windows 通过 `GlobalMemoryStatusEx` 在预览和真正构造 JVM 参数前实时采样总内存与可用物理内存。预算先动态保留 `min(4096 MiB, max(1024 MiB, 可用内存 × 15%))`，再按前 8 GiB 的 80% 与超出部分的 20% 计算，按 256 MiB 取整并设 16 GiB 自动硬上限；安全预算不足 512 MiB 时返回明确错误。
- Mod 数量只映射为 Vanilla、Light、Medium、Heavy、Very Heavy 负载建议；当自动预算低于建议区间时只增加警告，不会以建议下限突破系统安全预算。自动路径不生成 `-Xms`；手动实例值在启动前按当前可用物理内存再次检查。
- 新实例与整合包安装实例保存 `memoryMb: 0` 表示自动；旧实例已有手动值原样保留。弹窗移除无约束内存滑块，改为只读展示自动结果、当前系统已用/总内存、预计 Java 堆及首个错误或警告。
- 新增 `preview_instance_memory` Tauri 命令。创建新实例时按无版本原生参数估算并明确提示限制；编辑已安装实例时读取实际版本 profile，使用与启动相同的 Resolver 生成预览。实际启动前始终重新采样，预览不会替代最终压力校验。
- 解析 Minecraft 原生 `-Xmx`、`-Xms`、`-XX:MaxHeapSize`、`-XX:InitialHeapSize`、`-XX:MaxRAMPercentage`、`-XX:InitialRAMPercentage`、`-XX:ErgoHeapSizeLimit`、`-XX:SoftMaxHeapSize` 与 `-XX:MaxRAM`。`MaxRAMPercentage` 以 JVM 可见总内存或显式 `MaxRAM` 为基准。安全范围内的单一硬上限与兼容初始堆参数得以保留，不重复注入 `-Xmx`；超预算、重复硬上限或实例手动覆盖时才移除竞争上限并注入唯一保护值。
- 版本原生 GC 参数在自动模式下保留，不叠加 LUMEN 的 G1 开关；多个 GC 选择开关或 `@argfile` 会拒绝启动。无原生策略时只注入标准 `-XX:+UseG1GC`，不默认使用调优 G1 或 ZGC。ZGC/分代 ZGC 的版本回退规则仅在 Resolver 内部预留，当前界面不暴露高级预设。
- 启动日志记录最终堆、来源、Mod 数量与 Resolver 警告。Java 探测继续要求 Windows x64；32 位 Runtime 会在启动前被拒绝，Resolver 的 1 GiB 防御上限不构成 32 位启动能力声明。
- 新增自动化测试覆盖动态预算与低内存错误、Mod 数量只警告、手动压力检查、原生堆与 GC 保留、保护上限接管、重复硬上限、`MaxRAMPercentage` 基准、初始堆冲突、现代 Mojang 组合策略、`@argfile` 拒绝、Java 版本 GC 回退、新实例预览及前端低内存状态。
- 自动化与构建验证：Rust 全量目标测试执行 `189` 项，其中 `178 passed / 0 failed / 11 ignored`，并行套件连续 `3` 次通过；文档测试 `0 passed / 0 failed`；前端 Vitest `6` 个文件、`22` 个用例全部通过；`cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`tsc --noEmit`、Vite Release 构建与 `git diff --check` 均通过。Vite 仅保留既有 `@tauri-apps/api/core` 动态/静态混合导入提示。
- 已修复并行测试下本地 HTTP fixture 非阻塞流导致的偶发请求失败：接受连接后显式切换为阻塞读写并设置超时，避免完整套件竞态误报。
- 使用仓库外更新私钥与正式公开 Microsoft 应用标识运行 `scripts/build-release.ps1 -IncludeInstaller -AllowUnsigned` 成功，生成 `v1.3.0` 便携 ZIP、NSIS Setup EXE、绑定 `1.3.0` 的 updater `.sig`、静态 `latest-1.3.0.json`、联合校验清单与完整第三方许可正文（`303` 个 Rust 包、`9` 个 npm 包、`205` 份去重正文）。
- 真实桌面冒烟仅在隔离应用标识 `com.lumen.launcher.smoke.memory` 下进行：启动本地 Release EXE 并打开“新建实例”，确认快捷版本已显示 `26.4.1`、`26.4`、`26.3`、`26.2`；内存区域没有滑块，显示“自动”、当前系统已用/总内存与预计 Java 堆。异步预览实际返回 `4.8 GB` 和总计 `15.2 GB`，两次采样中的系统已用值分别为 `8.1 GB` 与 `7.9 GB`，并明确提示新实例预览尚未包含版本原生 JVM 参数。窗口正常关闭且 `lumen-launcher` 进程退出；正式 `%APPDATA%\com.lumen.launcher` 仍为 `4` 个文件且最新修改时间未变，隔离目录 `%APPDATA%\com.lumen.launcher.smoke.memory` 生成 `3` 个应用文件。该检查不代表真实 Minecraft 启动、Microsoft 正版账号登录或正式发行验收。
- 真实 Minecraft 验收在隔离 `APPDATA` 中完成：Vanilla 1.21.1 无 Mod 实例以 `4864 MB · Automatic` 启动，实际 Java 参数唯一堆上限为 `-Xmx4864M`、无 `-Xms`、单一 `-XX:+UseG1GC`，随后正常停止；Forge 1.21.1 + Entity Culling 实例以 `5120 MB · Automatic` 启动，实际参数同样唯一 `-Xmx5120M`、无 `-Xms`、单一 G1，并确认 Forge 与 Entity Culling 加载后正常停止。两项测试均使用 `RuntimeProbe` 测试身份，不代表 Microsoft 正版账号登录验收；正式 `%APPDATA%\com.lumen.launcher` 未被修改。
- 真实回归暴露了恢复监控在终态可见后才移除临时 `@argfile` 的清理窗口；已将临时文件删除移到终态提交之前，相关恢复监控测试连续 `30` 次通过。
- 真实桌面完成了 `v1.2.0 → v1.3.0` 自动更新验收：将公开 `v1.2.0` 便携包复制到独立测试目录，并把卸载登记临时指向该目录，未改写原有 `C:\Lumen Launcher` 安装。测试版启动后识别 `v1.3.0`，设置页显示下载进度并从 GitHub Release 下载约 `6.3 MB` 的 Setup EXE；校验通过的更新包以 NSIS 被动模式安装，随后自动重启。更新后运行文件为 `34,131,456` 字节、版本 `1.3.0`、SHA-256 `1e0fb887f63b9571294d7e74c6bd71539ae6353d7eb78b6a4232ef508b9a57a`，与已发布 v1.3.0 主 EXE 一致；设置页显示“版本 1.3.0”和“当前已是最新版本”。
- 自动更新验收关闭测试进程后，原有 `C:\Lumen Launcher` 的 3 个文件、原始 `%APPDATA%\com.lumen.launcher` 的 4 个文件、原始 `%LOCALAPPDATA%\com.lumen.launcher` 的 290 个文件均按路径、大小、修改时间与 SHA-256 逐项核对一致；两个快捷方式、卸载登记和产品登记也精确恢复，无 Lumen 进程残留。测试生成的隔离数据与更新后的测试副本保留在忽略目录 `work/update-ui-20261230-1723/`，不进入仓库交付。
- v1.3.0 发布提交 `61dda50` 的 GitHub Actions Windows CI（run `52799694352`）已完成并成功；`verify-windows` 作业覆盖前端测试、TypeScript、Vite、fmt、Clippy 严格模式、Rust 测试、离线许可证生成、Tauri Release、发布脚本预演与空白检查。
- 使用公开 v1.3.0 便携包与隔离 AppData 副本完成了真实正版账号恢复验收：应用读取现有 Windows Credential Manager 条目，真实完成 Microsoft OAuth Token 刷新、Xbox Live、XSTS、Minecraft Services 与 Minecraft Profile 校验；隔离界面显示“Minecraft 正版已验证”及四项链路勾选，隔离账号元数据中的认证与档案时间同步推进。应用按正常刷新规则可能轮换 Windows 凭据管理器中的 Refresh Token，全程未读取、打印或写入日志。验收后原始 `%APPDATA%\com.lumen.launcher` 的 5 个文件与 `%LOCALAPPDATA%\com.lumen.launcher` 的 319 个文件按路径、大小、修改时间与 SHA-256 精确恢复，Windows 凭据条目仍存在且无 Lumen 进程残留；证据保存在忽略目录 `work/auth-restore-20261230-1800/auth-acceptance.json`。本次验证的是“已保存正版凭据恢复”，不是全新的交互式登录，后者仍需账号持有人在 Microsoft 官方页面完成安全确认。
- 当时新增了 `.github/workflows/signed-release.yml` 手动受保护签名工作流：只接受已存在且与项目版本一致的版本标签，在 `authenticode-signing` Environment 中临时导入 PKCS#12 证书，运行默认门禁的完整发布构建，校验 EXE/Setup EXE 的可信 Authenticode、签名者指纹与 RFC 3161 时间戳，整理含同字节 `latest.json` 的 6 个发布资产为 Actions artifact，并在 `always()` 中清理临时 PFX 与运行器证书。该认证方法不符合 2023 年起公共代码签名私钥必须由硬件或托管 HSM 保护的要求，当前主分支已移除该工作流和全部 PFX 配置。
- 在删除该工作流前，仓库与 GitHub 仍未配置 Environment、证书 Secret 或受信任 Code Signing 证书，因此上述工作流只完成了工程准备，未生成签名构建；已发布的 v1.3.0 EXE/Setup EXE 仍为 `NotSigned`，Tauri updater 签名与 Authenticode 是两套独立机制。

### v1.3.2 安全与发布运维维护

- `v1.3.1..v1.3.2` 未修改界面交互或游戏玩法；产品侧变化集中在 ZIP 依赖、归档入口校验和相关回归测试，另补齐更新私钥备份/恢复与仓库治理工具。
- `zip` 从 `2.6.1` 升级到 `9.10.1`，适配 `entry.name()` 返回 `Result` 的 4 处调用；Java Runtime、整合包解析与 overrides、Mod JAR/内嵌 JAR 及 Native 解压共 6 个不可信 `ZipArchive` 入口均调用 `validate_header_consistency`，拒绝本地头与中央目录不一致、重叠条目、重复名称或未登记本地头。新增双头部名称不一致回归测试。
- GitHub Dependabot 对旧版 `zip` 的 1 条 critical、1 条 high 与 1 条 moderate 告警均已修复，主分支开放告警为 0；Dependabot alerts、security updates、`main` 规则集与 `v*` 标签规则集均已启用。
- 更新私钥工具已在实际 `Removable` USB 介质创建并验证 `1,217` 字节 AES-256-GCM/PBKDF2 加密备份，密钥 ID 为 `e8ae7e50186d70a8`；`Create` 写入后从介质读回并重新签名验证版本 `1.3.1`。独立干净 Windows 用户或虚拟机中的跨环境 `Restore` 尚未执行。
- 发布门禁通过：前端 `6` 个文件、`22` 个用例，签名工具 `6` 个用例，TypeScript、Vite Release、`cargo fmt --check`、Clippy `-D warnings`、Rust 全量目标测试 `179 passed / 0 failed / 11 ignored`、Tauri Release、NSIS 封装和第三方许可证语料（`307` 个 Rust 包、`9` 个 npm 包、`207` 份去重正文）。
- 生成 `v1.3.2` 便携目录（主 EXE `34,829,824` 字节，SHA-256 `2f8eb8f59fbe5c06ac0929d29e15cd3176891a534bcd14f3acbab1daa9e51fa3`）、便携 ZIP（`10,733,794` 字节，SHA-256 `5bf4b3a6a67028b05576b903880b5cfff2fbddfa86e201246e2c12a427352520`）、NSIS Setup EXE（`6,768,672` 字节，SHA-256 `39046dc08fa43b74728e6bb02aa83e94891652fe0cc110f6597b680453c28c42`）、Setup updater `.sig`（`444` 字节）与 `latest-1.3.2.json`（`972` 字节，SHA-256 `087ddbd9a567dff9e9b6be6c7df2863198bc43bdd83f9b0637e70626ddaeffd6`）。
- Setup updater 签名已用内嵌公钥验证，密钥 ID `e8ae7e50186d70a8`、签名版本 `1.3.2`；清单签名与 `.sig` 一致。便携 ZIP 解压后的 `7` 个文件与便携目录逐文件 SHA-256 一致；`SHA256SUMS-1.3.2.txt` 三项哈希一致。主 EXE 与 Setup EXE 文件版本、产品版本均为 `1.3.2`，Authenticode 均为 `NotSigned`；`v1.3.1` 及更早资产哈希未变。
- `v1.3.2` 标签指向发布提交 `f08477b0db50936e92e39e5b2b6d04018a3706dc`，发布 PR #25 的 Windows CI（run `52960293467`）已通过。GitHub Release `https://github.com/ethanweave/LUMEN-Lunched/releases/tag/v1.3.2` 已正式发布为非草稿、非预发布的最新发行版，包含 6 个资产；GitHub API 的 SHA-256 digest 与本地文件逐项一致。
- 公网 `releases/latest/download/latest.json` 已返回版本 `1.3.2`，SHA-256 与本地 `latest-1.3.2.json` 一致；6 个公网资产 HEAD 均返回 `200`。`v1.3.1` 与更早标签、Release 和发行物保持未修改。
- 发布后的主分支 push CI（run `52961525282`）暴露 `forge::tests::installer_timeout_terminates_process_and_releases_global_lock` 的测试时序抖动：2 秒超时可能早于 Windows PowerShell 辅助进程写出 PID。已改为由当前测试可执行文件自身运行轻量 ignored helper，并把等待窗口调整为 8 秒/超时 5 秒；该测试连续运行 5 次通过，完整 Rust 测试为 `179 passed / 0 failed / 12 ignored`。修复只涉及测试辅助进程，不改变 `v1.3.2` 产品二进制或已发布标签。

### v1.3.1 发布工程维护与可更新发行

- `v1.3.0..v1.3.1` 没有修改 `src/` 或 `src-tauri/src/` 下的产品行为；界面、账号、下载、自动内存与游戏启动源码保持一致，差异限于版本字段、发布与签名工作流、发布脚本及项目文档。
- `v1.3.1` 发布时，`scripts/build-release.ps1` 曾在签名后、写入发布暂存目录后与写入最终便携目录后校验 Authenticode `Valid`、证书指纹和时间戳，`.github/workflows/signed-release.yml` 使用受保护 `authenticode-signing` Environment 并清理临时 PFX 与证书；当前主分支已明确放弃 Authenticode 签名并删除这两部分实现。
- 提交 `f5f59ad` 的 GitHub Actions Windows CI（run `52811178700`）通过；当前工作区随后完成 `v1.3.1` 发布构建，失败回滚与缺失证书 fail-closed 预演均符合预期。
- `v1.3.1` 本地发布门禁完整通过：前端 `6` 个文件、`22` 个用例，TypeScript、Vite、`cargo fmt --check`、Clippy `-D warnings`、Rust 全量目标测试 `178 passed / 0 failed / 11 ignored`、Tauri Release、NSIS 封装、第三方许可生成（`303` 个 Rust 包、`9` 个 npm 包、`205` 份去重正文）与 ZIP 打包全部成功。Vite 仅保留既有 `@tauri-apps/api/core` 动态/静态混合导入提示。
- 使用仓库外更新私钥和既有公开 Microsoft 应用标识生成 `v1.3.1` 便携 ZIP、NSIS Setup EXE、绑定 `1.3.1` 的 updater `.sig`、`latest-1.3.1.json` 与联合校验文件；因为本机仍无受信任证书，本次显式使用 `-AllowUnsigned`，主 EXE 与 Setup EXE 的 Authenticode 均为 `NotSigned`。
- `v1.3.1` 主 EXE 大小 `34,130,432` 字节，SHA-256 `7ae714235aa35fe98b1a0a36589a869b07cc37657c8e3f3db438825e84bf94ca`；便携 ZIP 大小 `10,443,497` 字节，SHA-256 `83098bec45e145f77d9b6b5efea03132878de93558704a55903c7138208d8d6e`；Setup EXE 大小 `6,594,074` 字节，SHA-256 `1c54c204f62a5f4921e5e943503dd88c1eaa8d6dd35b0fa11f6a0d7e0fa22d58`；`latest-1.3.1.json` 大小 `944` 字节，SHA-256 `b9a455e68589869d4b63da757af981074c4e948b184dc61d56207c0aea68998d`。
- `v1.3.1` 主 EXE 与 Setup EXE 的文件版本、产品版本均为 `1.3.1`；便携 ZIP 解压后的 `7` 个文件与便携目录逐文件 SHA-256 一致；`SHA256SUMS-1.3.1.txt` 三个校验项均与本地字节一致；Setup updater 签名用内嵌公钥验证通过，可信注释为 `version:1.3.1`，更新清单签名与 `.sig` 一致且 URL 指向 `v1.3.1`。
- 使用隔离应用标识 `com.lumen.launcher.codex-smoke` 构建的当前源码 Release EXE 成功打开标题为 `LUMEN Launcher` 的真实 Tauri 窗口，检查后终止该测试进程；原始 `%APPDATA%\com.lumen.launcher` 的 `5` 个文件与 `%LOCALAPPDATA%\com.lumen.launcher` 的 `319` 个文件数量未变，隔离 Smoke 数据目录生成 `1` 个文件。该检查不等于正式 `v1.3.1` 安装器或真实跨版本更新验收。
- `v1.3.1` 标签指向提交 `bc7900e`，该提交的 Windows CI（run `52915306208`）已完整通过；GitHub Release `https://github.com/ethanweave/LUMEN-Lunched/releases/tag/v1.3.1` 已正式发布为非草稿、非预发布的最新发行版，包含 ZIP、Setup EXE、updater `.sig`、校验清单、版本化清单与同字节 `latest.json` 共 6 个资产。
- 公网 `releases/latest/download/latest.json` 已返回版本 `1.3.1` 且 SHA-256 与本地 `latest-1.3.1.json` 一致；GitHub 为 ZIP、Setup EXE、更新签名和清单记录的 SHA-256 摘要与本地校验一致，四个公网资产 HEAD 均返回 `200`，公网更新签名和校验清单文件与本地字节一致。`v1.3.0` 及更早发行物保持未修改。
- 使用隔离产品标识 `com.lumen.launcher.update.acceptance.20261231` 与仅监听 `127.0.0.1:18131` 的签名更新源完成 `1.3.0 → 1.3.1` 真实 Tauri/NSIS 更新验收：界面先显示“版本 1.3.0”和“发现新版本 v1.3.1，可下载并安装”；下载时本地服务记录 `latest.json` 与 `v1.3.1-setup.exe` 请求，更新包通过内嵌正式公钥验证且签名绑定 `version:1.3.1`；NSIS 自动安装并重启后，测试目录 EXE 与卸载登记均为 `1.3.1`，新进程来自测试目录，界面显示“版本 1.3.1”和“当前已是最新版本”。证据保存在忽略目录 `work/update-acceptance-20261231/acceptance.json`。
- 上述更新验收前后，正式 `%APPDATA%\com.lumen.launcher` 与 `%LOCALAPPDATA%\com.lumen.launcher` 的 `323` 个文件按路径、大小、修改时间与 SHA-256 逐项一致；正式安装 EXE 的 `1.3.1` 版本与 SHA-256 未变。测试安装、卸载登记、快捷方式和本地服务均已清理，测试 AppData 原样保留在忽略目录 `work/update-acceptance-20261231/isolated-appdata/`。该验收验证了隔离环境下的真实签名更新、安装和重启链路，不等同于通过公网 GitHub Release 入口执行的生产用户升级，也不改变测试包与已发布 v1.3.1 包仍为 Authenticode `NotSigned` 的事实。

### 发布运维与仓库治理加固

- GitHub 规则集 `Protect main` 已对 `refs/heads/main` 生效：禁止删除和强推，要求通过 PR、解决审查讨论，并通过最新基线上的 GitHub Actions `verify-windows` 检查；规则集没有绕过主体。规则集 `Protect release tags` 对 `refs/tags/v*` 禁止删除、移动和强推。配置详情记录在 `docs/RELEASE_OPERATIONS.md`。
- Dependabot alerts 与 Dependabot security updates 已启用；提交 `4f8f03d` 合并了 Cargo、pnpm/npm 和 GitHub Actions 的每周检查配置。GitHub 已识别该配置并自动生成首个更新 PR 批次，说明定时版本更新链路实际生效；每条更新仍须经过同一 `verify-windows` 门禁。
- 新增 `scripts/verify-updater-signature.mjs`，直接读取 `src-tauri/tauri.conf.json` 的内嵌公钥，验证 Tauri minisign 产物的文件签名、可信注释全局签名、密钥 ID 和签名版本；`pnpm test` 增加 `6` 个 Node 自测，覆盖有效签名、内容篡改、错误密钥、版本不匹配、缺失签名版本和可信注释篡改。该工具对已发布 v1.3.1 Setup EXE 及其 `.sig` 的只读校验通过，密钥 ID 为 `e8ae7e50186d70a8`，签名版本为 `1.3.1`。
- 新增 `docs/RELEASE_OPERATIONS.md`，明确更新私钥必须恢复到可完成签名的密钥内容和密码，不能把本机路径或绑定当前 Windows 用户与机器的 DPAPI 副本当作离线灾备；文档给出隔离环境重新签名、公钥复验、记录结果和密钥轮换流程。
- 新增 `scripts/updater-key-backup.ps1`：通过安全口令提示创建 AES-256-GCM/PBKDF2 加密备份，支持仅解密到内存的 `Verify`、写入新隔离目录并重新封装本机 DPAPI 密码的 `Restore`，以及不接触真实密钥的 `SelfTest`。`Create` 与 `Restore` 都会从实际文件重新读取恢复结果并在临时目录完成 Tauri 签名和仓库公钥验证，失败时移除本次输出。
- 密钥持有人于 2026-12-31 在实际可移除 USB 介质上创建了 `1,217` 字节的加密更新私钥备份；备份使用 AES-256-GCM、PBKDF2-HMAC-SHA256 `600,000` 次迭代，JSON 中没有明文私钥或密码字段。`Create` 写入后从该文件重新读取并解密，使用恢复出的材料生成绑定版本 `1.3.1` 的 Tauri 签名，并由仓库内嵌公钥验证通过，密钥 ID 为 `e8ae7e50186d70a8`。独立干净 Windows 用户或虚拟机中的 `Restore` 演练仍未执行。
- 发布运维工具通过 `pnpm test`（前端 `6` 个文件、`22` 个用例及签名工具 `6` 个用例）、TypeScript、Vite Release、`cargo fmt --check`、Clippy `-D warnings` 与 Rust 全量目标测试 `179 passed / 0 failed / 12 ignored`；备份工具自测还覆盖清空 PATH 后的内置 Node.js/pnpm 解析，以及非 PowerShell 7 的启动拒绝。

## 发行与签名状态

- 当前发布策略明确为未进行 Windows Authenticode 签名：`.github/workflows/signed-release.yml` 已删除，`scripts/build-release.ps1` 不再接受证书指纹、PFX、`signtool.exe` 或时间戳配置，也不再需要 `-AllowUnsigned`。Windows EXE 与 Setup EXE 的 Authenticode 状态保持 `NotSigned`，可能触发 SmartScreen“未知发布者”提示或被企业应用控制策略拦截；这是已接受的发行信任边界，不是游戏功能或自动更新故障。
- Tauri 更新包签名继续强制启用：`scripts/build-release.ps1 -IncludeInstaller` 仍要求仓库外更新私钥，并为 Setup EXE 生成绑定版本的 `.sig` 与 `latest.json`；取消 Authenticode 不会取消更新包的完整性校验、版本绑定或签名校验。
- 上述收敛已通过 PowerShell AST 解析与发布脚本 `-DryRun -IncludeInstaller`；前端 `6` 个文件、`22` 个用例，TypeScript、Vite、`cargo fmt --check`、Clippy `-D warnings`、Rust 全量目标测试 `178 passed / 0 failed / 11 ignored`、Tauri Release、CI YAML 解析与 `git diff --check` 均通过。现有 v1.3.1 EXE、ZIP、Setup EXE 与 `latest-1.3.1.json` 的 SHA-256 与发行记录一致，未被本轮修改。
- v1.0.0 资产仍对应 `main` 的 `94ef1ad` 提交并保持不可变；v1.1.0 使用独立提交、标签和发行物，不原地覆盖 `v1.0.0`。
- v1.1.0 便携目录：`outputs/LUMEN-Launcher-1.1.0-Windows-x64/`；ZIP：`outputs/LUMEN-Launcher-1.1.0-Windows-x64.zip`（`9,766,221` 字节，SHA-256 `ab9430283649a16547debd65eae1e57e3a41444a4f86ee566229aed749064b39`）；Setup EXE：`outputs/LUMEN-Launcher-1.1.0-Windows-x64-Setup.exe`（`6,280,179` 字节，SHA-256 `74f978a43d0a6a6bd5fb9797b678cddd939f2553099b3f4609beb1404476a723`）；校验清单：`outputs/SHA256SUMS-1.1.0.txt`。
- v1.1.0 主 EXE：`31,956,480` 字节，SHA-256 `341a4ec85a0babd2aa1346b3a4900f2117e2999166a2b944a24238246fafe0f7`；ZIP 解压后的 7 个文件与便携目录逐文件 SHA-256 一致。Setup EXE 的 Authenticode 为 `NotSigned`，可单文件安装；便携 ZIP 的 EXE 与 DLL 必须保存在同一目录。
- v1.2.0 发行物写入独立的 `LUMEN-Launcher-1.2.0-Windows-x64/`、Setup EXE、便携 ZIP、`SHA256SUMS-1.2.0.txt`、`latest-1.2.0.json` 与 Setup updater `.sig`；GitHub Release 同时上传版本化清单与同字节的 `latest.json` 资产供更新器解析，不覆盖 v1.0.0 或 v1.1.0 资产。
- v1.3.2 发行物写入独立的 `LUMEN-Launcher-1.3.2-Windows-x64/`、`LUMEN-Launcher-1.3.2-Windows-x64-Setup.exe`、`LUMEN-Launcher-1.3.2-Windows-x64.zip`、`SHA256SUMS-1.3.2.txt`、`latest-1.3.2.json` 与 Setup updater `.sig`；不覆盖任何历史资产。
- v1.3.2 主 EXE、便携 ZIP、Setup EXE 与更新清单的 SHA-256 见上方 `v1.3.2` 验证记录；主 EXE 与 Setup EXE 的 Authenticode 均为 `NotSigned`，但 Tauri updater 签名已用内嵌公钥验证且绑定 `version:1.3.2`。
- v1.3.1 发行物写入独立的 `LUMEN-Launcher-1.3.1-Windows-x64/`、`LUMEN-Launcher-1.3.1-Windows-x64-Setup.exe`、`LUMEN-Launcher-1.3.1-Windows-x64.zip`、`SHA256SUMS-1.3.1.txt`、`latest-1.3.1.json` 与 Setup updater `.sig`；不覆盖任何历史资产。
- v1.3.1 主 EXE、便携 ZIP、Setup EXE 与更新清单的 SHA-256 见上方 `v1.3.1` 验证记录；主 EXE 与 Setup EXE 的 Authenticode 均为 `NotSigned`，但 Tauri updater 签名已用内嵌公钥验证且绑定 `version:1.3.1`。
- v1.3.0 发行物写入独立的 `LUMEN-Launcher-1.3.0-Windows-x64/`、`LUMEN-Launcher-1.3.0-Windows-x64-Setup.exe`、`LUMEN-Launcher-1.3.0-Windows-x64.zip`、`SHA256SUMS-1.3.0.txt`、`latest-1.3.0.json` 与 Setup updater `.sig`；不覆盖任何历史资产。
- v1.3.0 主 EXE 大小 `34,131,456` 字节，SHA-256 为 `1e0fb887f63b9571294d7e74c6bd71539ae6353d7eb78b6a4232ef508b9a576a`；便携 ZIP 大小 `10,442,533` 字节，SHA-256 为 `3a152a115771d5a01328eb14fb02ec04feb78b66ddb973d309537f81138c5a0a`；Setup EXE 大小 `6,598,566` 字节，SHA-256 为 `8fe53d2c2b7535b294d4deb71183989c62a932f58048de041df605a437c8c83a`；`latest-1.3.0.json` SHA-256 为 `f925d03a388ad0fcb7b231af7f089ba95d855bf089fd216bc4a47c5ef30b11e4`。
- v1.3.0 主 EXE 与 Setup EXE 的文件版本和产品版本均为 `1.3.0`，Authenticode 均为 `NotSigned`；便携 ZIP 的 `7` 个文件与便携目录逐文件 SHA-256 及文件集一致；Setup updater 签名已用内嵌公钥验证，可信注释绑定 `version:1.3.0`，更新清单 URL 与 `.sig` 一致。
- 历史 `v1.0.0`、`v1.1.0`、`v1.2.0` 便携 ZIP 与 Setup EXE 哈希复核通过，未被本轮构建修改。
- v1.0.0 便携目录：`outputs/LUMEN-Launcher-1.0.0-Windows-x64/`；ZIP：`outputs/LUMEN-Launcher-1.0.0-Windows-x64.zip`；校验清单：`outputs/SHA256SUMS-1.0.0.txt`。
- v1.0.0 EXE 大小 `31,489,536` 字节，SHA-256 为 `c451d5fdc8ed8a4e26253fca18e511b6aeccc960fd06511f15e86c8c8819c03e`；ZIP 大小 `9,667,482` 字节，SHA-256 为 `2d469fafa9c310c590e6aa96e76abd88cc5df37767b03bfe73df95286acb0451`。
- v1.0.0 仅发布未签名 Windows x64 便携包，未生成 MSI/NSIS 安装器；解压版 EXE 的 Authenticode 状态为 `NotSigned`，不得标记为已签名 Release。
- v1.0.0 便携包包含 EXE、WebView2Loader.dll、README.txt、THIRD_PARTY_NOTICES.md、Lucide ISC 许可、Microsoft WebView2 许可，以及按锁定依赖生成的完整第三方许可正文与 MPL-2.0 源码获取信息。
- 历史 0.10.0 与 0.10.0-final EXE 的 Authenticode 状态为 `NotSigned`。
- Phase 2 便携目录：`outputs/LUMEN-Launcher-0.10.0-Phase2-Windows-x64/`；ZIP：`outputs/LUMEN-Launcher-0.10.0-Phase2-Windows-x64.zip`；校验清单：`outputs/SHA256SUMS-0.10.0-Phase2.txt`。
- Phase 2 EXE 大小 `31,683,584` 字节，SHA-256 为 `e90ffb6bb616523965ba10c5398599158f02994592205a7432717c46235551ce`；ZIP SHA-256 为 `76adcef9972c86462db146480b265292db86aa35ee1136162ba628bf3cd57760`。
- 解压版 Phase 2 EXE 的 Authenticode 状态为 `NotSigned`；本次为未签名交付包，不得标记为已签名 Release。
- 既有 `outputs/LUMEN-Launcher-0.9.0-Windows-x64.zip`、`outputs/LUMEN-Launcher-0.10.0-Windows-x64*`、`outputs/LUMEN-Launcher-0.10.0-Phase2-Windows-x64*` 与既有校验文件保持不变。
- 当前不再提供或计划使用旧的 PFX 签名发布入口。若未来重新引入 Windows 签名，必须改用符合现行 CA/B Forum 规则的云端或硬件 HSM 签名流程，重新设计受保护工作流；不得恢复可导出 PFX，也不得改写任何已经发布的资产。

## 当前边界

- 不支持 NeoForge、CurseForge、离线账号、自定义认证服务器、内置 Client Secret 或游戏内自动登录。
- 不提供跨 Minecraft 版本或跨 Loader 整合包迁移、云端同步、Beta/自定义更新通道、强制静默安装或更新回滚界面。
- 当前不包含资源包、Shader、世界存档或独立实例概览详情页。
- 下载页处理 Vanilla 安装任务，不提供全局暂停、历史下载队列或跨重启继续下载。
