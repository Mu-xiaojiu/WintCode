# AIHelper 架构设计文档 · 可靠性与安全

> 配套子文档，覆盖异常处理、故障兜底、安全加固——保证系统在任何情况下都能运行或至少优雅降级。

---

## 一、为什么需要可靠性设计

AIHelper 是一个常驻桌面的应用，用户期望它"一直开着、一直可用"。但系统有多个故障点：

- **Node.js 网关子进程**（gateway.mjs）崩溃或卡死
- **云端 LLM API** 超时、限流、鉴权失败、供应商中断
- **Rust 主进程** panic
- **SQLite 数据库** 文件损坏、磁盘满
- **屏幕感知** 失控高频截图（隐私+性能）
- **API key 泄露**（存储/传输不当）

每一种故障都需要明确的处理策略——"降级但不崩溃"，一个模块挂了不能拖垮整个应用。

---

## 二、分层设计

### 2.1 进程级：子进程管理

| 组件 | 现状 | 需要补的 |
|---|---|---|
| gateway.mjs（Node.js 子进程） | **已实现**：启动 + stdin/stdout JSONL 通信 + Exit 时同步 kill | **待补**：崩溃自动重启 + 退避策略（避免崩溃循环无限重启刷屏） |
| Rust 主进程自身 | 无看门狗 | **panic hook**：在 `panic!` 前尽可能落盘未保存的对话（调 `memory::store::flush`）；主进程退出时带走孤儿子进程（gateway.mjs），不残留——**已实现**（`RunEvent::Exit` 回调调 `brain_bridge.shutdown_sync()`）。真正的"自愈重启"需要外部看门狗进程，MVP 阶段暂不实现 |

**gateway.mjs 崩溃重启策略（待实现）**：
- `rpc_client.rs` 检测到 stdout EOF（子进程退出）→ 返回 `BrainError::GatewayExited`
- 调用方（commands / companion_reactor）收到错误 → 降级处理（前端提示"AI 暂时不可用"）
- 可选：brain_bridge 内部启动一个监听线程，检测到子进程退出后按指数退避重启（1s → 2s → 4s → 最多 30s），重启成功后通知前端恢复
- 防止"崩溃循环"：限制连续重启次数（如 5 分钟内最多 10 次），超限后停止重启、明确提示用户"网关反复崩溃，请检查配置或重启应用"

### 2.2 云端 LLM API 故障

brain_bridge 是唯一 AI 出口（见 `architecture-brain.md`），所有云端 LLM 故障都经由 gateway.mjs → rpc_client → 调用方传播：

| 故障类型 | 表现 | 兜底策略 |
|---|---|---|
| 网络不可达 | gateway.mjs 请求超时/连接失败 → JSONL error | 前端明确提示"网络不可用"，本地能力（对话历史、Live2D）继续可用，不整体阻塞 |
| 请求超时 | gateway.mjs 长时间无输出 | 调用方设 `tokio::time::timeout`，超时后返回错误，不无限等待 |
| 限流（429） | JSONL `{"type":"error","code":"rate_limit"}` | 当前直接报错提示用户；未来可加指数退避自动重试 |
| 鉴权失败（401/403） | JSONL `{"type":"error","code":"auth_error"}` | 前端明确提示"请检查 API key 配置"，跳转到设置面板 |
| 供应商中断/降级 | gateway.mjs 收到 5xx 或连接重置 | 记录日志，前端提示"当前 LLM 服务不可用"，用户可切换供应商 |
| 流式生成中途断开 | gateway.mjs stdout 中途 EOF | 已接收的部分 token 保留（前端已渲染的部分不丢），后续 token 缺失——调用方检测到 stream 提前结束，标记消息为"不完整" |

**核心原则**：云端故障时**降级但不中断**——AI 对话暂时不可用，但感知、Live2D、本地对话历史等不依赖云端的能力继续运行；失败要有明确、及时的用户可见反馈，不能静默重试到用户以为卡死。

### 2.3 资源防护

- **截图/感知循环限流熔断**：`perception/trigger.rs` 的去抖逻辑已经限制了感知频率；但需要额外加硬上限——防止 trigger 逻辑 bug 导致失控高频截图（浪费 CPU、触发隐私问题）。
- **SQLite 磁盘满**：`memory::store.rs` 写入失败时记录错误日志、跳过本次持久化（内存中的热窗口对话不丢），不阻塞对话请求。
- **长对话的上下文裁剪兜底**：即使记忆子系统（`architecture-memory.md`）正常工作，也要有"最坏情况下强制截断"的保底逻辑，防止 prompt 超出云端 LLM 的上下文窗口导致请求失败。
- **未来：云端 API 成本监控**：所有 LLM 调用都走 brain_bridge，可以在网关层统计 token 用量，提供用户可见的用量统计和每日/每月预算上限。

### 2.4 模块级隔离

当前各模块通过 `tokio::spawn` 独立运行，互不阻塞：
- `perception::run_perception` — 独立 task
- `commands::run_perception_bridge` — 独立 task
- `commands::run_screen_captured_bridge` — 独立 task
- `companion_reactor::run_companion_reactor` — 独立 task

**待加固**：在 companion_reactor 和 perception 的关键路径加 `tokio::time::timeout`，单个模块卡住/出错时记录日志、跳过本次处理，不拖垮事件循环。

### 2.5 事件总线可靠性分级

`event_bus.rs` 使用 `tokio::sync::broadcast`——订阅者处理慢时会**丢消息**而非背压等待。需要按可靠性需求分级：

- **允许丢弃**：`WindowFocused`（旧的感知结果过时无所谓）、`ScreenCaptured`（变化检测的中间帧丢了无影响）。
- **不能丢弃**：`ChatMessage`（聊天记录丢了不可接受）——建议对这类事件在 emit 前先写 SQLite（`memory::store`），再广播。即使 broadcast 丢了消息，持久化层仍有一份。
- **骨架阶段**：`VoiceInputPartial` 等语音事件类型已定义但尚未发射，不影响当前可靠性。

### 2.6 隐私与安全

#### API key 安全（已实现）

- API key 通过 `keyring` crate 存入 Windows Credential Manager，**永不写入配置文件或日志**。
- `credentials.rs` 是唯一读取 API key 的模块；读取后通过 stdin 传给 gateway.mjs 子进程，不进入 Rust 全局状态。
- 用户在设置面板更换供应商/轮换密钥时，旧密钥通过 `keyring::set_password` 覆盖，不残留在历史配置备份里。

#### 屏幕感知隐私

- **隐私过滤**（已实现）：检测到密码管理器、浏览器隐私模式、银行/支付类窗口时自动暂停感知。
- **暂停开关**（已实现）：`set_perception_paused` Tauri 命令，用户随时可暂停/恢复感知，暂停状态在前端指示器清晰显示。
- **数据最小化**：截图默认只在内存中处理（变化检测用 pHash），不落盘。

#### 本地存储加密（待实现）

- 对话历史、记忆事实表存储在 `%APPDATA%/aihelper/conversation.db`（SQLite），当前为明文。
- 未来需要加一层加密（SQLite 加密扩展或应用层加密），防止本机被入侵后对话历史泄露。

#### 数据出站边界

当前数据出站路径**只有一条**：brain_bridge → gateway.mjs → 云端 LLM 供应商。出站内容包括：
- 用户对话文本（用户主动输入的消息）
- 陪伴反应的 prompt（包含人格模板 + 感知上下文摘要）
- 未来：语音转文字结果、记忆摘要请求

**不出站的内容**：
- 屏幕截图原图（只生成 pHash 和窗口标题文字描述，不打包图像发给 LLM）
- API key（只在 Rust ↔ gateway.mjs 的 stdin/stdout 之间传递，不发给云端）
- 对话历史（存在本地 SQLite，不回传云端）

需要在设置面板明确告知用户"对话内容会发送到你配置的 LLM 供应商处理"，并且供应商信息对用户透明（用户有权知道数据发给了谁）。

### 2.7 可观测性

- **结构化日志**（已实现）：`tracing` + `tracing-subscriber`，按模块过滤日志级别（默认 `info,aihelper_lib=debug`）。
- **日志写入**：当前输出到 stderr（dev 控制台 / Tauri 日志窗口）；正式版需要写入本地日志文件方便用户报告问题。
- **不需要联网遥测**：尊重隐私，符合"本地优先"定位。

---

## 三、优先级建议

**MVP 阶段已实现**：
- ✅ gateway.mjs 子进程同步 kill（Exit 不留孤儿）
- ✅ API key keyring 安全存储
- ✅ 感知隐私过滤 + 暂停开关
- ✅ 结构化日志

**下一阶段优先**：
- gateway.mjs 崩溃自动重启 + 退避策略（2.1）
- chat_stream 超时参数差异化（2.2）
- ChatMessage 先落盘再广播（2.5）
- 对话 DB 加密（2.6）

**可以等**：
- 外部看门狗进程（2.1 Rust 主进程）
- 云端 API 成本监控 UI（2.3）
- 模块级 timeout 加固（2.4）

---

## 四、开放问题

- gateway.mjs 崩溃重启的退避策略具体参数（初始间隔、最大间隔、连续次数上限）需要实测调优。
- Rust 主进程的看门狗实现方式（独立监控进程？Windows 服务？）需要单独技术选型。
- 对话 DB 加密方案（SQLite SEE / SQLCipher / 应用层加密）需要选型验证。
- 感知隐私过滤的窗口标题黑名单（哪些关键字/进程名）需要产品侧定义初始清单，并支持用户自定义。

---

*文档版本：v2.0 · 最后更新：2026-07-16（全量重写：移除 Pi sidecar 崩溃恢复/本地模型 OOM/显存争抢/code_advisor 权限确认等已废弃章节，重写为 brain_bridge 网关子进程管理 + 云端 LLM API 故障模式 + API key keyring 安全 + 屏幕感知隐私的可靠性文档）*
