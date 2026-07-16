# Error Handling

> Rust 后端的错误处理约定。

## 错误类型

统一用 `thiserror` 定义 `AppError`（`src/error.rs`），按失败路径分 variant：

```rust
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("pi sidecar spawn failed: {0}")] Spawn(String),
    #[error("pi process exited unexpectedly (code={code:?})")] ProcessExited { code: Option<i32> },
    #[error("jsonl parse error: {0}")] Jsonl(#[from] serde_json::Error),
    #[error("pi rpc error: {0}")] Rpc(String),
    #[error("io: {0}")] Io(#[from] std::io::Error),
}
pub type Result<T> = std::result::Result<T, AppError>;
```

加 variant 时：覆盖一个**真实**失败路径，`#[error("...")]` 文案要让人看懂根因（不要空泛）。

## 传播

- 内部用 `?` + `Result`（`#[from]` 自动转换 `serde_json::Error` / `io::Error`）。
- **热路径里的解析失败：log + 跳过，不上抛**。见 `pi_bridge/rpc_client.rs::run_reader`：`parse_line` 出错只 `tracing::warn!` 然后 continue——单行坏数据不能让整个 reader 挂掉（前向兼容，pi 加字段不该让客户端崩）。

## Tauri 命令边界

命令返回 `Result<T, String>`（Tauri 要求）。`AppError → String` 经 `to_string()` / `From<AppError> for String`。见 `commands.rs::send_chat_message`：失败时同时经 Channel 通知前端 + 把错误字符串作为命令返回值。

## 不能静默

模型/API 调用失败必须冒泡成显式错误，**不能静默吞**（用户只看到空结果）：
- 见 `pi_bridge/protocol.rs::parse_assistant_error`：pi 把模型失败放在 `message_end.stopReason=error + errorMessage`，必须解析成 `RpcEvent::Error` 冒泡，不能当未知事件跳过（阶段1 live 调试实打实踩过：422 被静默吞）。
- 对照 `architecture-reliability.md` 2.1a「失败要有明确、及时的用户可见反馈」。

## 示例

- 类型化错误 + 命令边界：`src/error.rs`、`src/commands.rs`
- 热路径 log+skip：`src/pi_bridge/rpc_client.rs::run_reader`
- 失败冒泡不静默：`src/pi_bridge/protocol.rs::parse_assistant_error`
