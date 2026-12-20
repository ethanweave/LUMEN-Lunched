# LUMEN Launcher 项目状态

## 当前基线

- 版本：`0.8.0`
- Forge 0.8.0 功能与既有 Vanilla、Fabric、Quilt、Modrinth 和整合包能力保持不变。
- Microsoft 账号默认登录方式：Authorization Code Flow + PKCE，系统浏览器授权 + localhost 回调。
- 备用登录方式：Device Code Flow。
- Refresh Token：仅保存到 Windows Credential Manager。

## Microsoft 登录实现状态

已实现并经自动化验证：

- `consumers` 授权端点、S256 PKCE、随机 state 与一次性授权码交换。
- 系统默认浏览器自动打开与重试。
- IPv4/IPv6 回环监听、`http://localhost:{port}/callback`、Host/state/重复参数校验和 10 分钟超时。
- 授权成功后复用现有 Xbox Live、XSTS、Minecraft Services、游戏所有权与 Profile 链路。
- Token 交换失败、用户拒绝、取消、超时、浏览器打开失败、state 错误和网络错误的明确提示与清理。
- 授权完成后的主窗口聚焦和登录弹窗自动关闭。
- `LUMEN_MICROSOFT_CLIENT_ID` 编译期注入；运行时覆盖优先级高于编译期值。
- 普通用户界面不再显示 Client ID 手动配置流程。

真实账号验收进度：

- LUMEN 自有 Client ID：`f9f983dc-c679-4528-b2ea-76230e429351`。
- 已在 Entra 配置仅个人 Microsoft 账户、公共客户端/本机平台、`http://localhost/callback` 和“允许公共客户端流”；未创建 Client Secret。
- 独立 Auth Test Release 已嵌入该 Client ID，位于 `outputs/LUMEN-Launcher-0.8.0-AuthTest-Windows-x64/`，SHA-256 为 `B064C8400A89A9D9CF09CEE88B9586F934DFEAB0C36A41E1B87A54C23BAAA675`。
- 使用真实 Microsoft 账号验证了浏览器登录、localhost 回调、Token 交换、Xbox Live 与 XSTS。
- Minecraft Services `authentication/login_with_xbox` 返回 403。Minecraft 官方 [Java Edition Game Service API Review or Application Process](https://help.minecraft.net/hc/en-us/articles/16254801392141-New-Java-Edition-Game-Service-API-Review-or-Application-Process)确认新应用必须经人工审核并加入允许列表；审核通过前无法继续 Profile、所有权、Refresh Token 保存及游戏启动验收。
- 失败路径未保存账号元数据或 Refresh Token；现有 0.8.0 正式发行包保持不变。

## 需要用户在 Microsoft 网页完成

1. 打开 [Azure 应用注册](https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade) 或 [Microsoft Entra 管理中心](https://entra.microsoft.com/)，为 LUMEN 注册自己的应用。
2. 支持的账户类型选择包含个人 Microsoft 账户的选项。`consumers` 端点用于个人账号登录。
3. 在“身份验证”中添加平台 `Mobile and desktop applications`，重定向 URI 填写 `http://localhost/callback`。
4. 将“允许公共客户端流”设为“是”，不要创建 Client Secret。
5. OAuth 请求使用 `XboxLive.signin offline_access`。按 [官方应用注册说明](https://aka.ms/AppRegInfo) 核对应用配置。
6. 不要把其他启动器的 Client ID 填入 LUMEN。
7. 向 [Minecraft 官方应用审核页面](https://aka.ms/mce-reviewappid) 提交 LUMEN 自己的应用审核。Entra 注册成功不代表 Minecraft Services 已授权，审核通过前可能返回 `Invalid app registration`。

## 当前外部阻塞与后续验收

1. 使用 LUMEN 自有 Client ID 向 <https://aka.ms/mce-reviewappid> 提交 Minecraft Java Edition 第三方启动器应用审核，并等待加入允许列表；提交材料应如实说明 LUMEN 是独立 Rust/Tauri 启动器，不冒用其他启动器身份。
2. 审核通过后重新运行现有 Auth Test Release，继续验证：
   - Minecraft Services 身份认证
   - Minecraft Profile 与游戏所有权
   - Refresh Token 安全保存及重启自动刷新
   - 使用真实正版账号启动并进入游戏世界
3. 在 Minecraft Services 明确允许之前，不改用其他启动器的 Client ID，也不通过切换非公开端点绕过应用审核。

## 当前验证

- Rust：`86 passed / 0 failed / 8 ignored`
- 认证测试包含真实 localhost HTTP 回调、实际 `oauth2` 授权码 Token 请求体、取消、超时、拒绝授权、交换失败与完整模拟认证链。
- 错误处理会区分网络超时、连接和请求传输失败，并能从服务端 `errorMessage` 中安全识别 `Invalid app registration`；原始服务端文本和凭据不会显示或写入日志。
- 前端：`tsc --noEmit` 与 Vite 生产构建通过。
- 桌面端：带 LUMEN Client ID 的 `pnpm tauri build --no-bundle` 成功，release EXE 可正常启动并完成真实 Microsoft 到 Minecraft Services 的认证尝试。
- 模拟测试结果不计为真实 Microsoft 或 Minecraft 账号认证成功。
