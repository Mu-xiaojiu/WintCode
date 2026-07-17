# AIHelper 架构 · 记忆子系统

> 当前实现是单常驻会话的短期/中期记忆 MVP：SQLite 原始历史、最近 10 轮热窗口和滚动摘要。事实记忆尚未形成生产闭环。

## 1. 模块结构

```text
memory/
├── store.rs      SQLite 与迁移
├── session.rs    热窗口、上下文组装、摘要触发
└── summary.rs    通过 BrainBridge 生成增量摘要
```

应用启动时在 `%APPDATA%/aihelper/conversation.db` 打开数据库，并加载固定 Session ID `default`。

## 2. SQLite 模型

当前表：

| 表 | 用途 |
|---|---|
| `conversation_turns` | 原始 user/assistant 消息，按 `session_id + turn_index` 排序 |
| `session_summaries` | 每个 Session 一条当前摘要及 `covers_up_to` |
| `facts` | 冷区骨架，目前只有插入 API |

所有 rusqlite 调用放入 `spawn_blocking`，避免同步 SQLite 操作阻塞 Tokio 运行时。

当前限制：

- 数据库明文存储。
- `facts` 没有查询、更新、删除、去重和 Prompt 召回。
- 只有一个默认 Session，没有多会话管理。

## 3. 热窗口

默认配置：

```text
hot_window_turns = 10
summary_batch_turns = 5
meta_compress_threshold = 2000 chars
```

一轮通常是 user + assistant 两条消息。Companion 主动消息可以产生 assistant-only Turn。

`build_messages()` 的顺序：

1. 当前摘要，作为 System Message。
2. 热窗口原文。
3. 当前用户消息。

这保证近期内容不经过有损摘要。

## 4. 持久化流程

文字聊天完成后：

1. User 和 Assistant 写入 SQLite。
2. 两条消息加入内存热窗口。
3. 超出窗口的最旧消息滑出。
4. 滑出累计达到批次阈值后尝试摘要。

Companion 反应通过 `add_assistant_message()` 写入同一个 Session，因此用户后续回复能看到 Companion 之前说过的话。

持久化失败只记录 Warning，不阻断已经完成的聊天回复。

## 5. 摘要边界

摘要只允许覆盖**已经滑出热窗口**的 Turn：

```text
from = summary_covers_up_to + 1
to   = oldest_hot_turn_index - 1
```

2026-07-17 已修复旧逻辑：旧实现使用 `next_turn_index - 1` 作为上界，会把仍在热窗口中的原文也写入摘要，导致下一轮同时注入“摘要 + 原文”。

摘要成功后更新：

- 内存 `summary`
- `summary_covers_up_to`
- SQLite `session_summaries`

摘要失败时保留待处理计数，后续批次继续重试。

## 6. 摘要调用

`summary.rs` 复用共享 `BrainBridge`：

- 增量摘要：旧摘要 + 新滑出 Turn → 新摘要。
- 元压缩：摘要字符数超过阈值后再次压缩。

由于 BrainBridge 当前 Prompt 串行，摘要会与文字聊天和 Companion 竞争同一把锁。尚无优先级或后台队列。

## 7. 前端历史恢复

前端启动时调用 `get_conversation_history`，读取全部原始 Turn 并恢复聊天列表。

Rust `Turn` 当前序列化字段仍是 snake_case；前端只实际消费 `role/text`，因此 `turnIndex/createdAt` 的命名差异暂未暴露，但后续应统一生成类型或加 `serde(rename_all = "camelCase")`。

## 8. 下一阶段

1. 为 `facts` 定义稳定 Schema 和去重规则。
2. 实现事实 ADD/UPDATE/DELETE 抽取。
3. 实现查询和 Prompt 召回。
4. 使用 token 估算替代纯轮数阈值。
5. 为摘要、事实召回和重启恢复增加自动化集成测试。
6. 单独评估 SQLite 加密。

*最后更新：2026-07-17*
