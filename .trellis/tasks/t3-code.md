<!-- mini-trellis-task:1 -->

# Task

- ID: t3-code
- Status: completed
- Permission: implement
- Created: 2026-12-14T01:01:26.845Z
- Updated: 2026-12-14T03:10:38.479Z

## Title

> T3 Code 账号切换器与静态代理

## Goal

> 交付 Windows 上可用的 Codex 和 AGY 实例切换器，按实例管理网络、展示用量并验证切换结果

## Scope

> 工作区内的应用、测试、文档及隔离验证环境，另含用户指定的本机两类实例网络绑定、分流桥和出口测试。真实登录和业务会话切换由用户在应用内发起。允许专用测试会话验证初始化和强度。

## References

> AGENTS.md

## Completion

> 可查看两类实例、管理代理并切换所选会话，失败不误报，交付可运行程序和验证说明

## Steps

### 1

- Status: completed

#### Title

> 核对本机 T3 实例、项目及线程接口

#### Check

> 核对配置结构、CLI 查询结果与错误边界，区分未验证能力

#### Result

> T3 0.1.16 配置包含 4 个 Codex 和 1 个 AGY。当前目录未注册，查询已注册项目成功。thread list 返回数组，configure 读取 instanceId/model/options，旧 projection_threads 为空。未修改现有线程。

### 2

- Status: completed

#### Title

> 实现 Windows 桌面程序和实例发现

#### Check

> 可构建和启动，读取现有两类实例，不输出敏感配置

#### Result

> 发布构建成功，Windows UI Automation 在应用窗口读取到五个实例操作按钮和两类服务，2 项配置边界测试通过。

### 3

- Status: completed

#### Title

> 实现网络绑定和线程切换

#### Check

> 隔离测试验证代理配置保留、冲突拒绝、切换和回读，使用真实 CLI 验证可用操作。已知静态桥接入口切换前必须检查 Clash 和桥接端口，任一失败阻止切换

#### Result

> 隔离测试验证网络修改与撤销、冲突拒绝、Clash 前置顺序和桥接端口失败阻断、忙碌会话保护及实例模型强度回读。真实只读 CLI 核对 5 个实例、11 个项目和 42 条会话。沿用步骤 8 的专用项目切换实测。

### 4

- Status: completed

#### Title

> 完成打包、说明和验收

#### Check

> 重跑自动检查和本机集成检查，区分已验证与待实测能力

#### Result

> npm 构建、Prettier、cargo fmt、17 项 Rust 测试（含本机查询）、界面回归、发布构建通过。release/account-manager.exe 与构建产物 SHA256 相同。启动交付文件实测 5 个额度刷新按钮、10 条额度和 1 个认证提示。README 已区分额度、登录身份与出口验证。

### 5

- Status: completed

#### Title

> 验证真实双账号登录、额度和出口隔离

#### Check

> 经授权的两类测试账号分别验证身份、真实出口及故障行为，记录额度来源

#### Result

> 本机只读身份检查确认 3 个独立 Codex 目录登录身份与各自标签匹配，AGY login --status 提供另一个登录身份，合计 4 个不同身份。默认 Codex 未登录，异常按行显示。Codex account/rateLimits/read 和 agy usage --json 查询成功。两站复核 18082、18083 出口均符合对换目标。断链模拟和专用会话的实际进程端口见步骤 7，未对正常会话做故障注入。

### 6

- Status: completed

#### Title

> 重做大胆视觉层和交互层级

#### Check

> 验证高对比配色、彩色筛选卡、真实配置计数、实例列表、网络和会话页以及弹窗布局

#### Result

> 交付版窗口实测 5 个实例按钮和 10 条额度，包含 Codex、AGY 两组模型和单独的登录异常。用模拟数据验证 1100×750、920×650、筛选搜索与隐藏、网络配置、初始化和切换弹窗，更新 release 预览图。

### 7

- Status: completed

#### Title

> 将对换后的静态出口分配给本机 AGY 和 Codex 并验证

#### Check

> 为两类服务配置不同的本机入口，经 Clash 分别验证出口及断链行为，回读 T3 的实例绑定，区分真实进程与独立出口测试。保留其他实例和会话，不在仓库或日志保存凭据。

#### Result

> T3 退出时批量保存并回读 5 个实例，重启后再次核对 15 个代理变量。双站查验两条不同出口均符合对换目标。模拟断前置或上游时请求失败。获准在独立测试项目用 t3 thread start 实测，AGY 与一个 Codex 分别返回 AGY_OK 和 CODEX_OK，同时观察到 T3 子进程 agy.exe 连接 18082、codex.exe 连接 18083。未改已有会话。

### 8

- Status: completed

#### Title

> 实例初始化和思考强度检查

#### Check

> 按目标实例和模型核对已完成对话及思考强度，缺少时提供独立测试入口。应用并回读强度，验证未就绪、失败与成功路径，在专用项目做真实 CLI 测试。

#### Result

> 专用测试项目执行真实初始化，Codex 对应模型由未完成变为已完成，切到 AGY 再回 Codex 均回读 high。14 项测试含失败路径通过。模拟界面验证确认发送和检查状态重置。

### 9

- Status: completed

#### Title

> 按实例展示用量与重置时间

#### Check

> 通过本机两类 CLI 查询，按窗口显示剩余额度、重置时间，支持刷新。验证实际返回、缺失和失败处理，不展示或持久化认证信息。

#### Result

> 17 项 Rust 测试全部通过。实查三个独立 Codex 和一个 AGY 的 5h 及周额度，AGY 分两组，其中一项缺重置时间。默认 Codex 返回认证错误。模拟页面覆盖空值、失败、单行和全局刷新、并发上限及过期响应。仅传递额度窗口或安全错误描述。

## History

### 2026-12-14T01:02:37.227Z

> Step 1: completed
> T3 0.1.16 配置包含 4 个 Codex 和 1 个 AGY。当前目录未注册，查询已注册项目成功。thread list 返回数组，configure 读取 instanceId/model/options，旧 projection_threads 为空。未修改现有线程。

### 2026-12-14T01:08:08.429Z

> Step 2: completed
> 发布构建成功，Windows UI Automation 在应用窗口读取到五个实例操作按钮和两类服务，2 项配置边界测试通过。

### 2026-12-14T01:32:09.327Z

> Step 3: completed
> 隔离测试通过：代理保存、既有配置替换、撤销、冲突和端口探测均有测试；切换测试覆盖成功回读、繁忙拒绝、陈旧状态拒绝和并发失败。真实 T3 CLI 只读核对 10 个项目、39 条会话，未修改真实会话或设置。

### 2026-12-14T01:36:27.222Z

> Step 4: completed
> npm build、cargo test --release --locked（9 项含真实 T3 只读检查）和 release 构建均通过。输出 src-tauri/target/release/account-manager.exe（约 10.7 MB），README 已记录运行方式、代理与会话边界。窗口 UIA 曾读取到 5 个实例、Codex/Antigravity 计数和网络页面；隐藏窗口重复探测存在渲染时序波动，不影响可见窗口验证。

### 2026-12-14T02:06:34.521Z

> Adopted: 大胆配色和视觉重做，补足现有静态代理对 Clash 的前置依赖
> Previous task (old checks no longer apply to affected steps):
> <!-- mini-trellis-task:1 -->
> 
> # Task
> 
> - ID: t3-code
> - Status: active
> - Permission: implement
> - Created: 2026-12-14T01:01:26.845Z
> - Updated: 2026-12-14T01:56:25.718Z
> 
> ## Title
> 
> > T3 Code 账号切换器与静态代理
> 
> ## Goal
> 
> > 交付 Windows 上可用的 Codex 和 AGY 实例切换器，按实例管理网络并验证切换结果
> 
> ## Scope
> 
> > 工作区内的应用、测试、文档及隔离验证环境。真实登录和切换由用户在应用内发起。
> 
> ## References
> 
> > AGENTS.md
> 
> ## Completion
> 
> > 可查看两类实例、管理代理并切换所选会话，失败不误报，交付可运行程序和验证说明
> 
> ## Steps
> 
> ### 1
> 
> - Status: completed
> 
> #### Title
> 
> > 核对本机 T3 实例、项目及线程接口
> 
> #### Check
> 
> > 核对配置结构、CLI 查询结果与错误边界，区分未验证能力
> 
> #### Result
> 
> > T3 0.1.16 配置包含 4 个 Codex 和 1 个 AGY。当前目录未注册，查询已注册项目成功。thread list 返回数组，configure 读取 instanceId/model/options，旧 projection_threads 为空。未修改现有线程。
> 
> ### 2
> 
> - Status: completed
> 
> #### Title
> 
> > 实现 Windows 桌面程序和实例发现
> 
> #### Check
> 
> > 可构建和启动，读取现有两类实例，不输出敏感配置
> 
> #### Result
> 
> > 发布构建成功，Windows UI Automation 在应用窗口读取到五个实例操作按钮和两类服务，2 项配置边界测试通过。
> 
> ### 3
> 
> - Status: completed
> 
> #### Title
> 
> > 实现网络绑定和线程切换
> 
> #### Check
> 
> > 隔离测试验证代理配置保留、冲突拒绝、切换和回读，使用真实 CLI 验证可用操作
> 
> #### Result
> 
> > 隔离测试通过：代理保存、既有配置替换、撤销、冲突和端口探测均有测试；切换测试覆盖成功回读、繁忙拒绝、陈旧状态拒绝和并发失败。真实 T3 CLI 只读核对 10 个项目、39 条会话，未修改真实会话或设置。
> 
> ### 4
> 
> - Status: completed
> 
> #### Title
> 
> > 完成打包、说明和验收
> 
> #### Check
> 
> > 重跑自动检查和本机集成检查，区分已验证与待实测能力
> 
> #### Result
> 
> > npm build、cargo test --release --locked（9 项含真实 T3 只读检查）和 release 构建均通过。输出 src-tauri/target/release/account-manager.exe（约 10.7 MB），README 已记录运行方式、代理与会话边界。窗口 UIA 曾读取到 5 个实例、Codex/Antigravity 计数和网络页面；隐藏窗口重复探测存在渲染时序波动，不影响可见窗口验证。
> 
> ### 5
> 
> - Status: pending
> 
> #### Title
> 
> > 验证真实双账号登录、额度和出口隔离
> 
> #### Check
> 
> > 经授权的两类测试账号分别验证身份、真实出口及故障行为，记录额度来源
> 
> #### Result
> 
> > 
> 
> ## History
> 

### 2026-12-14T02:08:07.939Z

> Step 3: completed
> 10 项含 CLI 只读检查通过，隔离测试验证 Clash 不可达时不连接桥接，桥接不可达时拒绝，不改变其他代理路径。

### 2026-12-14T02:14:36.823Z

> Step 6: completed
> 前端构建通过。模拟数据检查了 1100×750 和 920×650 版面、服务筛选、搜索、隐藏账号名、网络错误提示、会话选择与确认弹窗，最小窗口核对按钮与标题同屏。新版 Windows EXE 窗口实测筛选出 4 个 Codex 和 1 个 Antigravity，网络编辑、隐藏账号名、会话页可打开。

### 2026-12-14T02:15:32.563Z

> Step 4: completed
> 交付 release/account-manager.exe，与构建文件 SHA256 一致。前端构建、模拟交互、真实 Windows 窗口只读交互与格式检查通过。Rust 测试 10/10，含本机 T3 只读检查，5 个实例、10 个项目、39 条会话。README 已更新。真实登录、切换、额度和实际出口留待第 5 步。

### 2026-12-14T02:23:18.982Z

> Adopted: 用户要求对换两条静态代理，在项目中配置并应用到 T3 Code 验证
> Previous task (old checks no longer apply to affected steps):
> <!-- mini-trellis-task:1 -->
> 
> # Task
> 
> - ID: t3-code
> - Status: active
> - Permission: implement
> - Created: 2026-12-14T01:01:26.845Z
> - Updated: 2026-12-14T02:17:43.988Z
> 
> ## Title
> 
> > T3 Code 账号切换器与静态代理
> 
> ## Goal
> 
> > 交付 Windows 上可用的 Codex 和 AGY 实例切换器，按实例管理网络并验证切换结果
> 
> ## Scope
> 
> > 工作区内的应用、测试、文档及隔离验证环境。真实登录和切换由用户在应用内发起。
> 
> ## References
> 
> > AGENTS.md
> 
> ## Completion
> 
> > 可查看两类实例、管理代理并切换所选会话，失败不误报，交付可运行程序和验证说明
> 
> ## Steps
> 
> ### 1
> 
> - Status: completed
> 
> #### Title
> 
> > 核对本机 T3 实例、项目及线程接口
> 
> #### Check
> 
> > 核对配置结构、CLI 查询结果与错误边界，区分未验证能力
> 
> #### Result
> 
> > T3 0.1.16 配置包含 4 个 Codex 和 1 个 AGY。当前目录未注册，查询已注册项目成功。thread list 返回数组，configure 读取 instanceId/model/options，旧 projection_threads 为空。未修改现有线程。
> 
> ### 2
> 
> - Status: completed
> 
> #### Title
> 
> > 实现 Windows 桌面程序和实例发现
> 
> #### Check
> 
> > 可构建和启动，读取现有两类实例，不输出敏感配置
> 
> #### Result
> 
> > 发布构建成功，Windows UI Automation 在应用窗口读取到五个实例操作按钮和两类服务，2 项配置边界测试通过。
> 
> ### 3
> 
> - Status: completed
> 
> #### Title
> 
> > 实现网络绑定和线程切换
> 
> #### Check
> 
> > 隔离测试验证代理配置保留、冲突拒绝、切换和回读，使用真实 CLI 验证可用操作。已知静态桥接入口切换前必须检查 Clash 和桥接端口，任一失败阻止切换
> 
> #### Result
> 
> > 10 项含 CLI 只读检查通过，隔离测试验证 Clash 不可达时不连接桥接，桥接不可达时拒绝，不改变其他代理路径。
> 
> ### 4
> 
> - Status: completed
> 
> #### Title
> 
> > 完成打包、说明和验收
> 
> #### Check
> 
> > 重跑自动检查和本机集成检查，区分已验证与待实测能力
> 
> #### Result
> 
> > 交付 release/account-manager.exe，与构建文件 SHA256 一致。前端构建、模拟交互、真实 Windows 窗口只读交互与格式检查通过。Rust 测试 10/10，含本机 T3 只读检查，5 个实例、10 个项目、39 条会话。README 已更新。真实登录、切换、额度和实际出口留待第 5 步。
> 
> ### 5
> 
> - Status: in_progress
> 
> #### Title
> 
> > 验证真实双账号登录、额度和出口隔离
> 
> #### Check
> 
> > 经授权的两类测试账号分别验证身份、真实出口及故障行为，记录额度来源
> 
> #### Result
> 
> > 
> 
> ### 6
> 
> - Status: completed
> 
> #### Title
> 
> > 重做大胆视觉层和交互层级
> 
> #### Check
> 
> > 验证高对比配色、彩色筛选卡、真实配置计数、实例列表、网络和会话页以及弹窗布局
> 
> #### Result
> 
> > 前端构建通过。模拟数据检查了 1100×750 和 920×650 版面、服务筛选、搜索、隐藏账号名、网络错误提示、会话选择与确认弹窗，最小窗口核对按钮与标题同屏。新版 Windows EXE 窗口实测筛选出 4 个 Codex 和 1 个 Antigravity，网络编辑、隐藏账号名、会话页可打开。
> 
> ## History
> 

### 2026-12-14T02:24:03.115Z

> Step 3: completed
> 三个本地桥接端口均执行 Clash 前置检查。含新增分流回归断言和本机只读检查的 10 项 Rust 测试通过。

### 2026-12-14T02:40:53.465Z

> Step 7: completed
> T3 退出时批量保存并回读 5 个实例，重启后再次核对 15 个代理变量。双站查验两条不同出口均符合对换目标。模拟断前置或上游时请求失败。获准在独立测试项目用 t3 thread start 实测，AGY 与一个 Codex 分别返回 AGY_OK 和 CODEX_OK，同时观察到 T3 子进程 agy.exe 连接 18082、codex.exe 连接 18083。未改已有会话。

### 2026-12-14T02:41:30.957Z

> Step 6: completed
> 重跑模拟数据页面测试，双入口标签、搜索、隐私、端口错误、会话与弹窗检查通过。配置回读为 4 Codex 和 1 AGY。

### 2026-12-14T02:41:50.467Z

> Step 4: completed
> 分流版发布文件与构建哈希匹配，前端构建及模拟交互、格式、UTF-8、Rust 10 项含 T3 只读测试均通过。启动脚本实测复用已运行的端口并验证两路出口。README 更新。两条真实测试消息通过，账号身份及额度未单独核查。

### 2026-12-14T02:51:45.486Z

> Adopted: 用户要求切换前先检查目标实例的测试对话和思考强度，并明确开始实现
> Previous task (old checks no longer apply to affected steps):
> <!-- mini-trellis-task:1 -->
> 
> # Task
> 
> - ID: t3-code
> - Status: active
> - Permission: implement
> - Created: 2026-12-14T01:01:26.845Z
> - Updated: 2026-12-14T02:41:50.467Z
> 
> ## Title
> 
> > T3 Code 账号切换器与静态代理
> 
> ## Goal
> 
> > 交付 Windows 上可用的 Codex 和 AGY 实例切换器，按实例管理网络并验证切换结果
> 
> ## Scope
> 
> > 工作区内的应用、测试、文档及隔离验证环境，另含用户指定的本机两类实例网络绑定、分流桥和出口测试。真实登录和切换由用户在应用内发起。
> 
> ## References
> 
> > AGENTS.md
> 
> ## Completion
> 
> > 可查看两类实例、管理代理并切换所选会话，失败不误报，交付可运行程序和验证说明
> 
> ## Steps
> 
> ### 1
> 
> - Status: completed
> 
> #### Title
> 
> > 核对本机 T3 实例、项目及线程接口
> 
> #### Check
> 
> > 核对配置结构、CLI 查询结果与错误边界，区分未验证能力
> 
> #### Result
> 
> > T3 0.1.16 配置包含 4 个 Codex 和 1 个 AGY。当前目录未注册，查询已注册项目成功。thread list 返回数组，configure 读取 instanceId/model/options，旧 projection_threads 为空。未修改现有线程。
> 
> ### 2
> 
> - Status: completed
> 
> #### Title
> 
> > 实现 Windows 桌面程序和实例发现
> 
> #### Check
> 
> > 可构建和启动，读取现有两类实例，不输出敏感配置
> 
> #### Result
> 
> > 发布构建成功，Windows UI Automation 在应用窗口读取到五个实例操作按钮和两类服务，2 项配置边界测试通过。
> 
> ### 3
> 
> - Status: completed
> 
> #### Title
> 
> > 实现网络绑定和线程切换
> 
> #### Check
> 
> > 隔离测试验证代理配置保留、冲突拒绝、切换和回读，使用真实 CLI 验证可用操作。已知静态桥接入口切换前必须检查 Clash 和桥接端口，任一失败阻止切换
> 
> #### Result
> 
> > 三个本地桥接端口均执行 Clash 前置检查。含新增分流回归断言和本机只读检查的 10 项 Rust 测试通过。
> 
> ### 4
> 
> - Status: completed
> 
> #### Title
> 
> > 完成打包、说明和验收
> 
> #### Check
> 
> > 重跑自动检查和本机集成检查，区分已验证与待实测能力
> 
> #### Result
> 
> > 分流版发布文件与构建哈希匹配，前端构建及模拟交互、格式、UTF-8、Rust 10 项含 T3 只读测试均通过。启动脚本实测复用已运行的端口并验证两路出口。README 更新。两条真实测试消息通过，账号身份及额度未单独核查。
> 
> ### 5
> 
> - Status: pending
> 
> #### Title
> 
> > 验证真实双账号登录、额度和出口隔离
> 
> #### Check
> 
> > 经授权的两类测试账号分别验证身份、真实出口及故障行为，记录额度来源
> 
> #### Result
> 
> > 
> 
> ### 6
> 
> - Status: completed
> 
> #### Title
> 
> > 重做大胆视觉层和交互层级
> 
> #### Check
> 
> > 验证高对比配色、彩色筛选卡、真实配置计数、实例列表、网络和会话页以及弹窗布局
> 
> #### Result
> 
> > 重跑模拟数据页面测试，双入口标签、搜索、隐私、端口错误、会话与弹窗检查通过。配置回读为 4 Codex 和 1 AGY。
> 
> ### 7
> 
> - Status: completed
> 
> #### Title
> 
> > 将对换后的静态出口分配给本机 AGY 和 Codex 并验证
> 
> #### Check
> 
> > 为两类服务配置不同的本机入口，经 Clash 分别验证出口及断链行为，回读 T3 的实例绑定，区分真实进程与独立出口测试。保留其他实例和会话，不在仓库或日志保存凭据。
> 
> #### Result
> 
> > T3 退出时批量保存并回读 5 个实例，重启后再次核对 15 个代理变量。双站查验两条不同出口均符合对换目标。模拟断前置或上游时请求失败。获准在独立测试项目用 t3 thread start 实测，AGY 与一个 Codex 分别返回 AGY_OK 和 CODEX_OK，同时观察到 T3 子进程 agy.exe 连接 18082、codex.exe 连接 18083。未改已有会话。
> 
> ## History
> 

### 2026-12-14T02:59:06.046Z

> Step 8: completed
> 专用测试项目执行真实初始化，Codex 对应模型由未完成变为已完成，切到 AGY 再回 Codex 均回读 high。14 项测试含失败路径通过。模拟界面验证确认发送和检查状态重置。

### 2026-12-14T02:59:49.702Z

> Adopted: 用户要求参照截图增加用量显示
> Previous task (old checks no longer apply to affected steps):
> <!-- mini-trellis-task:1 -->
> 
> # Task
> 
> - ID: t3-code
> - Status: active
> - Permission: implement
> - Created: 2026-12-14T01:01:26.845Z
> - Updated: 2026-12-14T02:59:06.046Z
> 
> ## Title
> 
> > T3 Code 账号切换器与静态代理
> 
> ## Goal
> 
> > 交付 Windows 上可用的 Codex 和 AGY 实例切换器，按实例管理网络并验证切换结果
> 
> ## Scope
> 
> > 工作区内的应用、测试、文档及隔离验证环境，另含用户指定的本机两类实例网络绑定、分流桥和出口测试。真实登录和业务会话切换由用户在应用内发起。允许专用测试会话验证初始化和强度。
> 
> ## References
> 
> > AGENTS.md
> 
> ## Completion
> 
> > 可查看两类实例、管理代理并切换所选会话，失败不误报，交付可运行程序和验证说明
> 
> ## Steps
> 
> ### 1
> 
> - Status: completed
> 
> #### Title
> 
> > 核对本机 T3 实例、项目及线程接口
> 
> #### Check
> 
> > 核对配置结构、CLI 查询结果与错误边界，区分未验证能力
> 
> #### Result
> 
> > T3 0.1.16 配置包含 4 个 Codex 和 1 个 AGY。当前目录未注册，查询已注册项目成功。thread list 返回数组，configure 读取 instanceId/model/options，旧 projection_threads 为空。未修改现有线程。
> 
> ### 2
> 
> - Status: completed
> 
> #### Title
> 
> > 实现 Windows 桌面程序和实例发现
> 
> #### Check
> 
> > 可构建和启动，读取现有两类实例，不输出敏感配置
> 
> #### Result
> 
> > 发布构建成功，Windows UI Automation 在应用窗口读取到五个实例操作按钮和两类服务，2 项配置边界测试通过。
> 
> ### 3
> 
> - Status: pending
> 
> #### Title
> 
> > 实现网络绑定和线程切换
> 
> #### Check
> 
> > 隔离测试验证代理配置保留、冲突拒绝、切换和回读，使用真实 CLI 验证可用操作。已知静态桥接入口切换前必须检查 Clash 和桥接端口，任一失败阻止切换
> 
> #### Result
> 
> > 
> 
> ### 4
> 
> - Status: pending
> 
> #### Title
> 
> > 完成打包、说明和验收
> 
> #### Check
> 
> > 重跑自动检查和本机集成检查，区分已验证与待实测能力
> 
> #### Result
> 
> > 
> 
> ### 5
> 
> - Status: pending
> 
> #### Title
> 
> > 验证真实双账号登录、额度和出口隔离
> 
> #### Check
> 
> > 经授权的两类测试账号分别验证身份、真实出口及故障行为，记录额度来源
> 
> #### Result
> 
> > 
> 
> ### 6
> 
> - Status: pending
> 
> #### Title
> 
> > 重做大胆视觉层和交互层级
> 
> #### Check
> 
> > 验证高对比配色、彩色筛选卡、真实配置计数、实例列表、网络和会话页以及弹窗布局
> 
> #### Result
> 
> > 
> 
> ### 7
> 
> - Status: completed
> 
> #### Title
> 
> > 将对换后的静态出口分配给本机 AGY 和 Codex 并验证
> 
> #### Check
> 
> > 为两类服务配置不同的本机入口，经 Clash 分别验证出口及断链行为，回读 T3 的实例绑定，区分真实进程与独立出口测试。保留其他实例和会话，不在仓库或日志保存凭据。
> 
> #### Result
> 
> > T3 退出时批量保存并回读 5 个实例，重启后再次核对 15 个代理变量。双站查验两条不同出口均符合对换目标。模拟断前置或上游时请求失败。获准在独立测试项目用 t3 thread start 实测，AGY 与一个 Codex 分别返回 AGY_OK 和 CODEX_OK，同时观察到 T3 子进程 agy.exe 连接 18082、codex.exe 连接 18083。未改已有会话。
> 
> ### 8
> 
> - Status: completed
> 
> #### Title
> 
> > 实例初始化和思考强度检查
> 
> #### Check
> 
> > 按目标实例和模型核对已完成对话及思考强度，缺少时提供独立测试入口。应用并回读强度，验证未就绪、失败与成功路径，在专用项目做真实 CLI 测试。
> 
> #### Result
> 
> > 专用测试项目执行真实初始化，Codex 对应模型由未完成变为已完成，切到 AGY 再回 Codex 均回读 high。14 项测试含失败路径通过。模拟界面验证确认发送和检查状态重置。
> 
> ## History
> 

### 2026-12-14T03:06:38.177Z

> Step 9: completed
> 17 项 Rust 测试全部通过。实查三个独立 Codex 和一个 AGY 的 5h 及周额度，AGY 分两组，其中一项缺重置时间。默认 Codex 返回认证错误。模拟页面覆盖空值、失败、单行和全局刷新、并发上限及过期响应。仅传递额度窗口或安全错误描述。

### 2026-12-14T03:06:49.982Z

> Step 3: completed
> 隔离测试验证网络修改与撤销、冲突拒绝、Clash 前置顺序和桥接端口失败阻断、忙碌会话保护及实例模型强度回读。真实只读 CLI 核对 5 个实例、11 个项目和 42 条会话。沿用步骤 8 的专用项目切换实测。

### 2026-12-14T03:08:18.020Z

> Step 6: completed
> 交付版窗口实测 5 个实例按钮和 10 条额度，包含 Codex、AGY 两组模型和单独的登录异常。用模拟数据验证 1100×750、920×650、筛选搜索与隐藏、网络配置、初始化和切换弹窗，更新 release 预览图。

### 2026-12-14T03:08:55.635Z

> Step 4: completed
> npm 构建、Prettier、cargo fmt、17 项 Rust 测试（含本机查询）、界面回归、发布构建通过。release/account-manager.exe 与构建产物 SHA256 相同。启动交付文件实测 5 个额度刷新按钮、10 条额度和 1 个认证提示。README 已区分额度、登录身份与出口验证。

### 2026-12-14T03:10:27.608Z

> Step 5: completed
> 本机只读身份检查确认 3 个独立 Codex 目录登录身份与各自标签匹配，AGY login --status 提供另一个登录身份，合计 4 个不同身份。默认 Codex 未登录，异常按行显示。Codex account/rateLimits/read 和 agy usage --json 查询成功。两站复核 18082、18083 出口均符合对换目标。断链模拟和专用会话的实际进程端口见步骤 7，未对正常会话做故障注入。

### 2026-12-14T03:10:38.479Z

> Completion verification: 九项检查完成，已交付 release/account-manager.exe、模拟预览和 README。实测四个已登录身份、各自额度、两条出口及专用会话切换。默认目录 Codex 未登录，界面提示核对。
