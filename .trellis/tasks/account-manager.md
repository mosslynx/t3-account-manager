<!-- mini-trellis-task:1 -->

# Task

- ID: account-manager
- Status: completed
- Permission: implement
- Created: 2026-12-14T03:13:14.489Z
- Updated: 2026-12-14T03:29:22.475Z

## Title

> Account Manager 静态代理配置

## Goal

> 在程序中管理现有加密静态代理，自动启动桥接，显示真实出口并支持按账号选择

## Scope

> 桌面应用、现有桥接组件及隔离测试、说明与本机只读验证，保持现有分配及凭据

## References

> README.md
> tools/static_routes.py

## Completion

> 两条原有线路与五个实例在交付程序内可见且真实出口验证成功，编辑和异常路径有测试

## Steps

### 1

- Status: completed

#### Title

> 接入加密线路管理和出口验证

#### Check

> 验证既有线路、安全回显、启动、编辑、失败保护和冲突处理

#### Result

> 6 项隔离测试通过，覆盖加密读写、冲突、回滚、添加、自动启动和前置不可用。Rust 内嵌组件经两站核对本机两条出口通过，未改现有绑定或凭据。

### 2

- Status: completed

#### Title

> 实现程序网络配置及实例选择

#### Check

> 回归界面、选择与验证流程，核对实际配置和代理出口

#### Result

> 界面回归通过，覆盖两种窗口、出口异常阻断、编辑表单不回显和账号选择。两条现有线路实测双站通过，五个实例与加密配置文件哈希未变。另用隔离目录、临时端口和模拟出口验证真实 Mihomo 启动、进程归属及重启。

### 3

- Status: completed

#### Title

> 生成并验收交付内容

#### Check

> 重建静态代理版本、检查窗口、文档和文件一致性

#### Result

> 发布构建与交付 EXE 哈希一致。18 项 Rust、6 项 Python、UI 回归、格式和 UTF-8 检查通过。首次窗口脚本因中文编码错误未匹配，改为 UTF-8 后实测 1 个 AGY 和 4 个 Codex 各显示对应 IP、10 条额度与默认 Codex 登录提示。交付版点击验证后两条线路均双站通过。

### 4

- Status: completed

#### Title

> 增加账号管理与配置迁移

#### Check

> 此项已取消。检查程序、编译注册和使用说明均不包含本次撤回的账号新增、删除、导入和导出功能。

#### Result

> 按用户要求取消，已撤回账号增删、导入导出相关注册、辅助改动和说明。检查 src、src-tauri/src、README 均无对应入口，cargo fmt 通过。

## History

### 2026-12-14T03:16:47.874Z

> Step 1: completed
> 6 项隔离测试通过，覆盖加密读写、冲突、回滚、添加、自动启动和前置不可用。Rust 内嵌组件经两站核对本机两条出口通过，未改现有绑定或凭据。

### 2026-12-14T03:19:39.798Z

> Step 2: completed
> 界面回归通过，覆盖两种窗口、出口异常阻断、编辑表单不回显和账号选择。两条现有线路实测双站通过，五个实例与加密配置文件哈希未变。另用隔离目录、临时端口和模拟出口验证真实 Mihomo 启动、进程归属及重启。

### 2026-12-14T03:21:48.685Z

> Adopted: 增加账号增删和配置导入导出
> Previous task (old checks no longer apply to affected steps):
> <!-- mini-trellis-task:1 -->
> 
> # Task
> 
> - ID: account-manager
> - Status: active
> - Permission: implement
> - Created: 2026-12-14T03:13:14.489Z
> - Updated: 2026-12-14T03:19:40.108Z
> 
> ## Title
> 
> > Account Manager 静态代理配置
> 
> ## Goal
> 
> > 在程序中管理现有加密静态代理，自动启动桥接，显示真实出口并支持按账号选择
> 
> ## Scope
> 
> > 桌面应用、现有桥接组件及隔离测试、说明与本机只读验证，保持现有分配及凭据
> 
> ## References
> 
> > README.md
> > tools/static_routes.py
> 
> ## Completion
> 
> > 两条原有线路与五个实例在交付程序内可见且真实出口验证成功，编辑和异常路径有测试
> 
> ## Steps
> 
> ### 1
> 
> - Status: completed
> 
> #### Title
> 
> > 接入加密线路管理和出口验证
> 
> #### Check
> 
> > 验证既有线路、安全回显、启动、编辑、失败保护和冲突处理
> 
> #### Result
> 
> > 6 项隔离测试通过，覆盖加密读写、冲突、回滚、添加、自动启动和前置不可用。Rust 内嵌组件经两站核对本机两条出口通过，未改现有绑定或凭据。
> 
> ### 2
> 
> - Status: completed
> 
> #### Title
> 
> > 实现程序网络配置及实例选择
> 
> #### Check
> 
> > 回归界面、选择与验证流程，核对实际配置和代理出口
> 
> #### Result
> 
> > 界面回归通过，覆盖两种窗口、出口异常阻断、编辑表单不回显和账号选择。两条现有线路实测双站通过，五个实例与加密配置文件哈希未变。另用隔离目录、临时端口和模拟出口验证真实 Mihomo 启动、进程归属及重启。
> 
> ### 3
> 
> - Status: in_progress
> 
> #### Title
> 
> > 生成并验收交付内容
> 
> #### Check
> 
> > 重建程序、检查新窗口、文档和文件一致性
> 
> #### Result
> 
> > 
> 
> ## History
> 

### 2026-12-14T03:25:04.242Z

> Adopted: 用户取消账号增删及导入导出，保留静态线路管理与现有功能
> Previous task (old checks no longer apply to affected steps):
> <!-- mini-trellis-task:1 -->
> 
> # Task
> 
> - ID: account-manager
> - Status: active
> - Permission: implement
> - Created: 2026-12-14T03:13:14.489Z
> - Updated: 2026-12-14T03:22:03.304Z
> 
> ## Title
> 
> > Account Manager 静态代理与账号管理
> 
> ## Goal
> 
> > 在程序中管理现有加密静态代理，自动启动桥接，显示真实出口并支持按账号选择、账号增删与配置导入导出
> 
> ## Scope
> 
> > 桌面应用、现有桥接组件及隔离测试、说明与本机只读验证，保持现有分配及凭据，账号配置写入仅通过用户在程序内确认
> 
> ## References
> 
> > README.md
> > tools/static_routes.py
> 
> ## Completion
> 
> > 两条原有线路与五个实例在交付程序内可见且真实出口验证成功，编辑、账号增删、导入导出和异常路径有测试
> 
> ## Steps
> 
> ### 1
> 
> - Status: completed
> 
> #### Title
> 
> > 接入加密线路管理和出口验证
> 
> #### Check
> 
> > 验证既有线路、安全回显、启动、编辑、失败保护和冲突处理
> 
> #### Result
> 
> > 6 项隔离测试通过，覆盖加密读写、冲突、回滚、添加、自动启动和前置不可用。Rust 内嵌组件经两站核对本机两条出口通过，未改现有绑定或凭据。
> 
> ### 2
> 
> - Status: completed
> 
> #### Title
> 
> > 实现程序网络配置及实例选择
> 
> #### Check
> 
> > 回归界面、选择与验证流程，核对实际配置和代理出口
> 
> #### Result
> 
> > 界面回归通过，覆盖两种窗口、出口异常阻断、编辑表单不回显和账号选择。两条现有线路实测双站通过，五个实例与加密配置文件哈希未变。另用隔离目录、临时端口和模拟出口验证真实 Mihomo 启动、进程归属及重启。
> 
> ### 3
> 
> - Status: pending
> 
> #### Title
> 
> > 生成并验收交付内容
> 
> #### Check
> 
> > 重建含全部功能的程序、检查窗口、文档和文件一致性
> 
> #### Result
> 
> > 
> 
> ### 4
> 
> - Status: in_progress
> 
> #### Title
> 
> > 增加账号管理与配置迁移
> 
> #### Check
> 
> > 通过隔离写入测试和界面测试核对新增、删除、导入导出、冲突保护和敏感信息排除
> 
> #### Result
> 
> > 
> 
> ## History
> 

### 2026-12-14T03:25:54.060Z

> Step 4: completed
> 按用户要求取消，已撤回账号增删、导入导出相关注册、辅助改动和说明。检查 src、src-tauri/src、README 均无对应入口，cargo fmt 通过。

### 2026-12-14T03:29:06.782Z

> Step 3: completed
> 发布构建与交付 EXE 哈希一致。18 项 Rust、6 项 Python、UI 回归、格式和 UTF-8 检查通过。首次窗口脚本因中文编码错误未匹配，改为 UTF-8 后实测 1 个 AGY 和 4 个 Codex 各显示对应 IP、10 条额度与默认 Codex 登录提示。交付版点击验证后两条线路均双站通过。

### 2026-12-14T03:29:22.475Z

> Completion verification: 程序内静态代理配置已交付。保留现有账号、加密配置和绑定，双站验证及界面实测通过。账号导入导出、增删已取消。
