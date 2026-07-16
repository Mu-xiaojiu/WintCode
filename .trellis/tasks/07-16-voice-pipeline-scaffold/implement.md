# Voice Pipeline Scaffold 实施记录

## 阶段1：PRD + Design ✅

- 填充 PRD（VAD/STT/TTS 骨架 + 开放问题定案：语音快脑复用 BrainBridge）
- 编写 design.md（trait 设计 / Stub 实现 / VoiceState / VoiceConfig / EventBus 扩展 / 测试策略）

## 阶段2：pipeline.rs — VAD/STT/TTS trait 骨架 ✅

创建 `src-tauri/src/voice/pipeline.rs`：
- `VadResult` 枚举：Silence / Speech / SpeechEnded
- `VadEngine` trait：`process_frame(pcm) -> VadResult`
- `SttEngine` trait：`transcribe(pcm) -> Result<String>`
- `TtsEngine` trait：`synthesize(text) -> Result<Vec<f32>>`
- `StubVad`/`StubStt`/`StubTts`：占位实现，log warn + 返回空结果
- 4 个单元测试（stub 行为 + VadResult 变体）

`#![allow(dead_code)]`：骨架阶段 trait/struct 不被构造是预期的。

## 阶段3：EventBus 扩展 ✅

修改 `src-tauri/src/event_bus.rs`：
- `EventType` 枚举新增 5 个变体：VoiceInputPartial / VoiceInputFinal / AssistantSpeaking /
  AssistantSpeechDone / InterruptDetected
- `Event` 枚举新增对应的 5 个变体（携带 Data 结构）
- 新增 5 个 Data 结构（前瞻定义，本轮不构造）
- `event_type()` match 扩展

对应 `architecture-voice.md` 六、事件总线扩展。

## 阶段4：mod.rs — VoiceConfig + VoiceState + 命令 ✅

创建 `src-tauri/src/voice/mod.rs`：
- `VoiceState` 枚举：Idle(默认) / Listening / Processing / Speaking（snake_case 序列化）
- `VoiceConfig`：sample_rate(16000) / frame_duration_ms(30) / vad_silence_threshold_ms(600)
  **不含 LLM 配置**——语音调用走共享 BrainBridge
- `get_voice_status` 命令：返回 Idle（管线未接入）
- `get_voice_config` 命令：返回默认 VoiceConfig
- 4 个单元测试

**开放问题定案**：语音快脑**复用同一个 BrainBridge 实例**（共享 baseUrl/model/provider），
VoiceConfig 只管音频参数。未来如需"语音用更小模型"，在 BrainBridge 上扩展 profile，不在 voice 模块另起配置。

## 阶段5：接线 lib.rs ✅

- `mod voice;`
- 注册 `get_voice_status` + `get_voice_config` 命令

## 阶段6：前端 ✅

修改 `src/types.ts`：
- 新增 `VoiceState` 类型（"idle" | "listening" | "processing" | "speaking"）
- 新增 `VoiceConfig` 接口

创建 `src/components/VoiceIndicator.tsx`：
- 启动时调用 `get_voice_status` + `get_voice_config`
- 显示语音状态（图标 + 文字 + 音频参数）
- 本轮始终 `idle`（管线未接入），UI 结构已就位

修改 `src/App.tsx`：
- 在 Live2DStage 和 chat-log 之间放置 VoiceIndicator

修改 `src/App.css`：
- `.voice-indicator` 样式 + 按状态变色 + 暗色模式

## 阶段7：编译 + 测试 ✅

```
cargo build  → 0 errors, 5 warnings（全是既有的，无 voice 相关）
cargo test --lib → 98 passed (新增8), 0 failed, 12 ignored
npx tsc --noEmit → 0 errors
```
