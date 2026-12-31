# LUMEN 发布运维手册

本手册记录仓库保护、Tauri 更新私钥备份和恢复演练流程。文中不包含任何私钥、密码或凭据。`TAURI_SIGNING_PRIVATE_KEY` 用于签署更新包，与已停止使用的 Windows Authenticode 签名无关。

## 仓库保护

### `main` 分支

仓库规则集 `Protect main` 对 `refs/heads/main` 生效：

- 禁止删除和强推。
- 必须通过 Pull Request 合并；单人维护时审批数为 0。
- 合并前必须解决全部审查讨论。
- 必须通过 GitHub Actions 报告的 `verify-windows` 状态检查，且分支必须基于最新 `main`。
- 不配置绕过主体。管理员如需处置规则集本身，应记录原因并在处置后恢复。

### 发布标签

仓库规则集 `Protect release tags` 对 `refs/tags/v*` 生效，禁止删除、移动和强推。已发布版本只能通过新标签和新发行物修订，不得改写旧标签或覆盖旧资产。

### Dependabot

- `.github/dependabot.yml` 每周检查 `/src-tauri` 的 Cargo 依赖、根目录的 pnpm/npm 依赖和 GitHub Actions。
- 每个生态最多保留 5 个更新 PR；所有更新必须在 `verify-windows` 通过后合并。
- Dependabot alerts 与 Dependabot security updates 已在 GitHub 仓库设置中启用。
- 主版本升级不等于可直接合并；必须检查 API 变更、锁定文件、Rust 与前端测试、Clippy、TypeScript、Vite 和 Tauri Release 构建。

### 应急处理

不要通过移动发布标签、覆盖 Release 资产或关闭检查来规避失败。规则集确需临时调整时，应由仓库管理员记录原因、限制操作范围、完成修复后立即恢复，并在需要时发布新的补丁版本。

## 更新私钥与备份边界

Tauri updater 签名只依赖仓库外保存的 minisign 私钥和私钥密码；应用只内嵌公钥。丢失私钥或密码后，既有用户无法再安全验证同一密钥链的后续更新。

以下内容不能单独作为灾备：

- 仅保存本机密钥路径，而没有保存密钥内容。
- 仅保存绑定当前 Windows 用户和机器的 DPAPI 密码副本。
- 只保存应用内嵌公钥，不保存能够完成签名的私钥和密码。

一次可用备份必须能够恢复私钥内容和对应密码，并能通过下述恢复演练。备份应使用受强密码保护的加密保险库或组织批准的加密介质，解锁密码与备份分开保管。不得把私钥、密码、DPAPI blob 或导出后的明文放入仓库、Issue、构建日志或聊天。

备份持有人应在仓库外记录非敏感元数据：备份日期、密钥 ID、存储位置标签、下一次复核日期和最近一次恢复演练结果。密钥 ID 可以公开，但不能代替秘密本身。

## 受保护备份工具

`scripts/updater-key-backup.ps1` 要求 PowerShell 7，不支持缺少所需 .NET 加密 API 的 Windows PowerShell 5.1。它不接收命令行明文口令，而是使用 PowerShell 安全提示读取至少 16 个字符的恢复口令。它将私钥内容和 Tauri 签名口令写入 AES-256-GCM 加密负载，使用 PBKDF2-HMAC-SHA256 和 600,000 次迭代派生密钥；备份 JSON 只包含公开头字段、随机盐、随机 nonce、密文与认证标签。当前 DPAPI 文件保存 32 字节随机密码材料，仓库既有发布流程把该材料的 Base64 表示作为 Tauri 签名口令；工具在内存中按此约定转换并校验往返结果。

在准备加密备份的 Windows 开发环境，将目标路径指向独立离线介质。脚本要求当前密钥、DPAPI 密码、Node.js、pnpm 和仓库依赖可用：

```powershell
.\scripts\updater-key-backup.ps1 Create `
  -BackupPath "E:\LUMEN-Offline\updater-key-2026-12-31.lumen-backup.json"
```

`Create` 会：

- 拒绝覆盖已有文件。
- 在内存中读取私钥并解密当前 Windows 用户的 DPAPI 密码材料，再转换成仓库既有发布流程使用的 Tauri 口令。
- 安全提示输入并确认恢复口令。
- 写入加密备份后立即重新读取并解密，然后在临时目录用恢复出的材料重新签名测试文件，并用仓库内嵌公钥验证签名。
- 如果后置验证失败，删除本次生成但未通过验证的备份。

恢复口令应保存在与备份分离的密码管理器或离线记录中；备份与该口令不能存放在同一份可同时取得的介质上。

在隔离 Windows 环境或失窃后的新机器上，可以只读验证备份，不写出私钥文件：

```powershell
.\scripts\updater-key-backup.ps1 Verify `
  -BackupPath "E:\LUMEN-Offline\updater-key-2026-12-31.lumen-backup.json"
```

`Verify` 只在内存中解密，生成临时测试签名并验证，不恢复密钥文件。需要真正迁移签名能力时，把材料恢复到全新、私有的目录：

```powershell
.\scripts\updater-key-backup.ps1 Restore `
  -BackupPath "E:\LUMEN-Offline\updater-key-2026-12-31.lumen-backup.json" `
  -RestoreDirectory "$env:USERPROFILE\.tauri"
```

`Restore` 拒绝覆盖已有文件，恢复 `lumen-launcher-updater.key`、原始 Tauri 封装格式的 `lumen-launcher-updater.key.pub`，并在新机器当前 Windows 用户的 DPAPI 中重新封装解码后的原始密码材料，生成 `lumen-launcher-updater.password.dpapi`。随后它从磁盘重新读取恢复结果并完成签名验证；验证失败会删除本次创建的文件。`Verify` 与 `Restore` 可使用 `-ExpectedVersion` 显式绑定演练版本，省略时使用当前 `package.json` 版本。

开发者可用合成数据运行工具自测，不需要也不读取真实密钥：

```powershell
.\scripts\updater-key-backup.ps1 SelfTest
```

## 恢复演练

恢复演练应在一次性 Windows 虚拟机、Windows Sandbox 或新的隔离 Windows 用户中完成，不复用开发机或正式用户的 Lumen 数据目录。

1. 准备当前仓库的干净检出、Node.js、pnpm 和 Rust/Tauri 构建依赖。
2. 从离线备份恢复私钥与密码到隔离环境，只让本次恢复进程读取。
3. 在当前 PowerShell 进程设置临时环境变量：

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY_PATH = "<RESTORED_KEY_PATH>"
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = "<RESTORED_PASSWORD>"
```

4. 生成一个不包含真实数据或秘密的测试文件，用恢复后的私钥签名：

```powershell
New-Item -ItemType Directory -Force .\work | Out-Null
Set-Content -LiteralPath .\work\updater-recovery-drill.bin -Value "LUMEN updater recovery drill" -NoNewline
pnpm exec tauri signer sign .\work\updater-recovery-drill.bin --app-version 1.3.1
```

5. 使用仓库内嵌 updater 公钥验证测试签名，并强制比较签名中的版本：

```powershell
node .\scripts\verify-updater-signature.mjs `
  --file .\work\updater-recovery-drill.bin `
  --signature .\work\updater-recovery-drill.bin.sig `
  --expected-version 1.3.1
```

成功时应输出 `Updater signature valid`、密钥 ID、签名版本和 `prehashed`。它证明恢复出的私钥与当前 `src-tauri/tauri.conf.json` 内嵌公钥匹配，且签名绑定到指定版本。

6. 记录演练日期、仓库提交、密钥 ID 和成功或失败结果，不记录密码或私钥。关闭隔离环境或在其中清理临时文件并清除环境变量。

`scripts/verify-updater-signature.mjs` 还可用现有发行物做只读校验，但不能替代“从备份恢复后重新签名”的演练：

```powershell
node .\scripts\verify-updater-signature.mjs `
  --file .\outputs\LUMEN-Launcher-1.3.1-Windows-x64-Setup.exe `
  --signature .\outputs\LUMEN-Launcher-1.3.1-Windows-x64-Setup.exe.sig `
  --expected-version 1.3.1
```

## 密钥轮换

- **私钥或密码丢失：** 无法继续为既有客户端签发同密钥链更新。应明确说明影响，并通过人工重新安装或其他受信任渠道迁移。
- **私钥可能泄露但仍可使用：** 生成新密钥对，先发布一个由旧密钥签名、内嵌新公钥的过渡版本；客户端验证并安装过渡版本后，再由新密钥签发后续更新。
- **普通维护：** 不应仅因备份完成而轮换。轮换会改变客户端信任链，必须有迁移计划和独立验收。

任何轮换都不得移动已有 `v*` 标签、覆盖历史发行物或删除尚未完成迁移所需的旧公钥。
