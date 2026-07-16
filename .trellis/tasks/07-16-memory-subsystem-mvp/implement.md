# 记忆子系统 MVP 执行计划

## 阶段0：依赖 + 骨架

- [ ] `Cargo.toml` 添加 `rusqlite = { version = "0.32", features = ["bundled"] }`
- [ ] 建 `src-tauri/src/memory/` 目录 + 空 `mod.rs`（只声明子模块）
- [ ] `lib.rs` 加 `mod memory;`
- [ ] `cargo build` 确认 rusqlite bundled 编译通过（首次编译会慢，下载+编译 SQLite C 源码）
- **验证点**：编译通过，无新增 warning

## 阶段1：SQLite 持久化层（store.rs）

- [ ] `MemoryStore` 结构体：持有 DB 路径 + `tokio::sync::Mutex<rusqlite::Connection>`
- [ ] 迁移：`PRAGMA user_version` → `CREATE TABLE IF NOT EXISTS` 三张表 + 索引
- [ ] `insert_turn(session_id, turn_index, role, text)` → 写 `conversation_turns`
- [ ] `get_turns_from(session_id, from_index)` → 查 `conversation_turns`
- [ ] `get_recent_turns(session_id, count)` → 查最近 N 条（按 turn_index DESC LIMIT）
- [ ] `get_turn_count(session_id)` → `SELECT COUNT(*)`
- [ ] `upsert_summary(session_id, summary, covers_up_to)` → UPSERT `session_summaries`
- [ ] `get_summary(session_id)` → 查 `session_summaries`
- [ ] `insert_fact(session_id, category, content)` → 写 `facts`（骨架，本轮不消费）
- [ ] 所有 DB 操作走 `tokio::task::spawn_blocking`（rusqlite 是同步的）
- [ ] 单测：临时 DB → CRUD 全覆盖
- **验证点**：`cargo test --lib memory::store` 全绿

## 阶段2：ConversationSession（session.rs）

- [ ] `ConversationSession` 结构体（hot_window / summary / config / next_turn_index）
- [ ] `SessionConfig`（hot_window_size / summary_batch_size / meta_compress_threshold）
- [ ] `load_or_init()`：从 SQLite 加载最近 K 轮到热区 + 加载摘要
- [ ] `build_messages(&self, user_text)` → 组装 `Vec<ChatMessage>`（摘要 + 热区 + 当前消息）
- [ ] `add_turn(&mut self, bridge, user_text, assistant_text)`：
  - 持久化 user + assistant 到 SQLite
  - 更新热区（push + 如果超限则 pop 旧消息）
  - 检查是否需要触发摘要（滑出轮数 >= batch_size）
  - 调 `summary::run_incremental_summary`
  - 更新摘要到 SQLite
- [ ] `get_history()` → 从 SQLite 拉全部历史（供前端）
- [ ] 单测：
  - 插入 K+M 轮 → 热区大小正确
  - `build_messages` 输出顺序正确（摘要在前、热区在中、当前消息在后）
  - 滑出的消息在 SQLite 里仍存在
  - drop + reload → 历史完整
- **验证点**：`cargo test --lib memory::session` 全绿（摘要部分用 mock 或跳过）

## 阶段3：增量摘要（summary.rs）

- [ ] `run_incremental_summary(bridge, existing_summary, new_turns)` → 调 BrainBridge 做 LLM 总结
- [ ] prompt 模板：system 角色描述任务 + 现有摘要 + 新滑出对话 → 要求输出更新后的摘要
- [ ] 元压缩：如果摘要长度超过 threshold，再做一次压缩
- [ ] 降级：LLM 失败返回 `Err`，调用方 log warn 跳过
- [ ] 单测：mock BrainBridge（不跑真实网关）→ 断言 prompt 格式正确、返回值正确
- **验证点**：`cargo test --lib memory::summary` 全绿

## 阶段4：集成到 commands.rs + AppState

- [ ] `AppState` 加 `pub memory: Arc<MemoryStore>` 字段
- [ ] `lib.rs::run()` 初始化 MemoryStore + session.load_or_init()
- [ ] `commands.rs::send_chat_message_impl` 改造：
  - 调 `session.build_messages()` 组装上下文
  - 对话完成后调 `session.add_turn()`
- [ ] 新增 `#[tauri::command] get_conversation_history`
- [ ] `test_app_state` 更新（加 memory 字段）
- [ ] 现有 e2e 测试更新（`send_chat_message_impl_streams_end_to_end_via_brain_bridge` 需要适配新的 AppState）
- **验证点**：`cargo test --lib` 54+ tests 全绿（不回归），e2e mock cloud 仍通过

## 阶段5：前端历史加载

- [ ] `types.ts` 新增 `HistoryTurn` 接口
- [ ] `App.tsx`：启动时 `invoke("get_conversation_history")` → 填充消息列表
- [ ] `npx tsc --noEmit` 通过
- **验证点**：前端类型检查通过

## 阶段6：e2e 多轮对话验证

- [ ] 新增 e2e 测试：mock cloud 连续对话 > K 轮 → 验证 prompt 包含摘要
- [ ] 验证跨重启：插入数据 → 重新 load → 历史完整
- **验证点**：`cargo test --lib commands::tests::multi_turn -- --ignored --nocapture` 通过

## 阶段7：spec 更新

- [ ] `.trellis/spec/backend/database-guidelines.md` 从"规划中"转正（补 rusqlite 用法、迁移方式、表结构）
- [ ] `.trellis/spec/backend/directory-structure.md` 补 `memory/` 模块

## 回滚点

- 阶段0（rusqlite 编译失败）→ 换不带 bundled 的 rusqlite 或 sqlx
- 阶段1-3 可以独立开发和测试，不影响现有代码
- 阶段4 是集成点——如果出问题，可以 git revert 到阶段3，memory 模块独立存在但不接入
- 阶段4 改 `send_chat_message_impl` 后，如果摘要质量太差，可以临时把 `summary_batch_size` 设成
  usize::MAX（等于禁用摘要），只保留热区原文 + 持久化
