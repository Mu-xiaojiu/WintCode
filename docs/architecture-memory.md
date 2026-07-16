# AIHelper 架构设计文档 · 记忆子系统

> 配套子文档，覆盖对话记忆与上下文管理。**记忆子系统已实现 MVP 版本**——热窗口 + 滚动摘要 + SQLite 持久化。向量检索增强为未来扩展。

---

## 一、设计目标

用户和 AI 助手长时间交流时，需要解决两个问题：

| 问题 | 层面 | 根因 | 解法 |
|---|---|---|---|
| 变慢 | 推理引擎层 | 每轮把完整历史发给云端 LLM，长度越长开销越大、越慢 | prompt 上下文裁剪 |
| 失忆 | 应用层 | 简单截断丢弃超窗历史 | 记忆架构（滑动窗口 + 摘要 + 持久化） |

两者不能互相替代：把 prompt 裁剪做得再好，也不会让模型"记得"已经被丢弃的历史；反过来，记忆架构做得再完善，如果不控制 prompt 长度，照样会变慢（且多花 token 费用）。

---

## 二、已实现的架构

### 2.1 三层结构

```
memory/
├── mod.rs          # 模块入口 + 类型定义
├── session.rs      # 热窗口管理（最近 N 轮原文）
├── summary.rs      # 滚动摘要压缩
└── store.rs        # SQLite 持久化（rusqlite）
```

### 2.2 热窗口（session.rs）

**核心原则**：近期上下文必须靠滑动窗口硬保留，不能指望向量检索去捞。

- `ConversationSession` 维护最近 N 轮对话原文（`SessionConfig::max_window_messages`，默认 20 条）。
- 每次调用 `brain_bridge.chat_stream()` 前，从热窗口提取对话历史拼入 messages 数组。
- 超出窗口的旧消息不直接丢弃——交给滚动摘要处理（见 2.3）。
- 热窗口在内存中维护，同时通过 `MemoryStore` 持久化到 SQLite（见 2.4），应用重启后从 DB 恢复。

### 2.3 滚动摘要（summary.rs）

当热窗口消息数量接近上限时，较早的对话被压缩成摘要：

- `SummaryEngine::summarize()` 接收一批旧消息 → 调用 `brain_bridge.chat_stream()` 生成摘要文本。
- 摘要常驻 prompt 头部（作为 system context 的一部分），提供中期记忆。
- 摘要是**有损压缩**——细节/数字/专有名词可能丢失，但能保持对话连贯性。
- 触发时机：热窗口消息数 ≥ `max_window_messages * 0.8` 时触发后台摘要（不阻塞当前对话请求）。

### 2.4 SQLite 持久化（store.rs）

- 数据库路径：`%APPDATA%/aihelper/conversation.db`
- 使用 `rusqlite`（同步 SQLite 绑定，在 `tokio::task::spawn_blocking` 中调用）
- 表结构：

| 表 | 用途 |
|---|---|
| `conversations` | 对话历史（session_id, role, content, timestamp） |
| `summaries` | 摘要记录（session_id, summary_text, covers_until_timestamp） |
| `facts` | 事实表骨架（key, value, updated_at）——已建表，暂未消费 |

- 应用启动时 `ConversationSession::load()` 从 DB 恢复最近对话 + 摘要。
- 每轮对话后异步写入 DB（不阻塞 LLM 请求）。

### 2.5 与 brain_bridge 的关系

记忆子系统是 brain_bridge（AI 网关，见 `architecture-brain.md`）的支撑能力：
- brain_bridge 在组装 prompt 前，先向 `ConversationSession` 查询"这轮对话需要哪些历史上下文"。
- `ConversationSession` 返回"热窗口原文 + 摘要"，brain_bridge 拼装最终 messages 数组发给云端 LLM。
- 摘要压缩本身也通过 brain_bridge 调用 LLM 完成——**记忆子系统和对话共用同一个网关**。

---

## 三、与各模块的关系

| 调用方 | 交互方式 | 说明 |
|---|---|---|
| `commands.rs::send_chat_message` | `session.get_context() → messages` | 用户对话前，从热窗口提取上下文 |
| `commands.rs::send_chat_message` | `session.add_message()` | 对话后，新消息写入热窗口 + DB |
| `companion_reactor` | `session.get_context()` | 陪伴反应也带上对话上下文 |
| `summary.rs` | `brain_bridge.chat_stream()` | 摘要压缩调 brain_bridge 做 LLM 总结 |
| 语音管线（未来） | 复用同一 `ConversationSession` | 语音对话的记忆不走独立路径 |

---

## 四、已实现 vs 待实现

| 能力 | 状态 | 说明 |
|---|---|---|
| 热窗口（滑动窗口原文） | **已实现** | `session.rs`，默认保留最近 20 条 |
| 滚动摘要 | **已实现** | `summary.rs`，调 brain_bridge 生成摘要 |
| SQLite 持久化 | **已实现** | `store.rs`，conversations + summaries + facts 表 |
| 应用重启后恢复对话 | **已实现** | `ConversationSession::load()` |
| 事实表自动抽取 | **骨架** | `facts` 表已建，尚无抽取逻辑 |
| 向量检索长期记忆 | **待实现** | 需要 embedding 模型 + 向量库 |
| DB 加密 | **待实现** | 当前明文，需加 SQLite 加密扩展 |

---

## 五、未来扩展：向量检索增强

当前的热窗口 + 摘要组合能覆盖短期和中期记忆，但长期记忆（"三天前用户说过 XX"）仍然缺失。未来计划：

### 5.1 Embedding 模型

- **复用云端 LLM 供应商的 embedding API**：多数 OpenAI 兼容供应商提供 `/v1/embeddings` 端点，可通过 brain_bridge 的网关层调用，不需要额外的本地模型。
- 也可考虑本地 embedding 模型（bge-m3 / Qwen3-Embedding），但需要额外部署——当前 MVP 阶段优先走云端。

### 5.2 向量存储

- **sqlite-vec**（SQLite 扩展）：单文件、无需独立服务，可直接挂在已有的 `conversation.db` 上。
- 备选：**LanceDB**（原生 Rust crate、嵌入式零服务），复杂度更高但自带版本化。

### 5.3 记忆抽取

- 当前 `facts` 表是骨架——未来需要一套自动抽取逻辑（检测对话中的关键事实 → ADD/UPDATE/DELETE 写入 facts 表），可调 brain_bridge 做 LLM 抽取判断。
- 注意：纯语义相似度检索对"最近发生的事"有新近度盲区——近期上下文必须靠热窗口硬保留，不能指望向量检索兜底。

---

## 六、开放问题

- **摘要触发时机优化**：当前按消息条数阈值触发，未来应改为按 token 数估算（不同消息长度差异大，条数阈值不够精确）。
- **事实表抽取逻辑**：facts 表已建但无消费方——需要设计自动抽取 + 查询注入的 pipeline。
- **DB 加密方案**：当前对话历史明文存储，需要加加密层（见 `architecture-reliability.md` 2.6）。
- **embedding 端点选型**：云端 embedding API vs 本地模型——需要实测延迟和成本后决定。
- **摘要质量评估**：有损压缩可能丢失关键信息——需要一种机制让用户/系统感知到"这条信息被摘要压掉了"。

---

*文档版本：v2.0 · 最后更新：2026-07-16（全量重写：从纯规划文档改为反映已实现的记忆子系统——热窗口 + 滚动摘要 + SQLite 持久化；移除本地 MoE 模型/KV cache/Mem0 sidecar 等已废弃的本地部署依赖讨论；向量检索增强降级为"未来扩展"章节）*
