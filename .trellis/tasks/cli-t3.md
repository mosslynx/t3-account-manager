<!-- mini-trellis-task:1 -->

# Task

- ID: cli-t3
- Status: completed
- Permission: implement
- Created: 2026-12-14T05:59:55.544Z
- Updated: 2026-12-14T06:18:32.420Z

## Title

> 统一账号库、本地 CLI 切换、T3 实例增删与加密导入导出

## Goal

> 在 Account Manager 中建立 DPAPI 加密账号库，支持 Codex 与 AGY 账号增删与纳管、一键切换本机 CLI、按 T3 Code 源码契约增删 T3 实例，以及口令加密的跨电脑导入导出（可选包含静态代理配置）

## Scope

> tools/account_vault.py, tools/test_account_vault.py, tools/static_routes.py, tools/check_ui.py, src-tauri/src/, src/, README.md, release/

## References

> README.md
> src-tauri/src/network.rs
> src-tauri/src/usage.rs
> tools/static_routes.py

## Completion

> 账号库增删、纳管、本地 Codex/AGY CLI 切换、T3 实例增删与撤销、含/不含代理配置的加密导入导出全部通过隔离单测和 UI 回归
> AGY 用量查询补齐 SSH_CONNECTION 与 token 同步，现有静态代理与用量功能无回退
> 前端构建、Python 单测、Playwright 回归、cargo fmt、cargo test、release 构建与交付 EXE 一致，README 已同步更新

## Steps

### 1

- Status: completed

#### Title

> 实现加密账号库、CLI 切换与便携迁移包引擎

#### Check

> tools/test_account_vault.py 全部通过，覆盖 DPAPI 存储、Codex/AGY 凭据校验、本机 CLI 切换备份与 Keyring 同步、.t3pack 加密导入导出（含/不含代理配置）与端口冲突重映射

#### Result

> 已实现 tools/account_vault.py 与 tools/test_account_vault.py，5 项隔离单测全部通过（DPAPI 存储与脱敏、Codex/AGY 凭据校验、本机 CLI 切换自动备份与 AGY Keyring 同步、.t3pack Scrypt+AES-256-GCM 导入导出含/不含线路与端口冲突自动重映射）。

### 2

- Status: completed

#### Title

> 实现 Rust 账号管理命令、登录流与 T3 实例增删同步

#### Check

> cargo test 通过新增 accounts 隔离测试，覆盖 T3 锁检查、ID 校验、Codex homePath 与 AGY 实文件同步、projectSettingsOverrides 清理、默认槽位保护与撤销

#### Result

> 已实现 src-tauri/src/accounts.rs 并在 main.rs 注册 14 个账号/同步/导入导出命令，cargo test --locked 15 项全通过，覆盖 T3 锁保护、ID 正则校验、Codex homePath 与 AGY 实文件双处同步、projectSettingsOverrides 联动清理、默认槽位保护、撤销及停用实例。

### 3

- Status: completed

#### Title

> 修复 AGY 独立额度查询并补齐测试

#### Check

> cargo test 通过 usage 隔离测试，确认 AGY 查询注入 SSH_CONNECTION 并从 antigravity-acp 同步 token 到 usage-home

#### Result

> 已更新 src-tauri/src/usage.rs 参照 T3 antigravityUsageLimits.ts 注入 SSH_CONNECTION 并在查询前从 antigravity-acp 同步实文件 token 至 usage-home，cargo test --locked 16 项全通过（含新增 syncs_agy_acp_token_into_usage_home 隔离测试）。

### 4

- Status: completed

#### Title

> 构建前端账号库、CLI 切换与导入导出界面

#### Check

> npm run build 通过，无 TypeScript 或打包错误，支持账号纳管、新增、分层删除、CLI 切换、T3 同步和 .t3pack 导入导出弹窗

#### Result

> 已实现 src/Accounts.tsx 并集成至 src/main.tsx 与 src/style.css，支持账号库纳管、新增（登录/凭据文件）、编辑、分层删除、本地 Codex/AGY CLI 切换、T3 实例同步/撤销，以及可选含静态代理配置的 .t3pack 加密导出与预览导入；npm run build 一次通过。

### 5

- Status: completed

#### Title

> 扩展 UI 回归测试并更新文档

#### Check

> python -X utf8 tools/check_ui.py 全量通过并刷新预览图，README.md 已更新账号管理与导入导出说明

#### Result

> tools/check_ui.py 全量通过并刷新 release/vault.png 等预览图，覆盖账号库渲染、AGY 本地 CLI 切换、T3 加入/仅从 T3 移除、凭据文件导入、可选含代理配置的导出与解密预览/端口重映射导入及 920x650 无横向溢出；README.md 已同步更新。

### 6

- Status: completed

#### Title

> 执行全量构建、测试与交付验收

#### Check

> npm run build、Python 全部测试、cargo fmt --check、cargo test --release --locked 与 release/account-manager.exe 校验一致

#### Result

> npm run build、test_static_routes.py (6/6)、test_account_vault.py (5/5)、check_ui.py、cargo fmt --check、cargo test --release --locked --include-ignored (18/18，含双站出口与 Codex/AGY 独立真实额度 local:false)、cargo build --release --locked 全部通过，且 release/account-manager.exe 与构建产物 SHA256 一致 (3F20EEEB275D2A8A4C3BB427CF235CF118BEC66C7F45EF9871AE8BF4C901156B)。

## History

### 2026-12-14T06:02:22.648Z

> Step 1: completed
> 已实现 tools/account_vault.py 与 tools/test_account_vault.py，5 项隔离单测全部通过（DPAPI 存储与脱敏、Codex/AGY 凭据校验、本机 CLI 切换自动备份与 AGY Keyring 同步、.t3pack Scrypt+AES-256-GCM 导入导出含/不含线路与端口冲突自动重映射）。

### 2026-12-14T06:05:01.140Z

> Step 2: completed
> 已实现 src-tauri/src/accounts.rs 并在 main.rs 注册 14 个账号/同步/导入导出命令，cargo test --locked 15 项全通过，覆盖 T3 锁保护、ID 正则校验、Codex homePath 与 AGY 实文件双处同步、projectSettingsOverrides 联动清理、默认槽位保护、撤销及停用实例。

### 2026-12-14T06:05:40.488Z

> Step 3: completed
> 已更新 src-tauri/src/usage.rs 参照 T3 antigravityUsageLimits.ts 注入 SSH_CONNECTION 并在查询前从 antigravity-acp 同步实文件 token 至 usage-home，cargo test --locked 16 项全通过（含新增 syncs_agy_acp_token_into_usage_home 隔离测试）。

### 2026-12-14T06:08:11.438Z

> Step 4: completed
> 已实现 src/Accounts.tsx 并集成至 src/main.tsx 与 src/style.css，支持账号库纳管、新增（登录/凭据文件）、编辑、分层删除、本地 Codex/AGY CLI 切换、T3 实例同步/撤销，以及可选含静态代理配置的 .t3pack 加密导出与预览导入；npm run build 一次通过。

### 2026-12-14T06:11:40.341Z

> Step 5: completed
> tools/check_ui.py 全量通过并刷新 release/vault.png 等预览图，覆盖账号库渲染、AGY 本地 CLI 切换、T3 加入/仅从 T3 移除、凭据文件导入、可选含代理配置的导出与解密预览/端口重映射导入及 920x650 无横向溢出；README.md 已同步更新。

### 2026-12-14T06:18:31.812Z

> Step 6: completed
> npm run build、test_static_routes.py (6/6)、test_account_vault.py (5/5)、check_ui.py、cargo fmt --check、cargo test --release --locked --include-ignored (18/18，含双站出口与 Codex/AGY 独立真实额度 local:false)、cargo build --release --locked 全部通过，且 release/account-manager.exe 与构建产物 SHA256 一致 (3F20EEEB275D2A8A4C3BB427CF235CF118BEC66C7F45EF9871AE8BF4C901156B)。

### 2026-12-14T06:18:32.420Z

> Completion verification: 已交付并验证统一账号库、本地 Codex/AGY CLI 一键切换、按 T3 Code 源码契约增删实例与撤销、可选含静态代理配置的 .t3pack 加密导入导出，以及 AGY 独立用量查询修复；全部单测、UI 回归、实机只读验证与发布包 SHA256 校验通过。
