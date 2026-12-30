# LUMEN Launcher 项目状态

## 当前基线

- 产品基线版本：`1.1.0`。
- 当前开发阶段：Phase 2 五页界面与 Phase 2.4A 可靠性修复已在 v1.1.0 收口，补齐更新日志恢复、长任务后台执行与取消、暂存清扫、严格静态检查、CI、离线许可证和可重复发布工具；v1.1.0 提供未签名 Windows x64 Setup EXE 与便携 ZIP。GitHub Release 资产状态以仓库 Releases 为准。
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
- `.github/workflows/ci.yml` 已加入 Windows CI 的前端测试、TypeScript、Vite、fmt、Clippy 严格模式、Rust 测试、离线许可证生成、Tauri Release、发布脚本预演与空白检查；当前尚未通过远程 GitHub Actions runner 实际运行。
- 当前工作区源码已在隔离 `APPDATA` 中使用真实 Java 与 `RuntimeProbe` 测试身份启动并正常停止 Vanilla 1.21.1 与 1.5.2，确认真实进程创建、运行日志和停止链路；该测试不经过 Tauri 桌面外壳，不能替代正版账号或发行包验收。
- 当前源码的 Forge 1.21.1 真实回归未完成：官方安装器下载链路实测约 5 KB/s，20 秒仅收到 98,304 / 9,105,353 字节；未将尝试结果记录为通过。
- 完整业务页面与主题回归沿用上方 v1.0.0 与 Phase 2.4A 记录；当前源码此前已完成隔离构建 EXE 的桌面外壳启动/关闭冒烟。v1.1.0 完成了 TypeScript、Vite、Rust、Tauri Release 与 NSIS Setup EXE 构建，但未再次操作桌面窗口；真实 Microsoft 正版账号交互登录与可信 Authenticode 签名仍未完成。

## 发行与签名状态

- 当前没有可用的受信任代码签名证书，签名环境变量与证书配置均未建立；发布脚本已设置默认签名门禁，不会在未提供证书且未显式 `-AllowUnsigned` 时完成正式构建。
- v1.0.0 资产仍对应 `main` 的 `94ef1ad` 提交并保持不可变；v1.1.0 使用独立提交、标签和发行物，不原地覆盖 `v1.0.0`。
- v1.1.0 便携目录：`outputs/LUMEN-Launcher-1.1.0-Windows-x64/`；ZIP：`outputs/LUMEN-Launcher-1.1.0-Windows-x64.zip`（`9,766,221` 字节，SHA-256 `ab9430283649a16547debd65eae1e57e3a41444a4f86ee566229aed749064b39`）；Setup EXE：`outputs/LUMEN-Launcher-1.1.0-Windows-x64-Setup.exe`（`6,280,179` 字节，SHA-256 `74f978a43d0a6a6bd5fb9797b678cddd939f2553099b3f4609beb1404476a723`）；校验清单：`outputs/SHA256SUMS-1.1.0.txt`。
- v1.1.0 主 EXE：`31,956,480` 字节，SHA-256 `341a4ec85a0babd2aa1346b3a4900f2117e2999166a2b944a24238246fafe0f7`；ZIP 解压后的 7 个文件与便携目录逐文件 SHA-256 一致。Setup EXE 的 Authenticode 为 `NotSigned`，可单文件安装；便携 ZIP 的 EXE 与 DLL 必须保存在同一目录。
- v1.0.0 便携目录：`outputs/LUMEN-Launcher-1.0.0-Windows-x64/`；ZIP：`outputs/LUMEN-Launcher-1.0.0-Windows-x64.zip`；校验清单：`outputs/SHA256SUMS-1.0.0.txt`。
- v1.0.0 EXE 大小 `31,489,536` 字节，SHA-256 为 `c451d5fdc8ed8a4e26253fca18e511b6aeccc960fd06511f15e86c8c8819c03e`；ZIP 大小 `9,667,482` 字节，SHA-256 为 `2d469fafa9c310c590e6aa96e76abd88cc5df37767b03bfe73df95286acb0451`。
- v1.0.0 仅发布未签名 Windows x64 便携包，未生成 MSI/NSIS 安装器；解压版 EXE 的 Authenticode 状态为 `NotSigned`，不得标记为已签名 Release。
- v1.0.0 便携包包含 EXE、WebView2Loader.dll、README.txt、THIRD_PARTY_NOTICES.md、Lucide ISC 许可、Microsoft WebView2 许可，以及按锁定依赖生成的完整第三方许可正文与 MPL-2.0 源码获取信息。
- 历史 0.10.0 与 0.10.0-final EXE 的 Authenticode 状态为 `NotSigned`。
- Phase 2 便携目录：`outputs/LUMEN-Launcher-0.10.0-Phase2-Windows-x64/`；ZIP：`outputs/LUMEN-Launcher-0.10.0-Phase2-Windows-x64.zip`；校验清单：`outputs/SHA256SUMS-0.10.0-Phase2.txt`。
- Phase 2 EXE 大小 `31,683,584` 字节，SHA-256 为 `e90ffb6bb616523965ba10c5398599158f02994592205a7432717c46235551ce`；ZIP SHA-256 为 `76adcef9972c86462db146480b265292db86aa35ee1136162ba628bf3cd57760`。
- 解压版 Phase 2 EXE 的 Authenticode 状态为 `NotSigned`；本次为未签名交付包，不得标记为已签名 Release。
- 既有 `outputs/LUMEN-Launcher-0.9.0-Windows-x64.zip`、`outputs/LUMEN-Launcher-0.10.0-Windows-x64*`、`outputs/LUMEN-Launcher-0.10.0-Phase2-Windows-x64*` 与既有校验文件保持不变。
- 后续若需发布已签名安装包，必须先获得受信任 Windows 代码签名证书，完成 EXE/安装器签名与时间戳，并通过 `Get-AuthenticodeSignature` 验证为有效。

## 当前边界

- 不支持 NeoForge、CurseForge、离线账号、自定义认证服务器、内置 Client Secret 或游戏内自动登录。
- 不提供跨 Minecraft 版本或跨 Loader 整合包迁移、云端同步、自动更新通道或跨会话日志分析。
- 当前不包含资源包、Shader、世界存档或独立实例概览详情页。
- 下载页处理 Vanilla 安装任务，不提供全局暂停、历史下载队列或跨重启继续下载。
