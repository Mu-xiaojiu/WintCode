# AIHelper 架构 · 可靠性与安全

> 当前可靠性足以支撑开发环境 MVP，但发布、自包含运行、超时取消和自动化验收尚未闭环。

## 1. 已实现的可靠性边界

### Brain 子进程

- lazy spawn。
- stdout EOF 检测。
- 下次请求指数退避重启，最大 30 秒。
- 主动配置 respawn 不计入崩溃次数。
- App 退出时同步 kill。
- Prompt 串行化，避免共享事件流互相污染。

### 聊天交付

聊天 Delta 使用 Tauri `ipc::Channel` 点对点交付，不依赖 `tokio::broadcast`。

EventBus 主要承载允许丢弃的感知事件。慢订阅者可能收到 Lagged，这符合“旧感知结果过时即可丢弃”的语义。

### 持久化

- 对话完成后写 SQLite。
- SQLite 调用使用 `spawn_blocking`。
- 持久化失败记录 Warning，不让一次磁盘错误中断聊天 UI。
- 原始历史与摘要独立保存。

### 屏幕隐私

- 敏感窗口命中后清空标题与路径。
- 敏感窗口不截图。
- 暂停状态下不获取窗口信息、不截图、不发布事件。
- 截图 Base64 不发送到前端、不落盘、不进入日志。

### API Key

- Key 存入 Windows Credential Manager。
- Key 不进入 `BrainConfig` 或 JSON 配置。
- 设置面板不回显明文。
- 子进程通过环境变量获得 Key。

## 2. 当前主要缺口

### P0：安装包不自包含

当前 BrainBridge 依赖系统 `node` 和开发目录中的 `gateway.mjs`。`tauri.conf.json` 没有 `externalBin`，因此安装包无法保证聊天功能可用。

处理任务：`07-17-release-baseline`。

### Prompt 无超时

`send_prompt()` 在网关没有输出但进程仍存活时可能长期等待。需要：

- 请求级 timeout。
- timeout 后的网关取消/重置策略。
- 前端明确错误状态。

### 无取消与优先级

当前文字聊天、摘要和 Companion 共用 FIFO 式 Prompt 锁：

- Companion 不能被用户聊天抢占。
- 摘要可能阻塞用户请求。
- Drop 调用方 Receiver 不会明确取消云端请求。

需要增加 request ID、cancel 消息和调用优先级。

### 崩溃无熔断

已有退避，但没有“时间窗口内最大连续崩溃次数”。错误配置可能导致每次请求都重复 spawn/失败。

### 数据库未加密

`conversation.db` 当前明文。该问题需要独立选型，不应在未验证恢复与迁移策略前直接引入加密扩展。

### 测试缺口

- 默认 Rust 测试覆盖纯逻辑较好。
- Credential Manager、真实 Win32、截图和网关集成测试仍被 Ignore。
- 前端无自动化测试。
- 无 CI。
- 无安装包干净环境 smoke test。

## 3. 故障分类目标

| 故障 | 当前表现 | 目标处理 |
|---|---|---|
| Sidecar 缺失 | Spawn 字符串错误 | 明确 SidecarMissing，并引导重新安装 |
| Base URL/Model 缺失 | 网关 Error | 设置面板定位到缺失字段 |
| 401/403 | 普通 Error | AuthenticationFailed |
| 429 | 普通 Error | RateLimited + retryable |
| 网络失败 | 普通 Error | NetworkFailed |
| 流中断 | GatewayExited | 保留部分文本并标记不完整 |
| SQLite 写失败 | Warning | 保留内存热窗口并提示持久化异常 |

错误对象必须可结构化判断，不能依赖前端解析英文字符串。

## 4. 数据出站边界

当前可能发送到用户配置 LLM 端点：

- 用户输入和热窗口上下文。
- 对话摘要请求。
- Companion persona、场景分类和进程名。

当前不会发送：

- 截图原图。
- 完整可执行路径。
- API Key 作为请求内容；Key 只用于 HTTP Authorization。

设置面板应明确告知用户数据将发送到其配置的供应商。

## 5. 质量门

当前代码基线要求：

```powershell
pnpm build
cargo test --lib
cargo clippy --lib -- -D warnings
```

2026-07-17 基线：100 passed / 12 ignored，前端 Build 和严格 Clippy 通过。

后续 CI 必须复用同一组命令，并增加 sidecar build 与 Windows bundle smoke。

## 6. 实施顺序

1. 自包含 sidecar 与安装包验收。
2. 结构化启动/网络错误。
3. Prompt timeout/cancel/优先级。
4. 自动化 mock 网关集成测试。
5. 数据库加密与恢复演练。
6. 视觉数据出站授权。

*最后更新：2026-07-17*
