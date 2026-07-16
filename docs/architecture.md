# AIHelper 架构设计文档

> 一个基于 Tauri + Rust + React 实现的 AI 桌面陪伴助手，具备屏幕感知、Live2D 形象、语音交互和长期对话记忆能力。
> 参考产品：[obeebee.com](https://obeebee.com/)（实时视觉感知 + 语音陪伴）。

> **文档范围**：本文档覆盖 AIHelper 的整体架构和当前实现状态。各子系统的深入设计拆到独立子文档：
> - [`architecture-brain.md`](./architecture-brain.md) — AI 网关：brain_bridge 架构、云端 LLM 对接、密钥管理
> - [`architecture-voice.md`](./architecture-voice.md) — 语音手臂：VAD/STT/TTS 管线设计
> - [`architecture-memory.md`](./architecture-memory.md) — 记忆子系统：热窗口 + 滚动摘要 + SQLite 持久化
> - [`architecture-reliability.md`](./architecture-reliability.md) — 可靠性：子进程管理、故障兜底、安全加固

---

## 一、项目概述

### 1.1 目标

构建一个常驻桌面的 AI 陪伴助手，能够：
- **自主感知屏幕**：检测当前活动窗口（写代码 / 看文档 / 刷网页），主动理解上下文
- **陪伴反应**：根据感知到的场景，以可配置概率主动"吐槽"或关心用户，而非被动等待指令
- **Live2D 形象**：前端展示可交互的 Live2D 模型，提供视觉存在感
- **语音交互**（骨架已就绪，引擎待接入）：实时语音连麦，追求"像人聊天"的低延迟接话感
- **长期记忆**：跨会话记住对话上下文，不降智不丢失
- **可配置云端 LLM**：支持任意 OpenAI 兼容端点，用户自由切换供应商/模型

### 1.2 技术栈

| 层级 | 技术选型 | 说明 |
|------|----------|------|
| 桌面框架 | **Tauri 2 + Rust** | 轻量（~10MB），Rust 后端高性能，资源占用小 |
| 前端 | **React + TypeScript** | 生态成熟，Live2D / Markdown 组件丰富 |
| AI 网关 | **brain_bridge**（Node.js gateway.mjs sidecar） | Rust 启动 Node.js 子进程，JSONL over stdin/stdout 通信；网关经 OpenAI 兼容 SSE 流式接口连接可配置的云端 LLM |
| 密钥存储 | **keyring**（Windows Credential Manager） | API key 走系统级安全存储，永不写入配置文件或前端 |
| 非敏感配置 | **brain-config.json**（`%APPDATA%/aihelper/`） | baseUrl/model/provider 等非敏感配置持久化 |
| 对话持久化 | **rusqlite**（`%APPDATA%/aihelper/conversation.db`） | 对话历史 + 记忆事实表 |
| 感知方式 | **事件驱动** | 活动窗口检测 + 屏幕捕获 + 变化检测 |
| 包管理 | **pnpm / Cargo** | 前后端各自 workspace |

### 1.3 为什么这样选

- **Tauri 而非 Electron**：体积小一个数量级，Rust 后端适合做高频屏幕捕获与事件处理。
- **Node.js 网关而非纯 Rust HTTP**：云端 LLM 的 SSE 流式解析、OpenAI 兼容协议适配在 Node.js `@ai-sdk/openai-compatible` 生态中最成熟；Rust 侧用 JSONL 驱动子进程，两边各取所长。
- **keyring 而非配置文件**：API key 是用户最敏感的凭据，必须走操作系统级安全存储（Windows Credential Manager），不能明文落盘。
- **OpenAI 兼容 API**：不绑死任何供应商，用户可在 OpenAI / DeepSeek / Cerebras / xAI / 本地 Ollama / LM Studio 之间自由切换，只需改配置。

---

## 二、整体架构

```
AIHelper (Tauri 2 应用)
│
├── 事件总线 event_bus.rs (tokio broadcast)
│   模块解耦核心，全异步多订阅者
│
├── 【感知层】perception/
│   foreground_hook → 去抖 → 隐私过滤 → publish WindowFocused
│   screen_capture + change_detector → publish ScreenCaptured
│
├── 【AI 网关】brain_bridge/
│   Rust 启动 Node.js gateway.mjs 子进程
│   JSONL over stdin/stdout 双向通信
│   gateway.mjs → OpenAI 兼容 SSE → 云端 LLM 供应商
│   密钥：keyring（Windows Credential Manager）
│   配置：brain-config.json（baseUrl/model/provider）
│
├── 【陪伴反应器】companion_reactor/
│   订阅 WindowFocused → 冷却/概率闸门 →
│   调 brain_bridge 生成陪伴吐槽 → emit companion-reaction
│
├── 【记忆子系统】memory/
│   热窗口（session.rs）+ 滚动摘要（summary.rs）+ SQLite（store.rs）
│   对话历史持久化到 %APPDATA%/aihelper/conversation.db
│
├── 【Live2D】live2d/
│   模型目录扫描 + manifest 解析
│   前端 pixi-live2d-display 渲染
│
├── 【语音骨架】voice/（引擎待接入）
│   VoiceState/VoiceConfig + VadEngine/SttEngine/TtsEngine trait
│   Stub 实现（日志告警，不执行真实逻辑）
│
└── 【表现层】React UI
    对话界面、设置面板、感知指示器、Live2D 舞台、语音指示器、陪伴反应卡片
```

### 核心数据流

```
用户场景：在 VSCode 写代码，切到 Chrome 看文档
│
├── Windows OS 触发前台窗口变更事件
│   → foreground_hook（专用 OS 线程 + SetWinEventHook）
│   → 去抖 + 隐私过滤
│   → event_bus.publish(WindowFocused { title, process, scene })
│
├── perception_bridge 订阅 WindowFocused
│   → emit "perception-update" 给前端（UI 安全载荷）
│
├── screen_capture_bridge 订阅 WindowFocused
│   → 截图 + 变化检测
│   → emit "screen-captured" 给前端（不含 image）
│
├── companion_reactor 订阅 WindowFocused
│   → 冷却检查（距上次反应 > min_interval?）
│   → 概率闸门（随机数 < reaction_probability?）
│   → 调 brain_bridge.chat_stream(prompt + persona + 记忆上下文)
│   → 流式接收 gateway.mjs → 云端 LLM 的 token
│   → emit "companion-reaction" 给前端
│
└── 用户在对话框输入消息
    → commands.send_chat_message
    → brain_bridge.chat_stream(message + 记忆上下文)
    → memory.session 热窗口更新 + 可选摘要
    → 流式 emit chat-reply 给前端
```

### 完整蓝图与落地状态

| 能力 | 落地状态 | 文档位置 |
|---|---|---|
| AI 网关（brain_bridge + gateway.mjs） | **已实现** | `architecture-brain.md` |
| 屏幕感知（window_tracker + screen_capture + change_detector） | **已实现** | 本文档 §4.2 |
| 陪伴反应器（companion_reactor） | **已实现** | 本文档 §4.4 |
| 对话记忆（热窗口 + 滚动摘要 + SQLite） | **已实现** | `architecture-memory.md` |
| Live2D 模型管理（目录扫描 + manifest） | **已实现** | 本文档 §4.5 |
| 语音管线骨架（trait + Stub） | **已实现（骨架）** | `architecture-voice.md` |
| 实时语音连麦（VAD/STT/TTS 引擎接入） | 待实现 | `architecture-voice.md` |
| Live2D 动作/表情联动 | 待实现 | — |
| 记忆检索增强（向量库） | 待实现 | `architecture-memory.md` |
| 可靠性加固（看门狗、加密、权限确认） | 待实现 | `architecture-reliability.md` |

---

## 三、目录结构

```
AIHelper/
├── package.json                    # pnpm workspace 根配置
├── Cargo.toml                      # Cargo workspace 根
│
├── src-tauri/                      # Rust 后端（主进程）
│   ├── Cargo.toml
│   ├── tauri.conf.json
│   ├── src/
│   │   ├── main.rs                 # 入口
│   │   ├── lib.rs                  # 模块注册 + Tauri Builder 配置
│   │   ├── commands.rs             # Tauri 命令 + 感知/捕获 bridge
│   │   ├── error.rs                # 统一错误类型
│   │   ├── event_bus.rs            # tokio broadcast 事件总线 + AppEvent 枚举
│   │   │
│   │   ├── perception/             # 【感知引擎】
│   │   │   ├── mod.rs
│   │   │   ├── foreground_hook.rs  # Windows SetWinEventHook（专用 OS 线程）
│   │   │   ├── window_tracker.rs   # 活动窗口检测（标题/进程/路径）
│   │   │   ├── screen_capture.rs   # 窗口截图（xcap）
│   │   │   ├── change_detector.rs  # 感知哈希，跳过无变化帧
│   │   │   └── trigger.rs          # 事件触发器
│   │   │
│   │   ├── brain_bridge/           # 【AI 网关】
│   │   │   ├── mod.rs              # BrainBridge 门面 + chat_stream
│   │   │   ├── sidecar.rs          # 启动/监控 gateway.mjs Node 子进程
│   │   │   ├── rpc_client.rs       # JSONL 读写客户端（stdin/stdout）
│   │   │   ├── protocol.rs         # JSONL 消息类型定义
│   │   │   ├── config.rs           # brain-config.json 读写（非敏感配置）
│   │   │   ├── credentials.rs      # keyring API key 存取（敏感凭据）
│   │   │   └── gateway/            # Node.js 网关脚本
│   │   │       ├── gateway.mjs     # OpenAI 兼容 SSE → JSONL 流式桥接
│   │   │       └── package.json    # @ai-sdk/openai-compatible 依赖
│   │   │
│   │   ├── memory/                 # 【记忆子系统】
│   │   │   ├── mod.rs
│   │   │   ├── session.rs          # 热窗口管理（最近 N 轮原文）
│   │   │   ├── summary.rs          # 滚动摘要压缩
│   │   │   └── store.rs            # SQLite 持久化（rusqlite）
│   │   │
│   │   ├── companion_reactor/      # 【陪伴反应器】
│   │   │   ├── mod.rs              # 模块入口 + run_companion_reactor
│   │   │   ├── reactor.rs          # 冷却/概率闸门 + brain_bridge 调用
│   │   │   └── persona.rs          # 人格 prompt 模板
│   │   │
│   │   ├── live2d/                 # 【Live2D 模型管理】
│   │   │   ├── mod.rs              # 模块入口 + scan_live2d_models 命令
│   │   │   └── model_manifest.rs   # manifest.json 解析
│   │   │
│   │   └── voice/                  # 【语音骨架】（引擎待接入）
│   │       ├── mod.rs              # VoiceState/VoiceConfig + 命令
│   │       └── pipeline.rs         # VadEngine/SttEngine/TtsEngine trait + Stub
│   │
│   └── examples/
│       └── keyring_spike.rs        # keyring 集成验证
│
├── src/                            # React 前端
│   ├── main.tsx
│   ├── App.tsx                     # 主布局
│   ├── App.css
│   ├── types.ts                    # TypeScript 类型定义
│   ├── components/
│   │   ├── ChatPanel.tsx           # 对话界面
│   │   ├── SettingsPanel.tsx       # 设置面板（baseUrl/model/provider/apiKey）
│   │   ├── PerceptionIndicator.tsx # 感知状态指示器
│   │   ├── Live2DStage.tsx         # Live2D 渲染舞台
│   │   └── VoiceIndicator.tsx      # 语音状态指示器
│   └── hooks/
│       └── useTauriEvent.ts        # 订阅 Rust 事件
│
└── docs/
    ├── architecture.md             # 本文档（整体架构）
    ├── architecture-brain.md       # AI 网关：brain_bridge 架构
    ├── architecture-voice.md       # 语音手臂：VAD/STT/TTS 管线
    ├── architecture-memory.md      # 记忆子系统
    └── architecture-reliability.md # 可靠性与安全
```

---

## 四、核心模块设计

### 4.1 事件总线 (`event_bus.rs`)

- 基于 `tokio::sync::broadcast`，全异步、多订阅者。
- 核心事件类型（`AppEvent` 枚举）：
  - `WindowFocused` — 前台窗口切换（含标题、进程名、场景判别）
  - `ScreenCaptured` — 屏幕截图完成（含感知哈希，用于变化检测）
  - `ChatMessage` — 对话消息（用户输入 / 助手回复）
  - `CompanionReaction` — 陪伴反应器生成的吐槽/关心
  - `VoiceInputPartial` — 语音流式识别中间结果（骨架，尚未发射）
  - `VoiceInputFinal` — 语音一句话识别完成（骨架，尚未发射）
  - `AssistantSpeaking` — TTS 开始播放（骨架，尚未发射）
  - `AssistantSpeechDone` — TTS 播放结束（骨架，尚未发射）
  - `InterruptDetected` — 用户打断检测（骨架，尚未发射）
- 所有模块通过订阅事件解耦，互不直接依赖。新增能力只需"订阅事件"，不改核心。
- **已知限制**：`broadcast` 在订阅者处理慢时会丢消息而非背压等待——需要按可靠性分级处理（ChatMessage 不能丢），方案见 `architecture-reliability.md`。

### 4.2 感知引擎 (`perception/`)

- **foreground_hook**：Windows `SetWinEventHook`（专用 OS 线程），实时捕获前台窗口变更事件；通过 channel 将 hwnd 发送到异步侧。
- **window_tracker**：检测当前聚焦窗口的标题 + 进程名 + 可执行路径，用于场景判别（"VSCode 写代码" vs "Chrome 看文档"）。
- **screen_capture**：使用 `xcap` 捕获活动窗口图像。
- **change_detector**：对截图计算感知哈希（pHash），与上次对比；内容未变化则跳过。
- **trigger**：组合多种触发器——窗口焦点切换（已实现）、文件保存（规划）、剪贴板变化（规划）、空闲恢复（规划）。
- **隐私过滤**：检测到密码管理器、浏览器隐私模式、银行/支付类窗口时自动暂停感知。

### 4.3 AI 网关 (`brain_bridge/`)

brain_bridge 是 AIHelper 的**唯一 AI 出口**——所有需要 LLM 能力的模块（对话、陪伴反应、未来的语音和记忆摘要）都通过 brain_bridge 调用，不各自直连云端 API。

- **sidecar.rs**：Rust 通过 `tokio::process::Command` 启动 Node.js 子进程运行 `gateway.mjs`，监控进程存活。
- **rpc_client.rs**：异步读写子进程 stdin/stdout，按 JSONL 协议收发消息。
- **protocol.rs**：用 `serde` 定义 JSONL 消息类型（`ChatRequest`、`ChatChunk`、`Error` 等）。
- **config.rs**：读写 `%APPDATA%/aihelper/brain-config.json`（baseUrl / model / provider，**不含 apiKey**）。
- **credentials.rs**：通过 `keyring` crate 在 Windows Credential Manager 中存取 API key。
- **gateway.mjs**：Node.js 脚本，使用 `@ai-sdk/openai-compatible` 将 Rust 侧的 JSONL `ChatRequest` 转换为云端 LLM 的 SSE 流式请求，逐 token 回传 JSONL `ChatChunk`。

详细架构见 [`architecture-brain.md`](./architecture-brain.md)。

### 4.4 陪伴反应器 (`companion_reactor/`)

陪伴反应器是 AIHelper "主动陪伴"体验的核心——它不是被动等用户提问，而是**根据感知到的场景主动说话**。

- **reactor.rs**：订阅 `WindowFocused` 事件 → 冷却检查（距上次反应 > `min_interval`？）→ 概率闸门（随机数 < `reaction_probability`？）→ 调用 `brain_bridge.chat_stream()` 生成陪伴消息 → emit `CompanionReaction` 给前端。
- **persona.rs**：人格 prompt 模板，定义助手的性格/语气/说话风格。
- **与聊天的关系**：陪伴反应器和用户对话框共用同一个 `BrainBridge` 实例；`BrainBridge` 内部的 prompt 锁保证两者的 LLM 请求串行化，不会并发打到同一个云端 API。

### 4.5 Live2D 模型管理 (`live2d/`)

- **scan_live2d_models**：扫描指定目录下的 Live2D 模型文件夹（每个含 `model3.json` + 资源文件）。
- **model_manifest.rs**：解析模型 manifest（名称、纹理列表、动作组、表情组）。
- 前端 `Live2DStage.tsx` 使用 `pixi-live2d-display` 渲染模型。
- **待实现**：动作/表情联动（根据 companion-reaction 内容触发对应表情）。

### 4.6 记忆子系统 (`memory/`)

- **session.rs**：热窗口管理——最近 N 轮对话原文保留在内存中，拼入每次 LLM 请求的上下文。
- **summary.rs**：滚动摘要——热窗口超出阈值时，将较早的对话压缩成摘要常驻 prompt 头部。
- **store.rs**：SQLite 持久化——对话历史、摘要、事实表存储到 `%APPDATA%/aihelper/conversation.db`。

详细架构见 [`architecture-memory.md`](./architecture-memory.md)。

### 4.7 语音管线骨架 (`voice/`)

- **VoiceState**：枚举 `Idle / Listening / Processing / Speaking`，前端通过 `get_voice_status` 命令查询。
- **VoiceConfig**：音频参数（`sample_rate`、`frame_duration_ms`、`vad_silence_threshold_ms`）。
- **pipeline.rs**：定义 `VadEngine` / `SttEngine` / `TtsEngine` 三个 trait + 对应 Stub 实现（日志告警，不执行真实逻辑）。
- 语音管线的 LLM 部分复用 `BrainBridge`（共享 baseUrl/model/provider），不单独配置语音 LLM。

详细架构见 [`architecture-voice.md`](./architecture-voice.md)。

---

## 五、分阶段实现路线

### 阶段 1：脚手架与基础链路 ✅ 已完成
- 初始化 Tauri 2 + React + TypeScript 项目
- 实现事件总线 `event_bus.rs`
- 实现 brain_bridge 网关（gateway.mjs + JSONL RPC）
- 前端基础对话界面（发消息、收流式回复）

### 阶段 2：屏幕感知 ✅ 已完成
- 实现 `foreground_hook`（Windows SetWinEventHook）
- 实现 `window_tracker` + `screen_capture` + `change_detector`
- 感知事件接入事件总线，前端显示感知状态指示器

### 阶段 3：陪伴转型 ✅ 已完成（2026-07-16 MVP pivot）
- 实现 `companion_reactor`（冷却/概率闸门 + brain_bridge 生成陪伴吐槽）
- 实现 `memory` 子系统（热窗口 + 滚动摘要 + SQLite 持久化）
- 实现 `live2d` 模型管理（目录扫描 + manifest 解析）
- 实现 `voice` 管线骨架（trait + Stub + VoiceState/VoiceConfig）
- 前端：Live2D 舞台、语音指示器、设置面板（brain 配置）

### 阶段 4：语音引擎接入（待实现）
- 接入真实 VAD 引擎（候选：Silero VAD via ONNX）
- 接入真实 STT 引擎（候选：whisper.cpp）
- 接入真实 TTS 引擎（候选：Kokoro / sherpa-onnx）
- 打通端到端：麦克风 → VAD → STT → brain_bridge → TTS → 播放
- 实现打断（barge-in）状态机

### 阶段 5：深度集成与打磨（待实现）
- Live2D 动作/表情联动（根据 companion-reaction 内容触发）
- 记忆检索增强（向量库 + 语义检索）
- 可靠性加固（看门狗、DB 加密、权限确认）
- 完善 gateway.mjs 打包（Node runtime 打进应用）

---

## 六、关键依赖

### Rust 侧

| 依赖 | 用途 |
|------|------|
| `tauri` 2.x | 桌面框架主进程 |
| `tokio` | 异步运行时、broadcast 事件总线 |
| `serde` / `serde_json` | 序列化、JSONL 协议处理 |
| `reqwest` | gateway.mjs 子进程通信（间接，via stdin/stdout） |
| `rusqlite` | SQLite 对话持久化 |
| `keyring` | Windows Credential Manager API key 存储 |
| `dirs-next` | `%APPDATA%` 路径解析 |
| `xcap` | 屏幕截图捕获 |
| `tracing` / `tracing-subscriber` | 结构化日志 |

### Node.js 网关

| 依赖 | 用途 |
|------|------|
| `@ai-sdk/openai-compatible` | OpenAI 兼容 SSE 流式请求 |
| `ai` | AI SDK 核心库 |

### 前端

| 依赖 | 用途 |
|------|------|
| `@tauri-apps/api` | 调用 Rust 命令、监听事件 |
| `react` / `react-dom` | UI 框架 |
| `pixi-live2d-display` | Live2D 模型渲染 |
| `react-markdown` | 渲染助手回复的 Markdown |

---

## 七、相关文档

| 文档 | 内容 |
|---|---|
| [`architecture-brain.md`](./architecture-brain.md) | AI 网关：brain_bridge 架构、gateway.mjs 子进程、OpenAI 兼容 API、密钥管理 |
| [`architecture-voice.md`](./architecture-voice.md) | 语音手臂：VAD/STT/TTS 管线骨架与引擎选型路线图 |
| [`architecture-memory.md`](./architecture-memory.md) | 记忆子系统：热窗口 + 滚动摘要 + SQLite 持久化 |
| [`architecture-reliability.md`](./architecture-reliability.md) | 可靠性：子进程管理、故障兜底、安全加固 |

---

*文档版本：v2.0 · 最后更新：2026-07-16（全面重写：移除 Pi/pi_bridge/code_advisor/translator，重写为 brain_bridge + companion_reactor + live2d + voice + memory + perception 六模块陪伴助手架构）*
