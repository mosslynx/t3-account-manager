# T3 Code 代理、账号与用量管理器

Windows 本地工具，用于统一管理 Codex 与 Antigravity（AGY）账号库，支持一键切换本机 CLI 登录态、在 T3 Code 中增删与同步实例、按实例绑定静态代理、双站核验出口 IP、显示剩余额度，以及通过口令加密包（`.t3pack`）跨电脑导入导出账号与可选代理配置。刷新和查询额度不会发题，GPT 测试需要手动开始。

## 使用

1. 先启动 Clash，确认本机 7897 端口可用，再打开 [Account Manager](release/account-manager.exe)。程序会按需启动专用桥接。
2. 在「代理与用量」查看每个 T3 实例的出口 IP、验证状态和额度。黄绿色和紫色卡片用于筛选，橙色卡片统计已启用且通过核验的实例，点击可进入「网络配置」。眼睛按钮仅隐藏账号名与脱敏标识，代理地址仍然可见。
3. 在「账号管理」点击「纳管本机」可将当前 T3 实例及本机 CLI 登录态收录进加密账号库；也可点击「新增账号」选择代理线路启动 CLI 登录或直接导入凭据文件（`auth.json` / `antigravity-oauth-token`）。
4. 「刷新」会重新读取实例、核验出口并查询可用额度。行内刷新只查询该实例。没有打开编辑框且程序空闲时，每 15 秒检查一次 T3 实例配置，发现变化即刷新，约每 120 秒重新核验出口和更新额度。同步失败时保留上次列表，暂停查询和绑定。

[首页](release/accounts.png) · [账号管理](release/vault.png) · [多个 AGY 实例](release/multi.png) · [出口告警](release/warning.png) · [网络配置](release/network.png)。预览均使用模拟数据。

## 账号管理、本地 CLI 切换与跨电脑迁移

- **加密账号库**：账号凭据以 Windows DPAPI 按当前用户加密保存于 `%LOCALAPPDATA%\T3AccountManager\accounts\vault.dpapi`，界面仅展示脱敏标识，不回显原始令牌。
- **一键切换本地 CLI（Codex & AGY）**：
  - 切换前自动将原本地 CLI 凭据加密备份至 `accounts\cli-backups\`（按类型保留最近 10 份）。
  - **Codex**：原子写入 `%USERPROFILE%\.codex\auth.json`，不覆盖 `~/.codex/config.toml` 中的其他配置（若检测到 `requires_openai_auth = false` 会给出提示）。
  - **AGY**：原子写入 `%USERPROFILE%\.gemini\antigravity-cli\antigravity-oauth-token` 并同步更新 Windows 凭据管理器中的 `gemini:antigravity` 条目，确保普通终端与 SSH/文件存储模式均立即生效。
- **T3 Code 实例增删与同步**：
  - 严格按 T3 Code 源码契约执行：操作前检查 `server-owner.sqlite` 独占锁（需先完全退出 T3 桌面与后台服务），原子写入 `settings.json` 并回读校验，支持「撤销上次 T3 变更」。
  - **加入 / 同步 T3**：Codex 在 `%USERPROFILE%\.codex-profiles\<id>` 写入实文件 `auth.json` 并设置独立 `homePath`；AGY 在 `userdata\providers\antigravity\<sha256(id)>\` 写入实文件 `antigravity-acp\antigravity-oauth-token`、`antigravity-acp\settings.json` 及 `usage-home\.gemini\antigravity-cli\antigravity-oauth-token`（避免符号链接），同时启用 `enabled: true`、`AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1`，并初始化 `%T3CODE_HOME%\caches\<id>.json` 状态缓存使 T3 启动后即可直接选择模型。
  - **分层删除**：支持「仅从 T3 移除（保留账号库并清理 `projectSettingsOverrides` 残留）」或「彻底删除账号」；默认基础槽位（`codex` / `antigravity`）受保护不可从 T3 删除。
- **跨电脑导出 / 导入（`.t3pack`）**：
  - 导出支持勾选账号、**可选同时导出静态代理配置（关联线路或全部线路）**、以及可选导出后停用本机对应 T3 实例（避免两台电脑同时刷新 OAuth 互踢）。迁移包采用 `Scrypt + AES-256-GCM` 独立口令加密，剥离本机绝对路径。
  - 新电脑导入时先口令解密预览，支持冲突策略（跳过 / 覆盖 / 另存副本），可选合并代理线路（按新电脑 DPAPI 重加密；同出口自动去重，端口占用自动重映射至 `18084–18099` 并自动更新账号绑定），并可一键同步添加到新电脑的 T3 Code。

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

管理器读取 `%T3CODE_HOME%\userdata\settings.json`，未设环境变量时使用 `%USERPROFILE%\.t3\userdata\settings.json`。程序内嵌桥接与账号库脚本，依赖本机 `%LOCALAPPDATA%\Programs\Python\Python311\python.exe`、pywin32、psutil、cryptography、curl.exe 和 Clash Verge 的 verge-mihomo.exe。未添加开机启动项。

「添加线路」和「编辑线路」接受 SOCKS5 公网 IPv4、端口及认证信息。凭据由 Windows DPAPI 按当前用户加密，保存在 `%LOCALAPPDATA%\T3AccountManager\routes\upstreams.dpapi`。编辑时需要重新输入，界面不回显。保存会短暂重启专用桥接，双站验证通过后才替换加密配置，失败时尝试恢复原桥接。入口范围为 18082 至 18099。

可用 `python -X utf8 tools/static_routes.py verify` 复核出口，或使用 `release/start-routes.cmd` 启动桥接，后者依赖 release 和 tools 的相对位置。批量迁移仅用于旧入口 18080 或未配置代理的实例。完全退出 T3 后，`python -X utf8 tools/bind_routes.py apply` 会验证线路并批量保存，`python -X utf8 tools/bind_routes.py undo` 可恢复迁移前绑定。批量撤销记录与界面的单实例记录独立。

## 构建与验证

前端位于 `src/`，Rust 的实例读取、绑定、账号同步、桥接调用和用量查询位于 `src-tauri/src/`，桥接与加密账号库脚本位于 `tools/static_routes.py` 和 `tools/account_vault.py`。安装依赖后运行 `npm run package`，产物为 `src-tauri/target/release/account-manager.exe`，交付目录中的副本需要另行更新。

界面回归使用 Python Playwright 和 Chromium，自动生成预览图。带 `--include-ignored` 的 Rust 测试会访问本机真实线路和额度服务。

    npm run build
    python -X utf8 tools/check_ui.py
    python -X utf8 tools/test_static_routes.py
    python -X utf8 tools/test_account_vault.py
    cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
    cargo test --release --locked --manifest-path src-tauri/Cargo.toml -- --include-ignored --skip diagnostic::tests::live_gpt
    cargo build --release --locked --manifest-path src-tauri/Cargo.toml
