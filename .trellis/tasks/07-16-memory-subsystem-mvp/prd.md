# 记忆子系统 MVP：分辨率衰减窗口 + 增量摘要 + 事实抽取 + 持久化

## 背景

brain_bridge 已上线（`07-16-brain-bridge-gateway` 完成），但当前 `send_chat_message` 每轮只传入
用户这一一句话（`commands.rs:102` 有 TODO 注释标记了插入点），没有任何历史上下文。这意味着：

- 模型每轮都是"失忆"的，无法引用之前说过的话。
- 应用重启后，之前的对话完全消失。
- companion 定位的核心体验——"一直陪着聊"——不可能实现。

本任务搭建记忆子系统的 MVP 地基，让对话有"连续的记忆"。

## Goal

实现一个常驻 `ConversationSession`，在每次 `send_chat_message` 调用时，自动组装上下文
（热区原文 + 温区摘要）喂给 brain_bridge，同时把每一轮对话落 SQLite 持久化，跨重启不丢失。

## 核心设计（继承自父任务 `07-16-mvp-pivot-companion` 决策 #6）

**分辨率衰减**，三区：

| 区 | 内容 | 保留策略 |
|---|---|---|
| 热区 | 最近 K 轮对话原文 | 硬保留，永不压缩，原样塞入 prompt |
| 温区 | 超出热区的旧对话 | 增量摘要（每滑出 M 轮触发一次小批量摘要，合并到常驻摘要文本） |
| 冷区 | 结构化事实条目 | 独立抽取（不经过摘要有损滤镜），本轮 MVP 只做存储骨架，检索留后续 |

关键原则：
- 原始轮次**全部落 SQLite，永不物理删除**；摘要/窗口只决定"这次默认塞给模型什么"。
- 应用内只有一个常驻 `ConversationSession`（不是多会话模型），跨重启需要持久化。
- 增量摘要频率：小批量高频次（不是攒到阈值才一次性总结），避免"压缩悬崖"。

## Requirements

### R1：ConversationSession + 持久化

- 应用启动时从 SQLite 加载最近的 ConversationSession（如无则创建新的）。
- 每轮对话（用户消息 + 助手回复）写入 SQLite，带时间戳和轮次序号。
- 应用重启后，历史对话仍可见且仍影响后续回复。

### R2：滑动窗口（热区）

- 最近 K 轮对话原文硬保留在上下文里。
- K 是可配置参数（初始值如 10 轮），不硬编码。

### R3：增量摘要（温区）

- 超出热区的旧对话，每滑出 M 轮触发一次增量摘要（调 brain_bridge 做总结）。
- 摘要是一段常驻文本，新批次摘要合并进去（不是替换）。
- 摘要本身过长时才做低频"元压缩"。
- M 是可配置参数（初始值如 5 轮）。

### R4：上下文组装

- `send_chat_message_impl` 改为：从 ConversationSession 取摘要 + 热区原文 →
  拼成 `Vec<ChatMessage>` → 传给 `brain_bridge.send_prompt()`。
- 组装顺序：摘要（以 system message 形式）→ 热区原文 → 用户当前消息。

### R5：前端历史加载

- 应用启动时，前端能拉取最近的对话历史显示在 UI 里。
- 新增 Tauri 命令 `get_conversation_history`。

### R6：事实抽取骨架（冷区，最小实现）

- 每轮对话结束后，可选地抽取结构化事实条目存入 SQLite。
- MVP 阶段只做存储表结构 + 基础 INSERT，不做自动抽取逻辑和检索注入。
- 这部分是"为未来留接口"，不需要在本轮达到可用质量。

## 范围边界（Non-Goals）

- 不做向量检索注入（sqlite-vec 检索质量调优、embedding 模型选型留后续迭代）。
- 不做自动事实抽取逻辑（只留表结构骨架）。
- 不做多会话/多线程支持（只有一个常驻 session）。
- 不做本地存储加密（architecture-reliability.md 提到的加密需求留后续安全加固轮）。
- 不做摘要/事实抽取的独立模型配置（本轮复用主 BrainConfig 的模型）。

## Acceptance Criteria

- [ ] 应用重启后，此前的对话历史仍可见（前端能显示）且仍影响后续回复
- [ ] 连续对话超过 K 轮后（触发至少一次窗口滑出），回复仍能正确引用较早轮次提到的具体事实
      （验证摘要没有变成"一压就忘"）
- [ ] 每轮对话持久化到 SQLite，`cargo test` 覆盖 ConversationSession 的增删查 + 窗口滑动逻辑
- [ ] `send_chat_message_impl` 不再只传一句话，而是传"摘要 + 热区 + 当前消息"
- [ ] 现有测试（54 passed）不回归，e2e mock cloud 测试仍通过
- [ ] 前端启动时显示历史对话记录

## 依赖

- `07-16-brain-bridge-gateway` ✅（需要 `BrainBridge.send_prompt` 接口、`ChatMessage` 类型）

## Notes

- 摘要压缩本身需要调用 brain_bridge 做一次 LLM 总结，这个调用不走前端 Channel（后台静默执行）。
- SQLite 路径：`%APPDATA%/aihelper/conversation.db`（与 `brain-config.json` 同目录）。
- 摘要调用失败时降级策略：跳过本轮摘要，下一轮重试（不阻塞用户对话）。
