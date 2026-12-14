<!-- mini-trellis-task:1 -->

# Task

- ID: t3-proxy-monitor
- Status: completed
- Permission: implement
- Created: 2026-12-14T03:34:57.789Z
- Updated: 2026-12-14T03:54:15.295Z

## Title

> T3 Proxy Monitor 代理与用量管理

## Goal

> 移除会话切换，自动同步 T3 实例，按实例绑定代理、显示出口健康和独立用量

## Scope

> 应用、测试、文档和本机只读验证，不改动现有实例、登录与会话

## References

> README.md
> src-tauri/src/usage.rs

## Completion

> 交付仅包含代理和用量的程序，验证真实出口和可用的实例用量，标明多实例实测边界

## Steps

### 1

- Status: completed

#### Title

> 按实例核对额度与网络

#### Check

> 核对 AGY 的隔离查询，覆盖缺失、断路和代理配置异常，撤销会话命令注册

#### Result

> 12 项 Rust 测试通过，含真实双站出口、额度、非本地代理例外与多实例隔离。当前仅 1 个 AGY，专用目录登录检查失败，单默认实例的本机 CLI 数据已标记来源。会话命令和项目读取移除。

### 2

- Status: completed

#### Title

> 改版与交付

#### Check

> 测试自动同步、出口告警、绑定和用量，验证发布程序、文档和预览

#### Result

> 前端构建、界面回归（含多 AGY 模拟同步、故障暂停和恢复）、6 项 Python 测试、Rust 格式与 12 项测试（含真实出口及额度）和发布构建通过。发布 EXE 与构建 SHA256 相同。实机两个页面、5 个绑定、双站通过 2 条、10 条额度。默认 Codex 提示登录，AGY 标注本机 CLI 来源。T3 配置与加密线路文件校验值未变。README、预览与编码已核对。仅 1 个真实 AGY，多账号同时登录未实测。

## History

### 2026-12-14T03:39:50.074Z

> Step 1: completed
> 12 项 Rust 测试通过，含真实双站出口、额度、非本地代理例外与多实例隔离。当前仅 1 个 AGY，专用目录登录检查失败，单默认实例的本机 CLI 数据已标记来源。会话命令和项目读取移除。

### 2026-12-14T03:53:33.128Z

> Step 2: completed
> 前端构建、界面回归（含多 AGY 模拟同步、故障暂停和恢复）、6 项 Python 测试、Rust 格式与 12 项测试（含真实出口及额度）和发布构建通过。发布 EXE 与构建 SHA256 相同。实机两个页面、5 个绑定、双站通过 2 条、10 条额度。默认 Codex 提示登录，AGY 标注本机 CLI 来源。T3 配置与加密线路文件校验值未变。README、预览与编码已核对。仅 1 个真实 AGY，多账号同时登录未实测。

### 2026-12-14T03:54:15.295Z

> Completion verification: 已交付并验证代理与用量管理版本。实机 4 个 Codex 和 1 个 AGY，双站核验通过。多 AGY 仅模拟验证，单默认 AGY 额度来源已标注。
