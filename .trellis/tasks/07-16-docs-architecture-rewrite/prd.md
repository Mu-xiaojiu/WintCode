# PRD：文档批量重写 · architecture.md 全家桶同步转型

> 创建日期：2026-07-16
> 状态：in-progress
> 父任务：07-16-mvp-pivot-companion

## 一、背景

2026-07-16 起，项目从"屏幕感知 + Pi 代码开发桥接"全面转型为"AI 陪伴助手（companion reactor + Live2D + 语音管线）"。
5 份架构文档（`docs/architecture*.md`）仍保留大量已废弃架构的描述（Pi / pi_bridge / code_advisor / translator / 本地 MoE 模型共享 / 本地推理抢占），与代码库实际状态严重脱节，必须统一重写。

## 二、当前代码库实际架构

| 模块 | 代码位置 | 职责 |
|---|---|---|
| `brain_bridge` | `src-tauri/src/brain_bridge/` | 唯一 AI 网关：启动 Node.js gateway.mjs 子进程，经 OpenAI 兼容 SSE 流式接口连接可配置云端 LLM；密钥走 keyring（Windows Credential Manager），非敏感配置走 brain-config.json |
| `perception` | `src-tauri/src/perception/` | 前台窗口 hook + 截图 + 变化检测 + 事件触发 |
| `memory` | `src-tauri/src/memory/` | 热窗口（session.rs）+ 滚动摘要（summary.rs）+ SQLite 持久化（store.rs，%APPDATA%/aihelper/conversation.db） |
| `companion_reactor` | `src-tauri/src/companion_reactor/` | 订阅感知事件 → 冷却/概率闸门 → 调 brain_bridge 生成陪伴吐槽 → emit companion-reaction |
| `live2d` | `src-tauri/src/live2d/` | Live2D 模型目录扫描 + manifest 解析 |
| `voice` | `src-tauri/src/voice/` | VoiceState/VoiceConfig + VadEngine/SttEngine/TtsEngine trait + Stub 实现（骨架） |
| `event_bus` | `src-tauri/src/event_bus.rs` | tokio broadcast 事件总线，含感知/聊天/语音/companion 事件类型 |
| `commands` | `src-tauri/src/commands.rs` | Tauri 命令 + 感知 bridge / 屏幕捕获 bridge |

## 三、重写范围

| 文档 | 改动级别 | 说明 |
|---|---|---|
| `architecture.md` | **全量重写** | 移除 Pi/pi_bridge/code_advisor/translator；重写为 brain_bridge + companion_reactor + live2d + voice + memory + perception 六模块架构 |
| `architecture-brain.md` | **全量重写** | 移除本地 MoE 模型拓扑/显存调度章节；重写为 brain_bridge 网关文档（Node.js sidecar、OpenAI 兼容 API、keyring + brain-config.json） |
| `architecture-reliability.md` | **全量重写** | 移除 Pi sidecar 崩溃恢复焦点；重写为 gateway.mjs 子进程管理 + 云端 API 故障模式 + Tauri 应用可靠性 |
| `architecture-memory.md` | **更新** | 从纯规划文档改为反映已实现状态（热窗口 + 摘要 + SQLite 持久化） |
| `architecture-voice.md` | **重写** | 移除本地模型共享/抢占设计；改为语音管线骨架文档（trait + Stub + 候选引擎路线图） |

## 四、验收标准

1. 所有 5 份文档中不再出现 `Pi`（除明确标注的历史迁移说明外）、`pi_bridge`、`code_advisor`、`translator`、`pi-extensions`、`local MoE`、`显存调度` 等已废弃术语
2. 所有文档的版本号更新为 v2.0，日期更新为 2026-07-16
3. 文档间交叉引用保持一致（文件名、章节号、版本号）
4. 所有文档均用中文撰写（代码注释、类型名用英文）
5. 文档反映的模块清单与 `src-tauri/src/lib.rs` 中 `mod` 声明完全一致
