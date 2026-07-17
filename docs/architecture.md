# AIHelper 整体架构

> 基线：2026-07-17。本文描述当前代码现实，不把规划中的视觉、Live2D 渲染或语音引擎写成已完成功能。

## 1. 产品定位

AIHelper 是一个 Windows 桌面陪伴助手，当前目标是：

- 用户主动文字聊天。
- 感知活动窗口和画面变化。
- 根据场景低频主动吐槽。
- 跨重启保留对话历史和近期上下文。
- 后续接入视觉理解、Live2D 与语音。

## 2. 技术栈

| 层级 | 技术 |
|---|---|
| 桌面容器 | Tauri 2 |
| 前端 | React 19 + TypeScript + Vite |
| 后端 | Rust + Tokio |
| AI 网关 | Node.js `gateway.mjs` + `ai` + `@ai-sdk/openai-compatible` |
| 进程协议 | stdin/stdout JSONL |
| 数据库 | rusqlite bundled SQLite |
| 密钥 | keyring / Windows Credential Manager |
| 窗口感知 | Win32 SetWinEventHook |
| 截图 | xcap + image |

## 3. 分层架构

```text
React UI
  ├─ invoke / ipc::Channel ──> Tauri command adapter
  └─ Tauri event <─────────── Rust UI bridges
                                  │
Rust application core
  ├─ EventBus
  ├─ BrainBridge
  ├─ ConversationSession
  ├─ Perception
  ├─ CompanionReactor
  ├─ Live2D importer
  └─ Voice scaffold
          │             │                │
          ▼             ▼                ▼
    Node gateway     SQLite         Win32 + xcap
          │
          ▼
 OpenAI-compatible LLM endpoint
```

装配入口是 `src-tauri/src/lib.rs::run()`：

1. 创建 `EventBus`、`BrainBridge`、Pause Flag 和 `ConversationSession`。
2. 将它们注入 `AppState`。
3. 注册 Tauri Commands。
4. 启动 Perception、两个 UI Bridge 和 Companion Reactor。
5. App 退出时关闭 WinEvent Hook 并 kill Brain 子进程。

## 4. 两类通信通道

### 4.1 可靠交付

文字聊天走 Tauri `ipc::Channel<ChatStreamEvent>`：

```text
Delta × N → Done / Error
```

聊天 UI 不依赖 EventBus，因此不会因为慢订阅者丢失 Token。

### 4.2 可丢失广播

Rust 内部 EventBus 使用容量 256 的 `tokio::broadcast`，承载：

- `WindowFocused`
- `ScreenPerceived`
- `ChatMessage` 的 best-effort 广播
- 未来语音事件

活动窗口和旧截图属于时效数据，慢消费者丢掉旧事件是允许的。

## 5. 核心数据流

### 5.1 文字聊天

```text
App.send
→ invoke(send_chat_message, Channel)
→ ConversationSession::build_messages
→ BrainBridge::send_prompt
→ gateway.mjs
→ OpenAI-compatible streaming endpoint
→ RpcEvent::Delta/End/Error
→ ipc::Channel
→ React 增量显示
→ ConversationSession::add_turn
→ SQLite + 热窗口 + 可选摘要
```

### 5.2 窗口感知

```text
SetWinEventHook
→ hwnd mpsc
→ window_tracker
→ trigger 去重
→ 敏感窗口过滤
→ WindowFocused
→ xcap 截图
→ aHash 变化检测
→ ScreenPerceived
```

UI Bridge 只把安全字段发给前端。截图 Base64 留在 Rust 内存中。

### 5.3 Companion

```text
WindowFocused / ScreenPerceived
→ 冷却检查
→ 概率闸门
→ persona prompt
→ BrainBridge::send_prompt
→ 持久化 assistant-only message
→ Tauri companion-reaction
→ React 聊天列表
```

Companion 目前只使用 `scene + process_name`，没有消费截图像素。

## 6. 模块职责

### `commands.rs`

Tauri IPC 边界：聊天、历史、Brain 设置、Pause 命令和 UI Event Bridge。

### `event_bus.rs`

Rust 内部广播总线和跨模块事件类型。它不是聊天流的可靠队列。

### `brain_bridge/`

唯一 LLM 出口：JSONL 协议、Node 子进程、配置、凭据、退避和 Prompt 串行化。

详见 `architecture-brain.md`。

### `perception/`

- `foreground_hook.rs`：Win32 前台窗口事件。
- `window_tracker.rs`：进程、标题、路径和场景分类。
- `trigger.rs`：窗口变化判定。
- `screen_capture.rs`：xcap 截图和 PNG Base64。
- `change_detector.rs`：8×8 aHash 变化检测。
- `mod.rs`：隐私过滤和事件发布。

### `memory/`

SQLite 原始历史、最近 10 轮热窗口和滚动摘要。事实表仍是骨架。

详见 `architecture-memory.md`。

### `companion_reactor/`

订阅感知事件，执行冷却/概率闸门，构建 persona prompt，调用 Brain 并持久化主动消息。

### `live2d/`

只实现 `model3.json` 扫描、解析和资源引用校验。前端当前是 SVG 占位，没有 PIXI/Cubism Canvas。

### `voice/`

只实现 `VoiceState`、`VoiceConfig`、VAD/STT/TTS Trait 和 Stub。状态恒为 Idle。

详见 `architecture-voice.md`。

## 7. 当前完成度

| 能力 | 状态 |
|---|---|
| 流式文字聊天 | 已接通 |
| Brain 设置与 Keyring | 已接通 |
| 窗口感知与截图变化检测 | 已接通 |
| SQLite 历史、热窗口、摘要 | 已接通 |
| Companion 主动反应 | 已接通 |
| 事实记忆召回 | 未接通 |
| 截图视觉理解 | 未接通 |
| Live2D 实际渲染 | 未接通 |
| VAD/STT/TTS | 未接通 |
| 自包含安装包 | 未接通，P0 阻塞 |
| CI 与前端测试 | 未接通 |

## 8. 下一步

立即开始 `07-17-release-baseline`：

1. 把 Node 网关构建为目标平台 sidecar。
2. 配置 Tauri external binary。
3. 在无 Node.js 的干净 Windows 环境完成流式聊天。
4. 建立 CI Build/Test/Clippy/Bundle 基线。

完整顺序见 `roadmap.md`。

*最后更新：2026-07-17*
