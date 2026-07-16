# AIHelper 架构设计文档 · AI 网关（brain_bridge）

> 配套子文档，聚焦 AIHelper 的**唯一 AI 出口**——brain_bridge 网关。所有需要 LLM 能力的模块（对话、陪伴反应、未来的语音和记忆摘要）都通过 brain_bridge 调用云端 LLM，不各自直连。

---

## 一、设计目标

### 1.1 为什么需要一个"网关"层

AIHelper 的 Rust 主进程不能直接 `cargo add` 调用云端 LLM——原因不是"Rust 不能发 HTTP"，而是**云端 LLM 的 SSE 流式解析和 OpenAI 兼容协议适配在 Node.js 生态中最成熟**（`@ai-sdk/openai-compatible` 库已经处理了 SSE 分帧、增量解析、错误恢复、供应商差异等大量边界情况）。纯 Rust 重写这套逻辑的工程成本远高于"起一个 Node.js 子进程做桥接"。

因此架构选择：**Rust 主进程通过 JSONL over stdin/stdout 驱动一个 Node.js 子进程（gateway.mjs），由后者处理 OpenAI 兼容 SSE 流式请求，逐 token 回传 JSONL 消息**。

### 1.2 为什么不直连，而要"一个网关服务所有模块"

- **密钥统一管理**：API key 只存在 keyring（Windows Credential Manager）里，只有 brain_bridge 的 `credentials.rs` 读取并传给 gateway.mjs，其他模块（companion_reactor、未来的 voice/memory）不需要知道密钥。
- **配置统一管理**：baseUrl / model / provider 只存一份 `brain-config.json`，改一处全局生效。
- **请求串行化**：`BrainBridge` 内部的 prompt 锁保证多个模块的 LLM 请求不会并发打到同一云端 API（避免 rate limit）。
- **故障统一兜底**：gateway.mjs 子进程崩溃，只需 brain_bridge 的 sidecar 管理器处理重启，不影响其他模块。

---

## 二、进程拓扑

```
┌─────────────────────────────────────────────────────┐
│  AIHelper (Tauri 2 · Rust 主进程)                    │
│                                                     │
│  ┌──────────────┐     ┌──────────────────────────┐  │
│  │ commands.rs  │     │     brain_bridge/        │  │
│  │ (Tauri 命令)  │────▶│                          │  │
│  │              │     │  ┌─────────────────────┐ │  │
│  │ send_chat    │     │  │  BrainBridge (门面)  │ │  │
│  │ get_settings │     │  │  - chat_stream()    │ │  │
│  │ save_settings│     │  │  - prompt_lock      │ │  │
│  │              │     │  └───────┬─────────────┘ │  │
│  └──────────────┘     │          │               │  │
│                       │  ┌───────▼─────────────┐ │  │
│  ┌──────────────┐     │  │  sidecar.rs         │ │  │
│  │ companion_   │     │  │  (启动/监控子进程)    │ │  │
│  │ reactor      │────▶│  └───────┬─────────────┘ │  │
│  └──────────────┘     │          │ stdin/stdout  │  │
│                       │  ┌───────▼─────────────┐ │  │
│  ┌──────────────┐     │  │  rpc_client.rs      │ │  │
│  │ voice (骨架)  │────▶│  │  (JSONL 读写)        │ │  │
│  └──────────────┘     │  └───────┬─────────────┘ │  │
│                       │          │               │  │
│                       │  ┌───────▼─────────────┐ │  │
│                       │  │  config.rs          │ │  │
│                       │  │  credentials.rs     │ │  │
│                       │  │  (brain-config.json │ │  │
│                       │  │   + keyring)        │ │  │
│                       │  └─────────────────────┘ │  │
│                       └──────────────────────────┘  │
└──────────────────────────────┬──────────────────────┘
                               │ stdin/stdout (JSONL)
┌──────────────────────────────▼──────────────────────┐
│  Node.js 子进程 (gateway.mjs)                        │
│                                                     │
│  接收 JSONL ChatRequest                             │
│    → 读取 apiKey (从 stdin 的 init 消息)             │
│    → 调用 @ai-sdk/openai-compatible                 │
│    → 流式 SSE 请求 → 云端 LLM 供应商                  │
│    → 逐 token 回传 JSONL ChatChunk                   │
│                                                     │
│  支持的供应商（任意 OpenAI 兼容端点）：                │
│    OpenAI / DeepSeek / Cerebras / xAI / Together AI  │
│    / 本地 Ollama / LM Studio / vLLM / 自定义端点      │
└─────────────────────────────────────────────────────┘
```

---

## 三、JSONL 通信协议

Rust 主进程与 gateway.mjs 之间通过 **stdin/stdout JSONL**（每行一个 JSON 对象）通信。

### 3.1 初始化握手

Rust 启动 gateway.mjs 后，先发送一条 `init` 消息：

```jsonl
{"type":"init","apiKey":"sk-...","baseUrl":"https://api.openai.com/v1","model":"gpt-4o","provider":"openai-compatible"}
```

gateway.mjs 收到后初始化 `@ai-sdk/openai-compatible` provider，返回确认：

```jsonl
{"type":"ready"}
```

### 3.2 聊天请求

```jsonl
{"type":"chat","messages":[{"role":"system","content":"..."},{"role":"user","content":"..."}]}
```

### 3.3 流式响应

gateway.mjs 逐 token 回传：

```jsonl
{"type":"chunk","content":"你"}
{"type":"chunk","content":"好"}
{"type":"chunk","content":"！"}
{"type":"done"}
```

### 3.4 错误

```jsonl
{"type":"error","message":"API key invalid","code":"auth_error"}
```

详细协议规范见 [`.trellis/spec/backend/brain-rpc-protocol.md`](../.trellis/spec/backend/brain-rpc-protocol.md)。

---

## 四、密钥与配置管理

### 4.1 物理分离原则

| 数据 | 存储位置 | 谁能读取 | 谁能写入 |
|---|---|---|---|
| API key | Windows Credential Manager（via `keyring` crate） | `credentials.rs` 仅 | 设置面板（用户输入 → `credentials.rs`） |
| baseUrl / model / provider | `%APPDATA%/aihelper/brain-config.json` | `config.rs` | 设置面板（用户输入 → `config.rs`） |

**API key 永远不写入 JSON 文件、不进入 Rust 全局状态、不打日志**。它只在 `credentials.rs::get_api_key()` 被调用时从系统存储读出，通过 stdin 传给 gateway.mjs 子进程。

### 4.2 配置优先级

`lib.rs::resolve_brain_config()` 按以下优先级解析配置：

1. **已保存的本地配置文件**（`brain-config.json`）——用户上次在设置面板保存过的
2. **环境变量**（`BRAIN_BASE_URL` / `BRAIN_MODEL` / `BRAIN_PROVIDER`）——开发/测试场景快速指定
3. **空默认值**——`provider` 默认 `"openai-compatible"`，其余留空；留空时 gateway.mjs 会返回明确的 `error` 消息，不会静默失败

### 4.3 gateway.mjs 脚本路径解析

```rust
// lib.rs::resolve_gateway_script_path()
match std::env::var_os("AIHELPER_BRAIN_GATEWAY") {
    Some(p) => PathBuf::from(p),           // 打包后正式路径
    None => PathBuf::from("src/brain_bridge/gateway/gateway.mjs"),  // dev 期
}
```

---

## 五、BrainBridge 门面

`BrainBridge` 是一个 `Clone` 的句柄类型（内部 `Arc`），多个模块持有同一个实例：

```rust
// brain_bridge/mod.rs（简化示意）
pub struct BrainBridge {
    inner: Arc<BrainBridgeInner>,
}

struct BrainBridgeInner {
    tx: tokio::sync::mpsc::Sender<EngineCommand>,  // 发指令给 rpc_client
    prompt_lock: tokio::sync::Mutex<()>,            // 请求串行化
    child: tokio::sync::Mutex<Option<Child>>,       // 子进程 handle
}
```

### 5.1 chat_stream()

```rust
pub async fn chat_stream(&self, messages: Vec<ChatMessage>) -> Result<ChatStream, BrainError>
```

- 获取 `prompt_lock`（串行化，保证同一时刻只有一个 LLM 请求在飞）
- 通过 `rpc_client` 发送 JSONL `ChatRequest`
- 返回一个 `ChatStream`（异步迭代器），逐 token yield
- 调用方（commands.rs / companion_reactor）消费 stream → emit Tauri 事件给前端

### 5.2 shutdown_sync()

应用退出时（`RunEvent::Exit`）同步 kill gateway.mjs 子进程，不留孤儿。

---

## 六、子进程生命周期

### 6.1 启动

```rust
// brain_bridge/sidecar.rs
let child = tokio::process::Command::new("node")
    .arg(gateway_script_path)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()?;
```

### 6.2 监控

- `rpc_client.rs` 持续读取 stdout，按 `\n` 切割 JSONL 消息。
- 子进程异常退出时，stdout 读到 EOF——`rpc_client` 返回错误，调用方处理降级。
- **当前 MVP 阶段不实现自动重启**（见 `architecture-reliability.md` 的规划）。

### 6.3 退出

```rust
// lib.rs RunEvent::Exit 回调
brain_bridge_for_exit.shutdown_sync();
```

同步 kill 子进程，确保应用退出时不残留 Node.js 进程。

---

## 七、与各模块的关系

| 调用方 | 调用方式 | 说明 |
|---|---|---|
| `commands.rs::send_chat_message` | `brain_bridge.chat_stream(messages)` | 用户主动对话，流式回复 emit 给前端 |
| `companion_reactor::reactor` | `brain_bridge.chat_stream(prompt + persona)` | 陪伴反应，流式 emit companion-reaction 给前端 |
| `voice`（未来） | `brain_bridge.chat_stream(transcript)` | 语音转文字后复用同一网关做 LLM 推理 |
| `memory::summary`（未来） | `brain_bridge.chat_stream(history → summarize)` | 滚动摘要压缩，调 brain_bridge 做总结 |

所有调用方共享同一个 `BrainBridge` 实例，`prompt_lock` 保证串行化。

---

## 八、故障模式与处理

| 故障 | 表现 | 处理 |
|---|---|---|
| gateway.mjs 启动失败 | 子进程 spawn 返回错误 | `BrainBridge::new()` panic，应用无法启动（用户看到明确错误） |
| API key 未配置 | gateway.mjs 返回 `{"type":"error","code":"auth_error"}` | 前端提示用户在设置面板配置 API key |
| 云端 API 超时 | gateway.mjs 长时间无输出 | 调用方设置 `tokio::time::timeout`，超时后返回错误 |
| 云端 API 限流（429） | gateway.mjs 返回 `{"type":"error","code":"rate_limit"}` | 调用方返回错误，前端提示"请求量过大" |
| gateway.mjs 崩溃 | stdout EOF | `rpc_client` 返回错误，调用方降级处理（MVP 阶段不自动重启） |
| 网络不可达 | gateway.mjs 请求失败返回 error | 前端提示"网络不可用" |

详细可靠性设计见 [`architecture-reliability.md`](./architecture-reliability.md)。

---

## 九、开放问题

- **gateway.mjs 打包**：当前 dev 期从 `src/brain_bridge/gateway/gateway.mjs` 相对路径加载；正式打包需要把 Node runtime + gateway.mjs + node_modules 一起打进应用（类似 Tauri sidecar 机制），用户无需预装 Node.js。
- **自动重启策略**：gateway.mjs 崩溃后当前不自动重启，需要补退避重启策略（见 `architecture-reliability.md`）。
- **多模型支持**：当前只支持单一 baseUrl+model 配置；未来可能需要"对话用大模型、摘要用小模型"的多模型路由——届时需要在 brain-config.json 里扩展多模型配置，gateway.mjs 支持按用途选择模型。
- **请求超时参数**：当前没有为不同调用方设置差异化超时（陪伴反应可以等更久，语音必须快速返回），需要在 chat_stream API 里加可选超时参数。

---

*文档版本：v2.0 · 最后更新：2026-07-16（全量重写：移除 Pi/本地 MoE 模型拓扑/显存调度章节，重写为 brain_bridge 网关架构文档——Node.js gateway.mjs 子进程、JSONL 协议、OpenAI 兼容 SSE、keyring 密钥管理、brain-config.json 配置）*
