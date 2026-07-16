# 语音管线脚手架（VAD/STT/TTS 骨架 + 语音快脑配置定案）

## 背景

`architecture-voice.md` 定义了完整的语音连麦管线设计（VAD → STT → LLM → TTS → 播放），
但明确标注"当前 MVP 未包含语音能力"。本轮只搭骨架——定义接口和类型，不接入真实 VAD/STT/TTS 引擎。

父任务 PRD 要求："本轮只搭骨架+确认'语音快脑是否与聊天大脑共享同一份 BrainConfig'这个
开放问题的接口形态"。

## Goal

1. 定义语音管线的阶段接口（VAD/STT/TTS trait 骨架），供后续按需替换实现。
2. 扩展 EventBus，加入语音相关事件类型（`VoiceInputPartial`/`VoiceInputFinal`/`AssistantSpeaking`等）。
3. 定案"语音快脑复用聊天 BrainConfig"的接口形态：语音管线复用同一个 `BrainBridge` 实例，
   不引入独立的语音模型配置——`VoiceConfig` 只管音频参数（采样率/帧长/VAD 阈值等），
   LLM 调用直接走共享的 `BrainBridge`。
4. 前端语音状态指示器（占位 UI）。

## Requirements

### 功能要求

- **管线阶段 trait**：定义 `VadEngine`/`SttEngine`/`TtsEngine` trait 接口，
  每个阶段有明确的输入输出类型。本轮提供 `StubVad`/`StubStt`/`StubTts` 占位实现
  （不接入真实引擎，log "not implemented" 后返回空结果）。
- **VoiceState 状态机**：`Idle` / `Listening` / `Processing` / `Speaking` 四态，
  供前端展示当前语音状态。
- **EventBus 扩展**：新增 `VoiceInputPartial`/`VoiceInputFinal`/`AssistantSpeaking`/
  `AssistantSpeechDone`/`InterruptDetected` 事件类型（前瞻定义，本轮不构造，
  只确保枚举编译通过、前端类型对齐）。
- **VoiceConfig**：音频参数（`sample_rate`/`frame_duration_ms`/`vad_silence_threshold_ms`），
  **不含 LLM 配置**——LLM 调用走共享的 `BrainBridge`。
- **Tauri 命令**：
  - `get_voice_status()` → 返回当前 `VoiceState`
  - `get_voice_config()` → 返回 `VoiceConfig`（供前端展示音频参数）
- **前端 VoiceIndicator 组件**：显示语音状态（空闲/监听中/处理中/播放中），
  本轮状态始终 `Idle`（管线未接入，纯 UI 占位）。

### 开放问题定案：语音快脑复用聊天 BrainConfig

**结论**：语音管线**复用同一个 `BrainBridge` 实例**（共享 baseUrl/model/provider/apiKey 配置），
不引入独立的语音 LLM 配置。理由（来自 `architecture-voice.md`）：
- 语音快脑确认走本地部署，与大脑共享同一模型实例
- 不需要单独的"语音模型配置"——同一个 BrainBridge 的 `send_prompt` 就能服务于语音场景
- 如果未来需要"语音用更小/更快的模型"，只需在 `BrainBridge` 上扩展"命名配置槽"（profile），
  不是在 voice 模块里另起一套配置体系

`VoiceConfig` 因此只包含音频管线参数，不包含任何 LLM 相关字段。

### Non-Goals

- 不接入真实 VAD/STT/TTS 引擎（Silero VAD / whisper.cpp / Kokoro 都是后续工作）。
- 不实现 barge-in（打断）状态机（architecture-voice.md 四、是单独的工程项）。
- 不实现音频采集/播放（cpal 音频 IO 是后续工作）。
- 不做语音管线的 async 事件循环（只有 trait 骨架 + stub 实现 + 状态枚举）。

## Acceptance Criteria

- [ ] `voice` 模块创建：VAD/STT/TTS trait + stub 实现 + VoiceState 枚举
- [ ] EventBus 扩展：新增语音事件类型（枚举编译通过）
- [ ] VoiceConfig 定义（音频参数，不含 LLM 配置）
- [ ] `get_voice_status` / `get_voice_config` 命令注册
- [ ] 前端 VoiceIndicator 组件（占位 UI）
- [ ] `cargo test --lib` 全部通过
- [ ] `cargo build` 零错误
- [ ] `npx tsc --noEmit` 零错误
