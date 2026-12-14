<!-- mini-trellis-task:1 -->

# Task

- ID: gpt
- Status: completed
- Permission: implement
- Created: 2026-12-14T03:58:24.147Z
- Updated: 2026-12-14T04:17:48.950Z

## Title

> GPT 推理测试

## Goal

> 按 Codex 实例手动测试 GPT-6.3 Astra 的 Persistent 兼容性和固定题表现，分开呈现错误，避免推断账号风控

## Scope

> 管理器、测试、文档与本机验证。复用静态代理，隔离会话，不改登录、T3 与线路配置，不自动发题。

## References

> src-tauri/src/usage.rs
> src/main.tsx
> README.md

## Completion

> 可对指定 Codex 手动运行独立试题，显示参数和题目结果或明确原因，核验发布版本

## Steps

### 1

- Status: completed

#### Title

> 实现按实例的 GPT 请求与判分

#### Check

> 验证代理与实例校验、错误分类、判分和真实 CLI 响应

#### Result

> 双站验证、线路版本、拒绝误判和判分测试通过。手动通过首个独立 Codex 账号实测一次 GPT-6.3 Astra persistent，12 秒答对 4/4，未出现 disabled 报错。官方材料未核实后台降级推论。

### 2

- Status: completed

#### Title

> 接入界面与交付

#### Check

> 回归测试、发布构建与实机核对，更新说明和预览

#### Result

> UI 回归、前端和发布构建、Rust 格式及 15 项测试通过。另单独实测 1 次 GPT，常规回归排除重复计费。EXE 哈希一致，实机 4 个测 GPT 入口、确认弹窗、5 个绑定与 10 条额度通过。模拟截图与 README 已更新。

## History

### 2026-12-14T04:06:30.722Z

> Step 1: completed
> 双站验证、线路版本、拒绝误判和判分测试通过。手动通过首个独立 Codex 账号实测一次 GPT-6.3 Astra persistent，12 秒答对 4/4，未出现 disabled 报错。官方材料未核实后台降级推论。

### 2026-12-14T04:17:07.513Z

> Step 2: completed
> UI 回归、前端和发布构建、Rust 格式及 15 项测试通过。另单独实测 1 次 GPT，常规回归排除重复计费。EXE 哈希一致，实机 4 个测 GPT 入口、确认弹窗、5 个绑定与 10 条额度通过。模拟截图与 README 已更新。

### 2026-12-14T04:17:48.950Z

> Completion verification: 已交付 GPT 手动测试及说明。实测一个独立实例 12 秒 4/4，无 disabled 错误，不能证明账号或后台路由状态。真实配置和加密凭据文件校验值未变。
