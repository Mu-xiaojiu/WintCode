# Database Guidelines

> **当前状态：项目尚无数据库。** 本文件记录未来计划，不是已有约定——别照此写 ORM 代码。

## 现状

阶段1/2 不涉及任何数据库。对话历史目前只在内存事件总线流转（`EventBus` best-effort，见 `event_bus.rs` 的 `TODO(memory)` 注释）。

## 未来计划（设计输入，未落地）

按 `docs/architecture-memory.md`（记忆子系统，阶段5+）：
- **rusqlite + sqlite-vec**：对话历史 + 长期记忆 + 向量检索。
- 跑在 Tauri 主进程内的异步任务里（非独立服务）。
- embedding 复用大脑的本地模型服务（HTTP `/v1/embeddings`）。

## 落地时要补的

等真正引入数据库时，在这里补：
- ORM/查询库（rusqlite 的封装方式）、迁移管理。
- 表/列/索引命名约定。
- 事务模式。
- **本地存储加密**（`architecture-reliability.md` 2.5：对话历史/记忆库落盘需加密，明文是数据泄露风险）。

> 现在**不要**为"看起来完整"而编造 ORM/迁移约定——记现实，不记理想（bootstrap 原则）。
