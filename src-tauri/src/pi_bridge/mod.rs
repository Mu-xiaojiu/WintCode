//! Pi 桥接模块（对应 `architecture.md` 4.3 + design 三）。
//!
//! 组成：
//!   - `protocol`：JSONL 消息类型（`OutMsg` / `RpcEvent` / `parse_line`）
//!   - `rpc_client`：`JsonlFramer`（按 `\n` 分帧）+ reader/write 读写半部
//!   - `sidecar`：子进程生命周期（spawn / 监控 / 退避重启 / shutdown）
//!   - `PiBridge`：对外门面（`ensure_started` / `send_prompt` / `shutdown`）

pub mod protocol;
pub mod rpc_client;
mod sidecar;

pub use protocol::RpcEvent;
pub use sidecar::{PiBridge, SidecarConfig};
