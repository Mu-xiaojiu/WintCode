//! 记忆子系统（对应 `07-16-memory-subsystem-mvp` design.md）。
//!
//! 组成：
//!   - `store`：SQLite 持久化层（conversation_turns / session_summaries / facts 三张表）
//!   - `session`：ConversationSession（热区窗口 + 摘要触发 + 上下文组装）
//!   - `summary`：增量摘要（调 BrainBridge 做 LLM 总结）
//!
//! 分辨率衰减策略（继承父任务决策）：
//!   - 热区：最近 K 轮原文硬保留，永不压缩，原样塞入 prompt
//!   - 温区：超出热区的旧对话增量摘要，小批量高频触发
//!   - 冷区：结构化事实条目（本轮只做存储骨架，检索留后续）
//!   - 原始轮次全部落 SQLite，永不物理删除

pub mod store;
pub mod session;
pub mod summary;

pub use store::MemoryStore;
pub use session::{ConversationSession, SessionConfig};
