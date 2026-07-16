# AIHelper 架构设计文档

> ⚠️ **本文档为历史架构记录，部分内容已过时。** 2026-07-16 起，Pi 已被移除，替换为
> `brain_bridge`（通用 OpenAI 兼容网关）。本文档中关于 Pi、pi_bridge、pi-extensions、
> GLM custom-provider 的描述均已失效，保留仅供历史参考。全面架构重写待项目重新设计后进行。
> 当前实际架构：`brain_bridge` 驱动 `gateway.mjs`（Node.js 子进程），经 OpenAI 兼容
> `/v1/chat/completions` SSE 流式接口连接可配置的云端 LLM 供应商。密钥走 keyring
> （Windows Credential Manager），非敏感配置走 `brain-config.json`。详见
> [`.trellis/spec/backend/brain-rpc-protocol.md`](../.trellis/spec/backend/brain-rpc-protocol.md)。

> 一个基于 Tauri + Rust + React + Pi 实现的、可自主感知屏幕的模块化 AI 桌面助手。
> 参考产品：[obeebee.com](https://obeebee.com/)（实时视觉感知 + 语音陪伴）。

> **文档范围**：本文档覆盖当前 MVP 阶段——屏幕感知 + code_advisor + translator + Pi 代码开发桥接。"大脑 / 语音 / 记忆 / 足部"这几块尚未实现，设计拆到独立子文档，实现顺序见「五、分阶段实现路线」：
> - [`architecture-brain.md`](./architecture-brain.md) — 大脑：本地大模型、任务分发、与 Pi 的关系
> - [`architecture-voice.md`](./architecture-voice.md) — 手臂：实时语音连麦管线
> - [`architecture-memory.md`](./architecture-memory.md) — 长对话记忆与上下文架构
> - [`architecture-reliability.md`](./architecture-reliability.md) — 足部：异常处理、安全检测、兜底策略

## 一、项目概述

### 1.1 目标
构建一个常驻桌面的 AI 助手，能够：
- **自主感知屏幕**：检测当前活动窗口（写代码 / 看文档），主动理解内容
- **场景化辅助**：写代码时给建议、阅读文档时翻译与改进
- **模块化扩展**：后续可平滑接入 Live2D 形象、语音、工作流等能力

### 1.2 技术栈

| 层级 | 技术选型 | 说明 |
|------|----------|------|
| 桌面框架 | **Tauri + Rust** | 轻量（~10MB），Rust 后端高性能，资源占用小 |
| 前端 | **React + TypeScript** | 生态成熟，Live2D / Markdown / 代码高亮组件丰富 |
| AI 引擎（代码开发手臂） | **Pi (RPC Mode)** | 以 Node.js sidecar 子进程运行，JSONL over stdin/stdout；定位收窄为"代码开发"手臂，背后接**云端 API**（供应商未定，可配置），详见 `architecture-brain.md` |
| AI 引擎（大脑，规划中） | **本地大模型**（llama.cpp / Vulkan，具体型号会变） | 日常对话与任务分发，独立于 Pi；唯一走本地部署的 AI 引擎，见 `architecture-brain.md` |
| 感知方式 | **事件驱动** | 活动窗口检测 + 屏幕捕获 + 变化检测 |
| 包管理 | **pnpm / Cargo workspace** | 前后端各自 workspace |

### 1.3 为什么这样选
- **Tauri 而非 Electron**：体积小一个数量级，Rust 后端适合做高频屏幕捕获与事件处理。
- **Pi RPC 而非 SDK**：Pi 是 TypeScript 实现，无法在 Rust 进程内直接 `import`；RPC 模式正是为"跨语言/子进程嵌入"设计，Rust 端实现 JSONL 客户端即可驱动。
- **Pi 打包进应用**：通过 Tauri sidecar 机制把 Node runtime + pi 包一起分发，用户无需预装 Node。
- **Pi 只做代码开发、不兼任大脑**：调研确认 Pi 默认工具集（read/write/edit/bash）和系统提示词是照着"编码 agent"设计的，且默认没有权限/沙箱边界；同时把它用作对话大脑、屏幕理解引擎，是让专用工具兼任通用引擎，详见 `architecture-brain.md`。

---

## 二、整体架构

```
AIHelper (Tauri 应用)
│
├── 事件总线 (tokio broadcast/mpsc) ── 模块解耦的核心
│
├── 【感知层】perception-engine
│   监听系统事件 → 决定"何时看屏幕" → 截图 → 变化检测 → 发出"感知事件"
│
├── 【视觉理解】(过渡期: 独立HTTP调用 / 大脑接入后: 大脑工具)
│   截图 → 云端视觉 API(供应商未定) → 转成结构化文字描述
│   ⚠️ 这一步不建议由 Pi 做——Pi 背后接的云端模型是否支持视觉未定，详见 architecture-brain.md「屏幕理解归属」
│
├── 【Pi 桥接 · 代码开发手臂】pi-bridge (Node.js sidecar)
│   Rust 通过 stdin/stdout JSONL 驱动 `pi --mode rpc`（大脑另见 architecture-brain.md）
│   只接收"已转成文字的上下文 + 改代码指令"，不直接看图
│
├── 【功能模块层】modules/ (插件化)
│   每个模块订阅感兴趣的事件、提供各自的提示策略和 UI 视图
│   code-advisor / translator / (规划中: live2d / voice / workflow / brain / memory)
│
└── 【表现层】React UI
    对话界面、设置面板、感知状态指示器、模块视图
```

### 核心数据流（MVP 过渡期）

> ⚠️ **重要**：本数据流是"大脑未实现"的过渡形态。Pi 此时既当"文字理解 + 回答"，又当"代码开发"。大脑接入后，对话/理解/路由移交大脑，Pi 退回纯代码开发角色，详见 `architecture-brain.md`「屏幕理解归属」。完整进程拓扑见 `architecture-brain.md`「二、进程拓扑」。

```
系统事件 (窗口切换 / 保存 / 空闲)
  → 感知引擎: 判断"值得看" → 截图 + 变化检测
  → 事件总线广播 ScreenPerceived { image, activeWindow, context, reason }
  → 相关模块订阅
  → 【过渡】视觉理解: 截图 → 云端视觉 API(供应商未定) → 结构化文字描述 (大脑接入后并入大脑)
  → Pi Bridge: 调用 pi --mode rpc, sendUserMessage(文字描述 + 图像可选)
       注: 图像仅当 Pi 背后接的云端模型支持多模态时才附带; 具体供应商未定
  → Pi 返回文本 / 工具调用 → 前端渲染为消息卡片
```

### 完整蓝图与本文档的关系

用户构想的完整系统是"大脑 + 手臂 + 足部"三层，当前 MVP 只实现了其中一部分。对照关系：

| 用户构想 | 具体能力 | 落地状态 / 文档位置 |
|---|---|---|
| 大脑 | 本地大模型对话 + 任务分发（**本地部署**，型号会变） | 规划中，见 `architecture-brain.md` |
| （感知能力） | 屏幕理解（截图→结构化文字，**云端 API**，供应商未定） | 规划中，见 `architecture-brain.md`「屏幕理解归属」；MVP 过渡期由 perception 内联调用云端视觉 API |
| 手臂 | 屏幕感知 + 建议（code_advisor / translator） | **本文档覆盖，MVP 阶段** |
| 手臂 | 实时语音连麦（STT/TTS/语音快脑**均本地**，与大脑共享显存——"手臂云端化"原则的唯一例外） | 规划中，见 `architecture-voice.md` |
| 手臂 | 纯代码开发（Pi，背后接**云端 API**） | 部分覆盖（本文档的 Pi 桥接），定位收窄说明见 `architecture-brain.md` |
| （支撑能力） | 长对话记忆，不降智不丢上下文 | 规划中，见 `architecture-memory.md` |
| 足部 | 异常处理、安全检测、兜底（若涉及模型能力同样走**云端 API**） | 仅有 sidecar 重启这一项，远不完整，见 `architecture-reliability.md` |

---

## 三、目录结构（模块化核心）

```
AIHelper/
├── package.json                    # pnpm workspaces 根配置
├── pnpm-workspace.yaml
├── Cargo.toml                      # Cargo workspace 根
│
├── src-tauri/                      # Rust 后端（主进程）
│   ├── Cargo.toml
│   ├── tauri.conf.json             # 含 sidecar 配置 (pi-node)
│   ├── src/
│   │   ├── main.rs                 # 入口，注册命令、启动各子系统
│   │   ├── lib.rs
│   │   ├── event_bus.rs            # tokio broadcast + mpsc 事件总线
│   │   │
│   │   ├── perception/             # 【感知引擎模块】
│   │   │   ├── mod.rs
│   │   │   ├── window_tracker.rs   # 活动窗口检测 (标题/进程/路径)
│   │   │   ├── screen_capture.rs   # 屏幕 / 窗口截图
│   │   │   ├── change_detector.rs  # 图像哈希，避免重复分析
│   │   │   └── trigger.rs          # 事件触发器 (焦点切换/保存/空闲)
│   │   │
│   │   ├── pi_bridge/              # 【Pi RPC 桥接模块】
│   │   │   ├── mod.rs
│   │   │   ├── sidecar.rs          # 启动/监控 pi --mode rpc 子进程
│   │   │   ├── rpc_client.rs       # JSONL 读写客户端
│   │   │   └── protocol.rs         # Pi RPC 消息类型
│   │   │
│   │   ├── brain/                  # 【大脑】本地模型对话+路由 (规划中, 见 architecture-brain.md)
│   │   │                           # agent loop 用 Rust 原生 reqwest 调模型服务, 非 sidecar
│   │   │
│   │   ├── vision/                 # 【视觉理解】截图→文字描述 (规划中)
│   │   │                           # 调云端视觉 API(供应商未定); MVP 过渡期由 perception 内联调用
│   │   │
│   │   ├── memory/                 # 【记忆】上下文管理 (规划中, 见 architecture-memory.md)
│   │   │                           # rusqlite + sqlite-vec, 主进程内异步任务
│   │   │
│   │   ├── voice/                  # 【语音手臂】实时语音管线 (规划中, 见 architecture-voice.md)
│   │   │
│   │   ├── modules/                # 【功能模块层】每个子目录 = 一个插件
│   │   │   ├── mod.rs              # Module trait + 注册表
│   │   │   ├── code_advisor/       # 代码建议模块
│   │   │   └── translator/         # 翻译 / 文档改进模块
│   │   │
│   │   └── commands.rs             # 暴露给前端的 Tauri 命令
│   │
│   └── sidecar/                    # Pi 运行时打包
│       ├── pi-node                 # 打包的 Node 二进制
│       └── pi-package/             # @earendil-works/pi-coding-agent
│
├── src/                            # React 前端
│   ├── main.tsx
│   ├── App.tsx
│   ├── pages/
│   │   ├── ChatPage.tsx            # 主对话界面
│   │   └── SettingsPage.tsx        # 设置面板
│   ├── components/
│   │   ├── chat/                   # 消息流、输入框、代码块渲染
│   │   ├── perception/             # 感知状态指示器
│   │   └── common/
│   ├── hooks/
│   │   ├── useTauriEvent.ts        # 订阅 Rust 事件
│   │   └── useChat.ts              # 对话状态
│   ├── store/                      # zustand 状态管理
│   │   └── chatStore.ts
│   └── styles/
│
├── packages/                       # monorepo 共享代码
│   ├── shared-types/               # Rust↔TS 共享类型 (ts-rs 自动生成)
│   │   └── src/types.ts            # PerceptionEvent, ChatMessage...
│   └── ui-components/              # 可复用 UI 组件
│
└── docs/
    ├── architecture.md             # 本文档（主架构，MVP 范围）
    ├── architecture-brain.md       # 大脑：本地模型选型、进程拓扑、任务分发
    ├── architecture-voice.md       # 语音手臂：实时语音连麦管线
    ├── architecture-memory.md      # 记忆：长对话记忆与上下文架构
    └── architecture-reliability.md # 足部：异常处理、安全检测、兜底
```

---

## 四、核心模块设计

### 4.1 事件总线 (`event_bus.rs`)
- 基于 `tokio::sync::broadcast`（可丢消息的场景）+ `tokio::sync::mpsc`（点对点请求-响应，如大脑调 pi_bridge），全异步、多订阅者。
- 核心事件类型（MVP 范围）：
  - `ScreenPerceived` — 感知到屏幕内容变化（**可丢弃**，旧的过时无所谓）
  - `ChatMessage` — 对话消息（用户/Pi）（**不可丢弃**，丢了等于聊天记录消失）
  - `ModuleAction` — 模块请求执行动作
  - `SystemState` — 系统状态变更（空闲/活跃）
- **语音相关事件**（规划中，见 `architecture-voice.md` 第六章）：`VoiceInputPartial` / `VoiceInputFinal` / `AssistantSpeaking` / `AssistantSpeechDone` / `InterruptDetected`——接入语音手臂时在事件枚举里补齐，不影响现有 MVP 代码。语音快脑走本地部署、与大脑共享同一模型实例（见 `architecture-brain.md` 4.1），触发的抢占/优先级问题详见 `architecture-voice.md` 五、。
- 所有模块通过订阅事件解耦，互不直接依赖。新增能力只需"订阅事件"，不改核心。
- **已知问题**：`broadcast` 在订阅者处理慢时会丢消息而非背压等待——需要按可靠性分级处理（ChatMessage 不能丢，改用 mpsc 或先落 SQLite 再广播），方案见 `architecture-reliability.md` 2.4 节。

### 4.2 感知引擎 (`perception/`)
- **window_tracker**：检测当前聚焦窗口的标题 + 进程名 + 可执行路径，用于场景判别（"VSCode 写代码" vs "Chrome 看文档"）。
- **screen_capture**：捕获活动窗口或全屏图像，输出可供多模态模型使用的 buffer / base64。
- **change_detector**：对截图计算感知哈希（pHash），与上次对比；内容未变化则跳过推理，节省 token 与算力。
- **trigger**：组合多种触发器——窗口焦点切换、文件保存、剪贴板变化、空闲后恢复活动；MVP 先实现"窗口焦点切换"。

### 4.3 Pi 桥接 (`pi_bridge/`)
- **sidecar**：通过 Tauri sidecar 机制启动 `pi --mode rpc`，监控进程存活，异常退出自动重启。
- **rpc_client**：异步读写子进程 stdin/stdout，按 Pi 的 JSONL 协议收发消息。
- **protocol**：用 `serde` 定义消息类型，并用 `ts-rs` 导出 TypeScript 类型，实现前后端类型共享。
- **定位澄清**：Pi 背后接的是**云端 API**（供应商未定，见 `architecture-brain.md` 四、五节），`@earendil-works/pi-ai` 已内置识别一批主流云端 provider（Cerebras/xAI/DeepSeek/Together AI/OpenAI/Anthropic 等），也支持 custom-provider 机制指向任意 OpenAI 兼容端点（含本地 Ollama/vLLM/LM Studio，机制本身云端本地通用，但本项目里 Pi 走云端），协议层面支持图片输入——但**实际能否"看图"取决于所接模型是否多模态，这是配置选择，不是 Pi 的固有限制**，具体供应商/模型是否支持视觉需要在选型时确认。屏幕截图的视觉理解由独立的云端视觉 API（供应商同样未定，可与 Pi 用不同供应商）完成后再转成文字喂给 Pi，见 `architecture-brain.md`「屏幕理解归属」。Pi 默认没有权限/沙箱边界，以宿主进程权限运行——这一条和 Pi 背后接本地还是云端模型无关，因为 Pi 进程本身（bash/write/edit 的执行者）始终跑在本机；如果 code_advisor 要无人值守自动调用 Pi 执行 bash/write/edit，必须在这一层补权限确认机制，见 `architecture-reliability.md` 2.6 节。
- **JSONL 细节**：官方协议要求严格按 `\n` 分隔记录，Node 的 `readline` 还会按 U+2028/U+2029 分割，Rust 客户端实现要自己按 `\n` 切，不能直接照抄 Node 的行为。

### 4.4 功能模块层 (`modules/`)
- 定义统一的 `Module` trait：
  ```rust
  pub trait Module: Send + Sync {
      fn id(&self) -> &str;
      fn handles(&self) -> &[EventType];        // 订阅哪些事件
      fn system_prompt(&self) -> &str;          // 该模块的提示策略
      async fn on_event(&self, event: &Event);  // 事件回调
  }
  ```
- **code_advisor**：检测到 IDE 窗口 → 截图 → 视觉理解转文字描述 → 连同上下文交给 Pi 给出代码建议（截图本身不直接发给 Pi，见 4.3「定位澄清」）。
- **translator**：检测到浏览器 / PDF 阅读 → 翻译 + 改进建议。
- 每个模块可自带 Tauri 命令和前端视图，实现即插即用。
- **范围说明**：`code_advisor` 目前是"看屏幕给建议卡片"的被动推荐模块，和用户构想里"纯代码开发功能模块"（读写文件、跑命令、真正改代码）不是一回事——后者建议直接复用 Pi 本身的能力（见 `architecture-brain.md`），而不是把 `code_advisor` 升级成一个完整 coding agent。
- **trait 签名需要加固**：`on_event` 目前没有返回值和超时约束，一个模块出错/卡住会影响整个事件循环，需要改为返回 `Result` 并在调用侧加超时，见 `architecture-reliability.md` 2.3 节。

---

## 五、分阶段实现路线

### 阶段 1：脚手架与基础链路（打通端到端）
1. 初始化 Tauri + React + TypeScript 项目，配置 pnpm / Cargo workspace
2. 搭建目录结构核心部分
3. 实现事件总线 `event_bus.rs`
4. 实现 Pi sidecar 启动 + RPC 客户端（先验证 `pi --mode rpc` 跑通）
5. 前端基础对话界面（发消息、收 Pi 回复）
6. **验收**：UI 里输入文字，Pi 能回复 → Tauri↔Pi 链路通

### 阶段 2：屏幕感知（让助手"看得见"）✅ 已完成（2a: `07-13-phase2-window-perception`，2b: `07-15-phase2b-screen-capture`，均已归档至 `.trellis/tasks/archive/2026-07/`）
7. 实现 `window_tracker`（先支持 Windows）
8. 实现 `screen_capture` + `change_detector`
9. 实现 `trigger`（先做"窗口焦点切换"触发器）
10. 感知事件接入事件总线，前端显示感知状态指示器
11. **验收**：切换到 VSCode，助手能检测到并在 UI 显示"你在写代码" —— 2026-07-16 实测通过：`pnpm tauri dev` 实机切换到 VSCode，日志确认 `process_name=Code, scene=Coding`，`window changed` → `screen captured` 链路正常触发，前端指示器同步刷新。

### 阶段 3：第一个功能模块（code_advisor）
12. 定义 `Module` trait 和模块注册表
13. 实现 code_advisor：感知事件 → 组装 prompt → 调 Pi → 渲染建议卡片
14. **验收**：写代码时，助手主动给出建议

### 阶段 4：打磨与扩展点
15. 设置面板（模型配置、感知频率、模块开关）
16. translator 模块（验证模块化设计）
17. 完善 sidecar 打包（Node runtime + pi 包打进应用）
18. 编写"新增模块指南"文档

### 阶段 5+：大脑、语音、记忆、足部（另行规划）

本文档的路线图止步于当前 MVP。大脑接入、语音连麦、长对话记忆、可靠性与安全加固，分别在 `architecture-brain.md`、`architecture-voice.md`、`architecture-memory.md`、`architecture-reliability.md` 中设计，实现顺序和验收标准待这些文档评审后再排入路线图。

---

## 六、关键依赖（预期）

### Rust 侧
| 依赖 | 用途 |
|------|------|
| `tauri` | 桌面框架主进程 |
| `tokio` | 异步运行时、broadcast 事件总线 |
| `serde` / `serde_json` | 序列化、Pi RPC JSONL 处理 |
| `ts-rs` | Rust → TypeScript 类型生成，前后端共享类型 |
| `screenshots` | 屏幕截图捕获 |
| `active-win` (或等价方案) | 检测当前活动窗口 |
| `image` | 图像处理、哈希计算 |

### 前端
| 依赖 | 用途 |
|------|------|
| `@tauri-apps/api` | 调用 Rust 命令、监听事件 |
| `react` / `react-dom` | UI 框架 |
| `zustand` | 轻量状态管理 |
| `react-markdown` | 渲染 Pi 返回的 Markdown |
| `pixi-live2d-display` (未来) | Live2D 形象 |

### Pi
| 依赖 | 用途 |
|------|------|
| `@earendil-works/pi-coding-agent` | AI 引擎，以 sidecar 方式运行 `pi --mode rpc` |

---

## 七、模块化扩展指南（为后续铺路）

新增一个功能（例如 Live2D 形象）只需三步：

1. 在 `src-tauri/src/modules/` 下新建子目录，实现 `Module` trait
2. 在前端 `src/components/` 添加对应视图
3. 注册到模块表

**无需改动任何核心代码** —— 这正是模块化架构的核心收益。

---

## 八、相关文档

| 文档 | 内容 |
|---|---|
| [`architecture-brain.md`](./architecture-brain.md) | 大脑：进程拓扑、本地大模型选型、屏幕理解归属、任务分发路由、与 Pi 的关系 |
| [`architecture-voice.md`](./architecture-voice.md) | 手臂：实时语音连麦管线设计 |
| [`architecture-memory.md`](./architecture-memory.md) | 长对话记忆与上下文架构 |
| [`architecture-reliability.md`](./architecture-reliability.md) | 足部：异常处理、安全检测、兜底策略 |

评审过程中的调研原文（硬件选型、Pi 能力核实、语音管线、记忆架构的外部资料来源）存档在 `.trellis/tasks/07-07-arch-review-hw-advice/research/`。

---

*文档版本：v1.5 · 最后更新：2026-07-08（修订：用户确认语音快脑改回本地部署，理由是云端网络往返威胁"接话感"低延迟目标——这是"手臂默认云端"原则的唯一例外，与大脑共享同一块 24GB 显存；同步更新「完整蓝图与本文档的关系」对照表的语音连麦行、事件总线小节的部署归属说明，完整影响面见 architecture-brain.md 四、和 architecture-voice.md）*
