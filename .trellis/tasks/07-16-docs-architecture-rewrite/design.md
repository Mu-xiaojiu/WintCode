# Design：docs-architecture-rewrite

> 创建日期：2026-07-16
> 子任务：docs-architecture-rewrite
> 父任务：07-16-mvp-pivot-companion

## 一、重写策略

5 份架构文档采用**全量重写**策略（非增量修补），理由：
- 原文档的核心架构（Pi sidecar + 本地 MoE 模型 + code_advisor/translator 模块）已整体废弃，增量修补会留下大量语义不一致的"补丁"。
- 新架构（brain_bridge 网关 + companion_reactor + live2d + voice + memory）的模块边界、数据流、依赖关系与旧架构完全不同。

## 二、各文档重写方案

| 文档 | 旧核心 | 新核心 |
|---|---|---|
| architecture.md | Pi sidecar + code_advisor/translator + 屏幕感知 | brain_bridge 网关 + companion_reactor + live2d + voice + memory + perception 六模块 |
| architecture-brain.md | 本地 MoE 模型拓扑 + 显存调度 + Pi 与大脑关系 | brain_bridge 网关架构：Node.js gateway.mjs sidecar + JSONL 协议 + keyring 密钥 + brain-config.json |
| architecture-reliability.md | Pi sidecar 崩溃恢复 + 本地模型 OOM + code_advisor 权限确认 | gateway.mjs 子进程管理 + 云端 LLM API 故障模式 + API key keyring 安全 + 感知隐私 |
| architecture-memory.md | 纯规划：KV cache + Mem0 sidecar + 向量库选型 | 已实现：热窗口 + 滚动摘要 + SQLite 持久化；向量检索降级为未来扩展 |
| architecture-voice.md | 本地 MoE 模型共享 + 显存抢占 + 全本地管线 | 已实现骨架：trait + Stub + VoiceState/VoiceConfig；LLM 复用 brain_bridge 云端网关；引擎选型标注为路线图 |

## 三、验收检查清单

- [ ] 所有文档版本号 v2.0，日期 2026-07-16
- [ ] 无残留 Pi/pi_bridge/code_advisor/translator 引用（版本历史注脚除外）
- [ ] 无残留本地 MoE/显存调度/显存争抢引用（architecture-voice.md 历史对比除外）
- [ ] 交叉引用文件名、章节号一致
- [ ] 模块清单与 `src-tauri/src/lib.rs` 的 mod 声明一致：commands, error, event_bus, perception, brain_bridge, memory, companion_reactor, live2d, voice
