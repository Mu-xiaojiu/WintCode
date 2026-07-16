//! 大脑通用接入网关模块（对应 `architecture.md` 4.3 定位收窄后的替代 + design.md）。
//!
//! 组成：
//!   - `protocol`：自定义 JSONL 消息类型（`OutMsg`/`RpcEvent`/`ChatMessage`/`parse_line`）
//!   - `rpc_client`：`JsonlFramer`（按 `\n` 分帧，与协议内容无关）+ reader/write 读写半部
//!   - `sidecar`：子进程生命周期（spawn / 监控 / 退避重启 / `configure` 热更新 /
//!     `force_respawn` 密钥变更重开）+ `BrainBridge` 对外门面
//!
//! brain_bridge 是唯一的 LLM 接入网关，驱动自研的轻量多供应商网关脚本
//! （`gateway/gateway.mjs`），走 OpenAI 兼容的 `/v1/chat/completions` SSE 流式接口。

pub mod protocol;
pub mod rpc_client;
pub mod config;
mod sidecar;
mod credentials;

pub use protocol::{ChatMessage, ChatRole, RpcEvent};
pub use sidecar::{BrainBridge, BrainConfig};
pub use credentials::{delete_api_key, get_api_key, has_api_key, set_api_key, CredentialError};
