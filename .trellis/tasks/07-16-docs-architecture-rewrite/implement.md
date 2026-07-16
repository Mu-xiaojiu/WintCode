# Implement：docs-architecture-rewrite

> 创建日期：2026-07-16
> 子任务：docs-architecture-rewrite
> 父任务：07-16-mvp-pivot-companion

## 实施记录

### 阶段 1：调研现有文档 ✅

- 读取全部 5 份 `docs/architecture*.md`，确认旧内容：
  - architecture.md（319 行）：Pi sidecar + code_advisor/translator + 屏幕感知，顶部有 deprecation header
  - architecture-brain.md（163 行）：本地 MoE 模型拓扑 + 显存调度，顶部有 deprecation header
  - architecture-reliability.md（104 行）：Pi sidecar 崩溃恢复 + 本地模型 OOM，无 deprecation header
  - architecture-memory.md（77 行）：纯规划文档，讨论 KV cache + Mem0 sidecar
  - architecture-voice.md（97 行）：本地 MoE 模型共享 + 显存抢占 + 全本地管线
- 读取 `src-tauri/src/lib.rs` 确认当前模块清单：commands, error, event_bus, perception, brain_bridge, memory, companion_reactor, live2d, voice
- 读取 `src-tauri/src/` 目录结构确认实际代码文件

### 阶段 2：编写 PRD ✅

- 填写 `.trellis/tasks/07-16-docs-architecture-rewrite/prd.md`
- 定义重写范围、验收标准

### 阶段 3：全量重写 5 份文档 ✅

1. **architecture.md**（319 行 → ~350 行）：
   - 移除 Pi/pi_bridge/code_advisor/translator 全部内容
   - 新架构图：brain_bridge + perception + companion_reactor + memory + live2d + voice
   - 新数据流：前台 hook → 感知 → companion_reactor → brain_bridge → 云端 LLM
   - 新目录结构：反映实际代码布局
   - 新技术栈表：Tauri 2 + Rust + brain_bridge (Node.js gateway.mjs) + keyring + rusqlite
   - 分阶段路线图：5 个阶段（前 3 个已完成）

2. **architecture-brain.md**（163 行 → ~250 行）：
   - 全量重写为 brain_bridge 网关文档
   - 进程拓扑图：Rust 主进程 ↔ gateway.mjs ↔ 云端 LLM
   - JSONL 通信协议（init/chat/chunk/done/error）
   - 密钥管理：keyring + brain-config.json 物理分离
   - BrainBridge 门面：chat_stream + prompt_lock + shutdown_sync
   - 子进程生命周期：启动/监控/退出
   - 故障模式与处理表

3. **architecture-reliability.md**（104 行 → ~150 行）：
   - 移除 Pi sidecar 崩溃恢复焦点
   - 新焦点：gateway.mjs 子进程管理 + 崩溃重启策略（待实现）
   - 云端 LLM API 故障模式（网络/超时/限流/鉴权/中断）
   - API key keyring 安全（已实现）
   - 屏幕感知隐私（已实现：隐私过滤 + 暂停开关）
   - 优先级建议：已实现 vs 下一阶段 vs 可等

4. **architecture-memory.md**（77 行 → ~130 行）：
   - 从纯规划文档改为反映已实现状态
   - 三层结构：session.rs（热窗口）+ summary.rs（滚动摘要）+ store.rs（SQLite）
   - 与 brain_bridge 的关系
   - 已实现 vs 待实现对照表
   - 向量检索增强降级为"未来扩展"章节

5. **architecture-voice.md**（97 行 → ~220 行）：
   - 移除本地 MoE 模型共享/显存抢占/全本地管线
   - 改为骨架文档：VoiceState/VoiceConfig + trait + Stub
   - LLM 改为复用 brain_bridge 云端网关
   - 引擎选型保留但标注为"路线图"
   - 延迟预算更新（LLM 走云端，~200-800ms 首 token）

### 阶段 4：验收检查 ✅

- Grep 检查 `\bPi\b`：仅 3 处，全在版本历史注脚（"移除 Pi/..."），符合预期
- Grep 检查 `pi_bridge|code_advisor|translator`：仅出现在版本历史注脚
- Grep 检查 `MoE|显存调度`：仅 architecture-voice.md 的历史对比段落（解释为什么不再有 GPU 争抢问题）
- 所有文档版本号 v2.0，日期 2026-07-16
- 模块清单与 lib.rs 一致

### 阶段 5：提交 ✅

- Commit 1：5 份架构文档全量重写
- Commit 2：PRD/design/implement 任务跟踪文件
