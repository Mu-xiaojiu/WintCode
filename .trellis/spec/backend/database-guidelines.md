# Database Guidelines

> Rust 后端的 SQLite 使用约定。记忆子系统（`memory/` 模块）已落地。

## 技术栈

- **rusqlite**（`bundled` feature）：自带 SQLite C 源码编译，不需要系统安装 SQLite。
- 跑在 Tauri 主进程内的异步任务里（非独立服务进程）。
- 所有 DB 操作走 `tokio::task::spawn_blocking`（rusqlite 是同步 API）。
- 用 `Arc<Mutex<Connection>>` 保护（单用户低频写，不需要连接池）。

## 数据库位置

`%APPDATA%/aihelper/conversation.db`（与 `brain-config.json` 同目录）。

## 迁移管理

用 `PRAGMA user_version` 做版本管理：
- 每个版本对应一组 DDL，全部 `CREATE TABLE IF NOT EXISTS`（幂等）。
- `MemoryStore::open()` 启动时检查版本号，依次执行未应用的迁移。
- 不上 refinery/sqlx-migrate 之类的迁移框架——表少、结构简单。

## 表结构

| 表 | 用途 | 生命周期 |
|---|---|---|
| `conversation_turns` | 原始对话轮次（user + assistant 各一行） | 永不删除 |
| `session_summaries` | 温区摘要（每 session 一行，UPSERT） | 随摘要更新覆盖 |
| `facts` | 冷区结构化事实条目（骨架，本轮只写不读） | 永不删除 |

命名：表名 `snake_case`（`conversation_turns`、`session_summaries`、`facts`）。

## 事务模式

当前每个 INSERT/UPSERT 是独立操作（自动提交）。如果未来需要批量写入，
用 `conn.execute_batch("BEGIN; ...; COMMIT;")` 包一层。

## 待办：本地存储加密

`architecture-reliability.md` 2.5 提到"对话历史/记忆库落盘需加密"。
当前 MVP 明文存储——加密（如 SQLCipher 或应用层加密）留后续安全加固轮。

## 示例

- 持久化层实现：`src/memory/store.rs`
- 迁移 DDL：`src/memory/store.rs::apply_migrations`
- DB 操作封装（spawn_blocking 模式）：`src/memory/store.rs::MemoryStore`
