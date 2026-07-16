# 记忆子系统 MVP 技术设计

## 一、模块结构

```
src-tauri/src/memory/
├── mod.rs              # 门面：MemoryStore（入口），re-export 公开 API
├── store.rs            # SQLite 持久化层（ConversationSession CRUD + 事实表骨架）
├── session.rs          # ConversationSession（窗口管理 + 摘要触发 + 上下文组装）
├── summary.rs          # 增量摘要逻辑（调 BrainBridge 做 LLM 总结）
└── tests.rs            # 单测（模块内，非 ignored）
```

`lib.rs` 加 `mod memory;`，`AppState` 加 `pub memory: Arc<MemoryStore>` 字段。

## 二、数据模型（SQLite）

### 表 `conversation_turns`（原始轮次，永不删除）

```sql
CREATE TABLE conversation_turns (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id  TEXT NOT NULL DEFAULT 'default',
    turn_index  INTEGER NOT NULL,          -- 该 session 内的序号，从 0 开始
    role        TEXT NOT NULL,             -- 'user' | 'assistant'
    text        TEXT NOT NULL,             -- 消息原文
    created_at  INTEGER NOT NULL           -- Unix 秒
);
CREATE INDEX idx_turns_session ON conversation_turns(session_id, turn_index);
```

### 表 `session_summaries`（温区摘要）

```sql
CREATE TABLE session_summaries (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id  TEXT NOT NULL DEFAULT 'default',
    summary     TEXT NOT NULL,             -- 当前累计摘要文本
    covers_up_to INTEGER NOT NULL,         -- 摘要覆盖到哪个 turn_index（含）
    updated_at  INTEGER NOT NULL
);
-- 每个 session 只有一行摘要（UPSERT）
CREATE UNIQUE INDEX idx_summary_session ON session_summaries(session_id);
```

### 表 `facts`（冷区骨架，本轮只 INSERT 不消费）

```sql
CREATE TABLE facts (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id  TEXT NOT NULL DEFAULT 'default',
    category    TEXT,                      -- 'preference' | 'fact' | ... (未来用)
    content     TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);
```

### 迁移管理

用最简方案：`PRAGMA user_version`。启动时检查版本号，依次执行 DDL（幂等写法，`CREATE TABLE IF NOT EXISTS`）。
不上 refinery/refinery 之类的迁移框架——一张库三张表不值得。

DB 路径：`%APPDATA%/aihelper/conversation.db`。

## 三、ConversationSession（内存态 + 持久化）

```rust
pub struct ConversationSession {
    session_id: String,                // 当前固定 "default"
    store: Arc<MemoryStore>,           // SQLite 读写
    /// 热区：最近 K 轮的 (role, text)（内存缓存，避免每次查库）
    hot_window: VecDeque<Turn>,
    /// 当前摘要文本（内存缓存）
    summary: String,
    /// 摘要覆盖到哪个 turn_index
    summary_covers_up_to: i64,
    /// 下一轮的 turn_index
    next_turn_index: i64,
    /// 配置参数
    config: SessionConfig,
}

pub struct SessionConfig {
    /// 热区保留轮数（一对 user+assistant 算一轮）
    pub hot_window_size: usize,    // 默认 10
    /// 每滑出多少轮触发一次增量摘要
    pub summary_batch_size: usize, // 默认 5
    /// 摘要文本超过多少字符触发元压缩
    pub meta_compress_threshold: usize, // 默认 2000
}
```

### 关键方法

```rust
impl ConversationSession {
    /// 应用启动时调用：从 SQLite 加载历史，重建热区 + 摘要
    pub async fn load(store: Arc<MemoryStore>, config: SessionConfig) -> Result<Self>;

    /// 用户发消息前调用：组装上下文
    pub fn build_messages(&self, user_text: &str) -> Vec<ChatMessage> {
        let mut msgs = Vec::new();
        // 1. 摘要（如果有），以 system message 形式
        if !self.summary.is_empty() {
            msgs.push(ChatMessage::system(format!("Previous conversation summary:\n{}", self.summary)));
        }
        // 2. 热区原文
        for turn in &self.hot_window {
            msgs.push(match turn.role {
                Role::User => ChatMessage::user(&turn.text),
                Role::Assistant => ChatMessage::assistant(&turn.text),
            });
        }
        // 3. 当前用户消息
        msgs.push(ChatMessage::user(user_text));
        msgs
    }

    /// 一轮对话完成后调用：持久化 user + assistant 消息，更新热区，可能触发摘要
    pub async fn add_turn(&mut self, bridge: &BrainBridge, user_text: &str, assistant_text: &str) -> Result<()>;

    /// 获取全部历史（供前端加载）
    pub async fn get_history(&self) -> Result<Vec<Turn>>;
}
```

### add_turn 流程

```
1. 写 SQLite：user message（turn_index = next_turn_index）
2. 写 SQLite：assistant message（turn_index = next_turn_index + 1）
3. 更新内存热区：push user + assistant
4. next_turn_index += 2
5. 如果热区超出 hot_window_size * 2（*2 因为一对 = 两条消息）：
   a. 滑出的旧消息已经在 SQLite 里，不需要额外持久化
   b. 检查滑出的轮数是否达到 summary_batch_size
   c. 如果达到：调用 summary.rs 做增量摘要（调 BrainBridge）
   d. 摘要成功：更新内存 summary + SQLite session_summaries
   e. 摘要失败：log warn，不阻塞，下一轮重试
```

## 四、增量摘要逻辑（summary.rs）

```rust
/// 对滑出的旧对话做增量摘要，合并到现有摘要文本中。
pub async fn run_incremental_summary(
    bridge: &BrainBridge,
    existing_summary: &str,
    new_turns: &[Turn],
) -> Result<String>;
```

流程：
1. 构造 prompt：system 角色描述任务 + 现有摘要 + 新滑出的对话原文 → 要求模型输出更新后的摘要。
2. 调 `bridge.send_prompt(&msgs)` 收集完整回复（同步等完，不走前端 Channel）。
3. 检查回复长度：如果超过 `meta_compress_threshold`，再做一次"元压缩"（把摘要本身再压缩）。

**降级策略**：LLM 调用失败时返回 `Err`，调用方（`add_turn`）log warn 并跳过，不阻塞用户对话。
下一轮 `add_turn` 时 `summary_covers_up_to` 没推进，会重新尝试（但 batch 不会重复，因为滑出的消息会累积）。

## 五、与 commands.rs 的集成

### 当前代码（`send_chat_message_impl`）：

```rust
// 只传一句话
bridge.send_prompt(&[ChatMessage::user(message.clone())]).await
```

### 改造后：

```rust
// AppState 新增 memory 字段
let session = state.memory.session();  // 拿到 &ConversationSession（或 Arc）

// 组装上下文
let messages = session.build_messages(&message);

// 发给大脑
let mut rx = bridge.send_prompt(&messages).await.map_err(...)?;

// 收集回复（与现在一样的 Delta 循环）
let mut assistant_text = String::new();
// ... 流式收集 ...

// 对话完成后，更新 session（持久化 + 可能触发摘要）
session.add_turn(&bridge, &message, &assistant_text).await?;
```

### 新增命令：`get_conversation_history`

```rust
#[tauri::command]
pub async fn get_conversation_history(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<HistoryTurn>, String>;
```

前端启动时调用，拉取历史对话显示在 UI。

## 六、前端改动

### types.ts 新增

```typescript
export interface HistoryTurn {
  role: "user" | "assistant";
  text: string;
  turnIndex: number;
}
```

### App.tsx

- 启动时 `invoke("get_conversation_history")` → 填充消息列表。
- 现有的 `sendChatMessage` 流程不变（后端透明地加入了上下文）。

## 七、AppState 变化

```rust
pub struct AppState {
    pub bus: EventBus,
    pub brain_bridge: BrainBridge,
    pub paused: Arc<AtomicBool>,
    pub memory: Arc<MemoryStore>,   // 新增
}
```

`MemoryStore` 内部持有 `ConversationSession`（用 `tokio::sync::Mutex` 保护，因为摘要调用是 async 的）。

`lib.rs` 的 `run()` 里初始化：
```rust
let memory = Arc::new(MemoryStore::new(&db_path).await?);
memory.session().lock().await.load_or_init().await?;
```

## 八、依赖

`Cargo.toml` 新增：
```toml
rusqlite = { version = "0.32", features = ["bundled"] }  # bundled 自带 SQLite，不需要系统装
```

不选 `sqlx`（async ORM）——rusqlite + `tokio::task::spawn_blocking` 更简单，且 bundled 免去系统依赖。
DB 操作本身很轻（单用户、低频写），不需要连接池。

## 九、验证策略

| 验证点 | 方法 |
|---|---|
| SQLite CRUD | 单测：建临时 DB → 插入 → 查询 → 断言（非 ignored） |
| 热区滑动逻辑 | 单测：插入 K+M 轮 → 检查热区大小正确、滑出的消息在库里 |
| 摘要触发 | 单测：mock BrainBridge（或用 mock cloud）→ 插入超过 batch 的轮次 → 断言摘要被调用 |
| 上下文组装 | 单测：有摘要 + 有热区 → `build_messages` 输出顺序正确 |
| 端到端 | e2e 测试（mock cloud）：连续对话 > K 轮 → 验证 prompt 包含摘要、回复引用了早期事实 |
| 跨重启持久化 | 单测：插入数据 → drop MemoryStore → 重新 load → 历史完整 |
| 不回归 | 现有 54 tests 全绿 + tsc 通过 |

## 十、回滚点

- 如果 rusqlite bundled 编译有问题 → 换 `rusqlite` 不带 bundled（需系统装 SQLite）或换 `sqlx`。
- 如果摘要质量太差 → 调大 batch_size 或改 prompt 模板，不需要改架构。
- 最差情况：摘要把关不了 → 临时禁用摘要，只保留热区原文 + 持久化（仍比当前"完全无上下文"好）。
