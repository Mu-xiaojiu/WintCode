# Logging Guidelines

> Rust 后端日志约定。库：`tracing` + `tracing_subscriber`（fmt，env_filter）。

## 初始化

`src/lib.rs::run()` 初始化：`EnvFilter` 默认 `info,aihelper_lib=debug`，可被 `RUST_LOG` 覆盖。`#[ignore]` live 测试自己 `try_init` 一个 subscriber（否则日志被吞——调试踩过）。

## 级别

| 级别 | 用途 | 例 |
|---|---|---|
| `info` | 生命周期/状态：子系统启停、重要状态变化 | `brain gateway started`、`perception: initial foreground`、`perception paused state changed` |
| `warn` | 可恢复异常：退避重启、解析失败、join 失败 | `brain gateway exited; will back off`、`failed to parse brain rpc line` |
| `debug` | 单事件粒度：原始行、逐事件 | `brain gateway stdout line`、`perception: window changed` |
| `error` | （当前少用；不可恢复才用） | — |

## 结构化字段

用结构化字段，不要字符串拼接：

```rust
tracing::info!(base_url = %cfg.base_url, model = %cfg.model, "brain gateway started");
tracing::warn!(restarts = n, "brain gateway exited; will back off before restart");
```

## 绝不进日志（关键）

- **API key 等凭据**：绝不进日志/参数/配置。API key 走 keyring（Windows Credential Manager），不落盘（见 `brain-rpc-protocol.md` §4）。
- **窗口标题 / exe 路径**：敏感，绝不进日志（见 `win32-foreground-hook.md` §5）。感知日志只打 `process_name` / `scene` / `pid`。
- **用户对话内容**：`ChatMessage` 文本不进日志。

写完碰敏感数据的代码，**grep 一遍确认**（如 `grep -rn "tracing::" src-tauri/src/perception/ | grep -iE "title|exe_path"` 应为空）。这是硬约束（`architecture-reliability.md` 2.5）。

## 示例

- 初始化 + filter：`src/lib.rs::run()`
- 结构化字段 + 不打敏感字段：`src/perception/mod.rs::run_perception`、`src/brain_bridge/sidecar.rs`
