# 记忆子系统 MVP 执行计划

## 阶段0：依赖 + 骨架 ✅

- [x] Cargo.toml 添加 rusqlite 0.32 (bundled) + dirs-next 2
- [x] 建 src-tauri/src/memory/ 目录 + mod.rs
- [x] lib.rs 加 mod memory;
- [x] cargo build 确认 rusqlite bundled 编译通过

## 阶段1：SQLite 持久化层（store.rs）✅

- [x] MemoryStore：Arc<Mutex<Connection>> + open() / open_in_memory()
- [x] 迁移：PRAGMA user_version → 三张表 + 索引
- [x] insert_turn / get_all_turns / get_recent_turns / get_turn_count
- [x] upsert_summary / get_summary
- [x] insert_fact（骨架）
- [x] 所有 DB 操作走 spawn_blocking
- [x] 2 单测

## 阶段2：ConversationSession（session.rs）✅

- [x] ConversationSession（hot_window / summary / config / next_turn_index）
- [x] SessionConfig（hot_window_turns / summary_batch_turns / meta_compress_threshold）
- [x] load() / build_messages() / add_turn() / get_history()
- [x] 3 单测

## 阶段3：增量摘要（summary.rs）✅

- [x] run_incremental_summary + build_summary_prompt + meta_compress
- [x] 降级策略：LLM 失败 log warn 跳过
- [x] 3 单测

## 阶段4：集成 commands.rs + AppState ✅

- [x] AppState 加 session: SharedSession
- [x] lib.rs 初始化 MemoryStore（%APPDATA%/aihelper/conversation.db）
- [x] send_chat_message_impl 组装上下文 + add_turn 持久化
- [x] 新增 get_conversation_history 命令
- [x] test_app_state 改为 async
- 验证点：63 tests passed / 0 failed / 12 ignored；e2e mock cloud 通过

## 阶段5：前端历史加载 ✅

- [x] types.ts 新增 HistoryTurn
- [x] App.tsx：useEffect 加载历史 + UI 文案 Pi → 助手
- 验证点：npx tsc --noEmit 通过

## 阶段6：验证 ✅

- [x] 跨重启持久化 / 热区滑出 / 上下文组装 / SQLite CRUD 单测全绿
- [x] 全量回归：63 passed / 0 failed / 12 ignored
- [x] e2e 集成：mock cloud 9 Delta + Done

## 阶段7：spec 更新 ✅

- [x] database-guidelines.md 转正
- [x] directory-structure.md 补 memory/ 模块