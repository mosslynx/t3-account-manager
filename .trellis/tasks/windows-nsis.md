<!-- mini-trellis-task:1 -->

# Task

- ID: windows-nsis
- Status: completed
- Permission: implement
- Created: 2026-12-14T07:34:36.126Z
- Updated: 2026-12-14T07:50:53.475Z

## Title

> 零外部依赖单文件原生化与 Windows NSIS 安装包

## Goal

> 彻底移除 Python、pywin32、psutil、cryptography 与 Clash Verge/verge-mihomo.exe 硬依赖，全量迁入 Rust 原生实现（含内置 --bridge 静态代理桥接、DPAPI、凭据管理器、Scrypt+AES-GCM .t3pack、环境自动探测与前置可配），解耦无 T3 环境，并打包独立 Windows NSIS 安装程序

## Scope

> src-tauri/, src/, package.json, tools/check_ui.py, README.md, release/

## References

> src-tauri/Cargo.toml
> src-tauri/src/routes.rs
> src-tauri/src/accounts.rs
> src-tauri/tauri.conf.json

## Completion

> 运行时彻底零 Python 依赖与零 Mihomo 外部依赖，内置 --bridge 支持直连 SOCKS5 与可配置前置代理链式转发并通过本地模拟与实机双站出口测试
> 纯 Rust DPAPI 账号库、Keyring 同步、.t3pack 加密迁移包兼容既有数据格式并通过全部单测
> 新电脑未安装 T3 Code 时账号管理与网络配置仍可正常使用，支持环境体检与前置代理配置
> 成功生成独立 Windows NSIS 安装包（release/Account-Manager-Setup.exe）及便携 EXE，全量单测与 UI 回归通过，README 已同步更新

## Steps

### 1

- Status: completed

#### Title

> 升级 Cargo 依赖并实现 Windows 原生 FFI 与环境探测模块

#### Check

> cargo check 通过，win32.rs 与 env_config.rs 隔离测试通过（DPAPI 往返、CLI/T3 路径探测、环境配置读写）

#### Result

> Cargo 依赖已升级并锁定（tokio/base64/aes-gcm/scrypt/windows-sys），实现 win32.rs（DPAPI/CredReadW/CredWriteW/文件对话框/进程管理）与 env_config.rs（环境配置与自动探测），cargo test 21 项全通过。

### 2

- Status: completed

#### Title

> 实现内置 Rust 代理桥接（--bridge）与零 Python 静态线路管理

#### Check

> cargo test 通过 bridge 与 routes 隔离测试（本地 mock SOCKS5 直连与链式转发、断连拒绝、DPAPI 线路读写、回滚与冲突保护）

#### Result

> 已实现内置零依赖异步 HTTP→SOCKS5 桥接 bridge.rs（--bridge 无头子进程，支持直连与前置代理链式转发、失败闭环不回退）及纯 Rust routes.rs（兼容已有 DPAPI upstreams.dpapi、System32 curl 双站核验与失败回滚）；cargo test 24 项单元及实机 live_routes (1.83s) 全通过。

### 3

- Status: completed

#### Title

> 实现纯 Rust 账号库、CLI 切换与 .t3pack 加密引擎并移除 Python 调用

#### Check

> cargo test 通过 vault 与 accounts 全量隔离测试（兼容已有 vault.dpapi 与 .t3pack 格式、AGY 列表导入、T3 同步与缓存初始化），源码无 Python 3.11 依赖

#### Result

> 已实现纯 Rust vault.rs（DPAPI 账号库、Keyring 同步、Scrypt+AES-256-GCM .t3pack 与线路合并重映射）并移除 accounts.rs/routes.rs 中全部 Python 调用，catalog.rs 与 usage.rs 接入 env_config 自动探测；cargo test --release 25 项零警告全通过（含实机 vault.dpapi 原生解密与零 Python 引用检查）。

### 4

- Status: completed

#### Title

> 解耦无 T3 环境并构建前端环境体检与前置代理配置界面

#### Check

> npm run build 通过，无 T3 时账号管理与网络配置可正常打开与操作，支持切换前置代理/直连模式

#### Result

> 已解耦无 T3 Code 场景下的账号库与网络配置加载，并在 src/Routes.tsx 与 src/main.tsx 新增环境体检与前置代理/直连 SOCKS5 配置弹窗；npm run build 通过。

### 5

- Status: completed

#### Title

> 配置 Tauri v2 NSIS 安装包、更新 UI 回归测试与文档

#### Check

> tools/check_ui.py 全量通过，tauri.conf.json 配置 NSIS 打包，README.md 已更新零依赖安装包说明

#### Result

> 已安装 @tauri-apps/cli 并在 tauri.conf.json / package.json 配置 Windows NSIS 安装包（currentUser 免管理员 + WebView2 自动引导 + 中文向导），tools/check_ui.py 全量通过（含环境设置弹窗与直连/前置模式切换），README.md 已同步更新。

### 6

- Status: completed

#### Title

> 全量实机测试与生成交付安装包

#### Check

> cargo fmt --check、cargo test --release --include-ignored（含内置桥接双站出口与真实额度查询）通过，成功产出 release/Account-Manager-Setup.exe 与 release/account-manager.exe

#### Result

> cargo fmt --check、cargo test --release --locked --include-ignored (27/27，含纯 Rust 内置桥接、双站出口与 Codex/多 AGY 真实额度)、check_ui.py 与 npm run installer 全部通过，产出 release/Account-Manager-Setup.exe (2.36 MiB, SHA256 6EDEF07E...) 与 src-tauri/target/release/account-manager.exe。

## History

### 2026-12-14T07:37:01.330Z

> Step 1: completed
> Cargo 依赖已升级并锁定（tokio/base64/aes-gcm/scrypt/windows-sys），实现 win32.rs（DPAPI/CredReadW/CredWriteW/文件对话框/进程管理）与 env_config.rs（环境配置与自动探测），cargo test 21 项全通过。

### 2026-12-14T07:39:22.257Z

> Step 2: completed
> 已实现内置零依赖异步 HTTP→SOCKS5 桥接 bridge.rs（--bridge 无头子进程，支持直连与前置代理链式转发、失败闭环不回退）及纯 Rust routes.rs（兼容已有 DPAPI upstreams.dpapi、System32 curl 双站核验与失败回滚）；cargo test 24 项单元及实机 live_routes (1.83s) 全通过。

### 2026-12-14T07:43:15.560Z

> Step 3: completed
> 已实现纯 Rust vault.rs（DPAPI 账号库、Keyring 同步、Scrypt+AES-256-GCM .t3pack 与线路合并重映射）并移除 accounts.rs/routes.rs 中全部 Python 调用，catalog.rs 与 usage.rs 接入 env_config 自动探测；cargo test --release 25 项零警告全通过（含实机 vault.dpapi 原生解密与零 Python 引用检查）。

### 2026-12-14T07:44:16.911Z

> Step 4: completed
> 已解耦无 T3 Code 场景下的账号库与网络配置加载，并在 src/Routes.tsx 与 src/main.tsx 新增环境体检与前置代理/直连 SOCKS5 配置弹窗；npm run build 通过。

### 2026-12-14T07:45:32.234Z

> Step 5: completed
> 已安装 @tauri-apps/cli 并在 tauri.conf.json / package.json 配置 Windows NSIS 安装包（currentUser 免管理员 + WebView2 自动引导 + 中文向导），tools/check_ui.py 全量通过（含环境设置弹窗与直连/前置模式切换），README.md 已同步更新。

### 2026-12-14T07:50:52.878Z

> Step 6: completed
> cargo fmt --check、cargo test --release --locked --include-ignored (27/27，含纯 Rust 内置桥接、双站出口与 Codex/多 AGY 真实额度)、check_ui.py 与 npm run installer 全部通过，产出 release/Account-Manager-Setup.exe (2.36 MiB, SHA256 6EDEF07E...) 与 src-tauri/target/release/account-manager.exe。

### 2026-12-14T07:50:53.475Z

> Completion verification: 已完成零外部依赖单文件原生化（纯 Rust DPAPI/Keyring/文件对话框/Scrypt+AES-GCM/内置 --bridge 静态代理桥接/环境自动探测与无 T3 解耦）并成功打包独立 Windows NSIS 安装程序（Account-Manager-Setup.exe），全部单测、UI 回归及实机验证通过。
