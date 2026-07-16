# Brain Bridge RPC 协议接入契约（JSONL）

> 约束所有"驱动 `gateway.mjs` 网关子进程"的代码（当前：`src-tauri/src/brain_bridge/`）。
> 内容来自阶段0-4 实测 + mock 云端 e2e 验证（不是文档摘抄）。违反这些契约会导致**静默失败**或解析错误。
> 协议权威来源：本仓库 `src-tauri/src/brain_bridge/gateway/gateway.mjs`（自研脚本，非第三方包）。

## 1. JSONL 分帧：只按字节 `\n`（0x0A）切

网关用**严格 JSONL**，`\n` 是唯一记录分隔符。

- **绝不**用 Node `readline` 或任何会把 `U+2028`（0xE2 80 A8）/ `U+2029`（0xE2 80 A9）也当分隔符的方法——这两个字符在 delta 文本里合法出现，误切会让 JSON 解析失败。
- 实现见 `brain_bridge::rpc_client::JsonlFramer`：字节缓冲，只在 `0x0A` 处切，去掉尾部 `\r`（CRLF 兼容）。
- **UTF-8 安全**：`0x0A` 是单字节 ASCII，绝不会落在多字节 UTF-8 序列中间（多字节序列的字节都 ≥ 0x80），所以按 `0x0A` 切天然落在字符边界。
- 必须有针对 `U+2028`/`U+2029` 的单测（见 `rpc_client::tests::unicode_line_separator_in_string_value_not_split`），防止有人改成 readline。

## 2. 事件解析：未知跳过，错误必须冒泡（不能静默）

`brain_bridge::protocol::parse_line` 用"先解析成 `serde_json::Value` 再按 `type` 分发"——为对未知 `type` 友好（跳过而非 serde unknown variant 报错），保证网关加字段/加事件不破坏客户端。

**必须处理的事件**：
| 入向消息（`type` 字段） | 映射 | 说明 |
|---|---|---|
| `delta` | `Delta(String)` | 流式文本增量（`{"type":"delta","text":"..."}`) |
| `end` | `End` | 本轮结束 |
| `error` | `Error(String)` | 网关层错误（含 HTTP 状态码、重试耗尽等） |
| `configured` | `Configured` | 网关配置确认（诊断用，**消费方应忽略**） |
| 其余未知 `type` | 跳过 | 前向兼容 |

**关键契约**：网关层错误（如鉴权失败 401、模型不可用、重试 3 次后仍连不上）**必须解析并冒泡成 `Error`**——否则用户只看到空回复、完全不知道出错（违反 architecture-reliability.md「失败要有明确反馈，不能静默」）。

**与旧 Pi 协议的区别**：Pi 时代的错误分散在 `message_end.stopReason="error"` + `errorMessage` 里，容易被当未知事件跳过；网关协议把错误统一收口到 `{"type":"error","message":"..."}`，解析逻辑更简单、更不容易漏。

## 3. 网关子进程

- **启动**：`brain_bridge::sidecar` 用 `tokio::process::Command::new("node")` 启动 `gateway.mjs`，stdin/stdout 双向 JSONL。
- **配置热更新**：发 `{"type":"configure","baseUrl":...,"model":...,"provider":...}` → 网关收到后回 `{"type":"configured"}`，不需要重启子进程。
- **密钥变更重开**：API key 变更时调 `force_respawn`——kill 旧进程、用新环境变量 spawn 新进程（key 通过环境变量传给子进程，不进 JSONL）。
- **退避重启**：子进程异常退出时，按指数退避（初始 1s，上限 30s）自动重启。
- **lazy 启动**：网关子进程在第一次 `send_prompt` 时才启动（不需要 app 启动时就起）。

## 4. 凭据安全

API key 通过 `keyring` crate 存储在 **Windows Credential Manager**（非配置文件），运行时：
- Rust 从 Credential Manager 读取 key 值
- 通过**环境变量**传给 `gateway.mjs` 子进程（`BRAIN_API_KEY`）
- **绝不**进 JSONL 消息、不进配置文件（`brain-config.json`）、不进日志/参数

非敏感配置（`baseUrl`/`model`/`provider`）持久化到 `%APPDATA%/aihelper/brain-config.json`（恰好三个字段）。

## 5. 相关代码

- `brain_bridge/rpc_client.rs` — `JsonlFramer`、`write_prompt`、`write_configure`、`run_reader`
- `brain_bridge/protocol.rs` — `parse_line` + `RpcEvent`/`OutMsg`/`ChatMessage` 类型
- `brain_bridge/sidecar.rs` — 子进程生命周期、`BrainBridge` 门面（`ensure_started`/`send_prompt`/`configure`/`force_respawn`/`shutdown`）
- `brain_bridge/config.rs` — `BrainConfig`（`brain-config.json` 读写）
- `brain_bridge/credentials.rs` — keyring 封装（`set_api_key`/`get_api_key`/`has_api_key`/`delete_api_key`）
- `brain_bridge/gateway/gateway.mjs` — Node.js 网关脚本（OpenAI 兼容 SSE 流式）
- `brain_bridge/mod.rs` — 模块门面 re-export
