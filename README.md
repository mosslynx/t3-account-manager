# T3 Code 代理、账号与用量管理器

Windows 本地工具，用于统一管理 Codex 与 Antigravity（AGY）账号库，支持一键切换本机 CLI 登录态、在 T3 Code 中增删与同步实例、按实例绑定静态代理、双站核验出口 IP、显示剩余额度，以及通过口令加密包（`.t3pack`）跨电脑导入导出账号与可选代理配置。刷新和查询额度不会发题，GPT 测试需要手动开始。

## 使用（零外部依赖，开箱即用）

本程序已将加密账号库、Windows 凭据管理器同步、`.t3pack` 跨机加解密以及静态代理桥接（`--bridge`）全部原生编译进单个可执行文件，**新电脑无需安装 Python、pip 依赖或 Clash Verge / Mihomo**。

1. 在新电脑直接运行 Windows 安装包 [Account-Manager-Setup.exe](release/Account-Manager-Setup.exe)（支持当前用户免管理员安装与直接覆盖升级，自动创建开始菜单/桌面快捷方式并检测 WebView2；所有账号库、线路与环境配置独立保存在 `%LOCALAPPDATA%\T3AccountManager\`，覆盖升级不会丢失数据），或直接运行绿色便携版 [account-manager.exe](release/account-manager.exe)。
2. 如果新电脑尚未安装或尚未启动过 T3 Code，打开程序后仍可直接使用 **「账号管理」** 和 **「网络配置」**（导入 `.t3pack` 迁移包、启动内置代理桥接、一键切换本机 Codex / AGY CLI）。
3. 在「网络配置 → 环境设置」中可查看本机环境体检状态，并自由切换 **「经前置代理链式转发（默认 Clash 7897，可改端口）」** 或 **「直连静态 SOCKS5（无需 Clash）」**，也支持自定义 Codex / AGY / T3 路径。
4. 在「代理与用量」查看每个 T3 实例的出口 IP、验证状态和额度。黄绿色和紫色卡片用于筛选，橙色卡片统计已启用且通过核验的实例，点击可进入「网络配置」。眼睛按钮仅隐藏账号名与脱敏标识，代理地址仍然可见。
5. 「刷新」会重新读取实例、核验出口并查询可用额度。行内刷新只查询该实例。没有打开编辑框且程序空闲时，每 15 秒检查一次 T3 实例配置，发现变化即刷新，约每 120 秒重新核验出口和更新额度。同步失败时保留上次列表，暂停查询和绑定。

[首页](release/accounts.png) · [账号管理](release/vault.png) · [多个 AGY 实例](release/multi.png) · [出口告警](release/warning.png) · [网络配置](release/network.png)。预览均使用模拟数据。

## 账号管理、本地 CLI 切换与跨电脑迁移

- **加密账号库与多格式批量导入**：账号凭据以 Windows DPAPI 按当前用户加密保存于 `%LOCALAPPDATA%\T3AccountManager\accounts\vault.dpapi`，界面仅展示脱敏标识，不回显原始令牌。新增账号支持**独立洁净 Chrome / Edge 隔离登录**（全新临时 `--user-data-dir`，自动同步注入所选静态线路代理 `--proxy-server`，确保网页登录与 CLI 换 Token 全程走同一静态 IP，登录完自动清理临时浏览器目录，避免多账号串号与「设备登录账号过多」），也支持**多选多个独立文件**或导入单个批量导出文件，原生兼容 `auth.json` / `antigravity-oauth-token`、**sub2api（单条或批量 `accounts[]`）**、**CPA (CLIProxyAPI) 扁平 JSON** 与 AGY Tool JSON 列表，自动识别 Codex / AGY 平台、无损转换并跨文件去重。
- **批量选择与批量管理**：账号列表支持表头全选/半选、单行勾选与 `Shift + 点击` 区间连选，选中后可一键**批量设置静态线路（可选同步更新已加入的 T3 实例代理）**、**批量同步/加入 T3**、**批量导出预选**与**批量分层删除**（仅从 T3 移除或彻底删除，自动保护默认槽位）。
- **一键切换本地 CLI（Codex & AGY）**：
  - 切换前自动将原本地 CLI 凭据加密备份至 `accounts\cli-backups\`（按类型保留最近 10 份）。
  - **Codex**：原子写入 `%USERPROFILE%\.codex\auth.json`，不覆盖 `~/.codex/config.toml` 中的其他配置（若检测到 `requires_openai_auth = false` 会给出提示）。
  - **AGY**：原子写入 `%USERPROFILE%\.gemini\antigravity-cli\antigravity-oauth-token` 并同步更新 Windows 凭据管理器中的 `gemini:antigravity` 条目，确保普通终端与 SSH/文件存储模式均立即生效。
- **T3 Code 实例增删与同步**：
  - 严格按 T3 Code 源码契约执行：操作前检查 `server-owner.sqlite` 独占锁（需先完全退出 T3 桌面与后台服务），原子写入 `settings.json` 并回读校验，支持「撤销上次 T3 变更」。
  - **加入 / 同步 T3**：Codex 在 `%USERPROFILE%\.codex-profiles\<id>` 写入实文件 `auth.json` 并设置独立 `homePath`；AGY 在 `userdata\providers\antigravity\<sha256(id)>\` 写入实文件 `antigravity-acp\antigravity-oauth-token`、`antigravity-acp\settings.json` 及 `usage-home\.gemini\antigravity-cli\antigravity-oauth-token`（避免符号链接），同时启用 `enabled: true`、`AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1`，并初始化 `%T3CODE_HOME%\caches\<id>.json` 状态缓存使 T3 启动后即可直接选择模型。
  - **分层删除**：支持「仅从 T3 移除（保留账号库并清理 `projectSettingsOverrides` 残留）」或「彻底删除账号」；默认基础槽位（`codex` / `antigravity`）受保护不可从 T3 删除。
- **多格式导出 / 跨电脑迁移**：
  - **加密迁移包（`.t3pack`）**：支持勾选账号、**可选同时导出静态代理配置（关联线路或全部线路）**、以及可选导出后停用本机对应 T3 实例（避免多端同时刷新 OAuth 互踢）。采用 `Scrypt + AES-256-GCM` 独立口令加密，剥离本机绝对路径。
  - **外部工具直用格式**：支持一键反向导出为 **CPA (CLIProxyAPI) 独立 JSON 目录（每号一文件）**、**sub2api 批量 JSON（单文件 `accounts[]`）** 与 **AGY Tool 列表 JSON（`[{ email, refresh_token }]`）**，方便直接给 CPA / sub2api / AGY Tool 复用（附明文凭据安全提醒）。
  - 新电脑导入 `.t3pack` 时先口令解密预览，支持冲突策略（跳过 / 覆盖 / 另存副本），可选合并代理线路（按新电脑 DPAPI 重加密；同出口自动去重，端口占用自动重映射至 `18084–18099` 并自动更新账号绑定），并可一键同步添加到新电脑的 T3 Code。

## GPT 推理测试

在「代理与用量」点击 Codex 行的「测 GPT」，核对账号和预期出口，再点「开始测试」。每次测试会消耗模型额度。仅打开弹窗不会调用模型。出口异常、实例停用或共享目录时无法测试。

程序复核实例配置、代理绑定及双站出口，通过该实例的 Codex CLI 在临时目录运行一次 GPT-6.3 Astra 任务，指定 `persistent`。测试采用只读沙箱，忽略用户 CLI 配置，不写入 T3 对话。管理器显示算式、排列、余数和组合计数四题的逐题结果和耗时。关闭弹窗后不保留成绩。[测试结果预览](release/gpt.png)使用模拟数据。

如果收到 Astra 拒绝 `disabled` 的错误，界面会标明参数不兼容。登录、限额、连接异常和无法解析的回复不计零分。测试只反映当前调用表现，无法核实服务端路由、实际推理强度或账号是否被降级。

## 如何判断代理是否正常

本机 AGY 使用 HTTP 入口 18082，Codex 使用 18083。每条专用线路通过 Clash 7897 连接对应的 SOCKS5 上游，失败时停止转发。T3 实例只保存无凭据的本地地址。可以给多个实例分别指定不同线路，也可以共用线路。编辑共用线路会影响所有绑定实例。

「验证出口 IP」通过每条本机入口分别访问 ipify 和 AWS。两个站点返回的 IP 都与配置地址一致才算通过。界面在没有实测值时标注「预期」。端口连通只表示能建立 TCP 连接。出口核验反映检测时该入口的出口，无法证明每次 T3 请求的实际路径或当前登录身份。

- Clash 或桥接不可用、出口不一致、存在非本地代理例外时，程序告警并暂停对应的额度查询。告警不会中断 T3 的会话。
- 未绑定、自定义代理和可能回退的旧入口 18080 无法确认固定出口，暂停查询。自定义输入只接受无凭据的 HTTP 或 SOCKS5 地址。留空保存会移除实例代理并继承环境。
- 代理变量含凭据、重复、缺失部分字段或无法安全解析时，实例只读。修改绑定会保留 NO_PROXY，检查服务锁和原配置，写入后回读。可在对应实例撤销最近一次绑定修改。

## 如何看额度

最多同时查询两个实例。停用和只读实例跳过查询。彩条显示剩余百分比，超过 30% 为绿色，超过 10% 至 30% 为黄色，10% 及以下为红色。5h 和周分别表示 5 小时窗口和周窗口。悬停查看本地重置时间，行内刷新按钮显示上次查询时间。倒计时每 15 秒更新，横线表示缺少有效时间，「待刷新」表示需重新查询才能确认重置后的额度。

- Codex 通过本机 app-server 的 `account/rateLimits/read` 按实例目录查询。共享目录无法确认归属。登录异常只影响对应行。
- AGY 参照 T3 Code 源码逻辑，查询前按实例 ID 将 `antigravity-acp\antigravity-oauth-token` 同步至 `usage-home\.gemini\antigravity-cli\antigravity-oauth-token`，并注入 `SSH_CONNECTION` 与文件存储变量调用 `agy usage --json`，分组显示 Gemini 和 Claude/GPT。存在多个 AGY 时禁用本机默认额度回退，避免额度串号。
- 仅有一个默认 AGY 实例且专用目录尚无凭据时，可回退显示「本机 CLI · 未核实实例归属」作为参考。

## 本机环境与线路维护

管理器默认自动探测 T3 Code（`%T3CODE_HOME%` 或 `%USERPROFILE%\.t3`）、`codex.exe` 与 `agy.exe`，也支持在「网络配置 → 环境设置」中手动指定路径，配置保存在 `%LOCALAPPDATA%\T3AccountManager\env.json`。

程序内置轻量级 Rust 代理桥接（通过自身 `--bridge` 后台子进程运行，关闭主窗口后继续服务 T3），配置经匿名 `stdin` 管道传入不落明文文件，断线即停止转发不回退。支持「经前置代理链式转发（默认 `127.0.0.1:7897`，端口可改）」与「直连静态 SOCKS5（无需 Clash）」两种模式，仅依赖 Windows 系统自带的 `System32\curl.exe` 做双站出口复核。未添加开机启动项。

「添加线路」和「编辑线路」接受自定义线路名称（备注）、SOCKS5 公网 IPv4、端口及认证信息。凭据由 Windows DPAPI 按当前用户加密，保存在 `%LOCALAPPDATA%\T3AccountManager\routes\upstreams.dpapi`，线路名称保存在 `routes\labels.json` 并随 `.t3pack` 一起迁移。仅修改线路名称时无需重填账密或重启桥接；修改 IP、端口或凭据时会短暂重启内置桥接（并自动接管旧版 `verge-mihomo` 遗留桥接），双站验证通过后才替换加密配置，失败时尝试恢复原桥接。无实例与账号绑定的额外线路（`18084–18099`）支持在编辑框中直接删除。入口范围为 18082 至 18099。

## 构建与打包安装包

前端位于 `src/`，全部核心逻辑（实例读取、代理绑定、内置 `--bridge` 桥接、DPAPI 账号库、`.t3pack` 加密与用量查询）位于 `src-tauri/src/`。运行 `npm run installer` 可生成标准 Windows NSIS 安装程序（`src-tauri/target/release/bundle/nsis/Account Manager_0.2.8_x64-setup.exe`），运行 `npm run package` 可生成绿色单文件 `src-tauri/target/release/account-manager.exe`。

    npm run build
    python -X utf8 tools/check_ui.py
    cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
    cargo test --release --locked --manifest-path src-tauri/Cargo.toml -- --include-ignored --skip diagnostic::tests::live_gpt
    npm run installer
