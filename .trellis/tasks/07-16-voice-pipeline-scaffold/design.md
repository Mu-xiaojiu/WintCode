# Voice Pipeline Scaffold 技术设计

## 一、模块结构

```
src-tauri/src/voice/
  mod.rs        — 模块门面 + VoiceConfig + VoiceState + Tauri 命令
  pipeline.rs   — VadEngine/SttEngine/TtsEngine trait + Stub 实现
  events.rs     — EventBus 语音事件扩展（VoiceEventData 系列）
```

## 二、管线阶段 Trait

```rust
/// VAD（语音活动检测）：判断"有人说话"和"说完了"。
pub trait VadEngine: Send {
    /// 输入一帧 PCM 音频，返回是否检测到语音活动。
    fn process_frame(&mut self, pcm: &[f32]) -> VadResult;
}

pub enum VadResult {
    Silence,
    Speech,
    /// 检测到静音超过阈值，判定句子结束。
    SpeechEnded,
}

/// STT（语音转文字）：流式或批量把音频转成文字。
pub trait SttEngine: Send {
    /// 输入 PCM 音频片段，返回识别文字。
    /// 流式场景下可能返回部分结果（partial），最终结果由调用方拼接。
    fn transcribe(&mut self, pcm: &[f32]) -> Result<String, String>;
}

/// TTS（文字转语音）：把文字合成音频。
pub trait TtsEngine: Send {
    /// 输入文字，返回 PCM 音频。
    fn synthesize(&mut self, text: &str) -> Result<Vec<f32>, String>;
}
```

## 三、Stub 实现

每个 trait 提供 `StubXxx` 结构体，实现 trait 方法时 log warn + 返回空结果：
- `StubVad::process_frame` → `VadResult::Silence`
- `StubStt::transcribe` → `Ok(String::new())`
- `StubTts::synthesize` → `Ok(Vec::new())`

这确保管线骨架可以编译运行（不会因为缺引擎而 panic），同时明确告诉用户"未接入"。

## 四、VoiceState 状态机

```rust
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VoiceState {
    Idle,       // 语音功能未激活
    Listening,  // 正在监听用户说话（VAD 运行中）
    Processing, // 正在处理（STT → LLM 生成中）
    Speaking,   // 正在播放 TTS 音频
}
```

本轮 `get_voice_status` 始终返回 `Idle`（管线未接入）。

## 五、VoiceConfig

```rust
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceConfig {
    pub sample_rate: u32,          // 音频采样率（Hz），默认 16000
    pub frame_duration_ms: u32,    // VAD 帧长（毫秒），默认 30
    pub vad_silence_threshold_ms: u64, // 静音判定阈值（毫秒），默认 600
}
```

**不含 LLM 配置**——语音场景的 LLM 调用走共享的 `BrainBridge`（见 PRD 开放问题定案）。

## 六、EventBus 扩展

在 `event_bus.rs` 的 `Event` 枚举中新增变体：

```rust
VoiceInputPartial(VoiceInputPartialData),   // 流式识别中间结果
VoiceInputFinal(VoiceInputFinalData),       // 一句话识别完成
AssistantSpeaking(AssistantSpeakingData),   // TTS 开始播放
AssistantSpeechDone(AssistantSpeechDoneData), // TTS 播放结束
InterruptDetected(InterruptDetectedData),   // 用户打断
```

本轮只定义枚举变体 + 数据结构，不构造（无代码会 publish 这些事件）。
保持 `#[allow(dead_code)]` 标注。

## 七、前端

### types.ts

```typescript
type VoiceState = "idle" | "listening" | "processing" | "speaking";

interface VoiceConfig {
  sampleRate: number;
  frameDurationMs: number;
  vadSilenceThresholdMs: number;
}
```

### VoiceIndicator.tsx

- 启动时调用 `get_voice_status`（返回 `idle`）
- 显示当前语音状态（图标 + 文字）
- 本轮始终 `idle`（管线未接入），但 UI 结构已就位

## 八、测试策略

| 测试 | 验证点 |
|------|--------|
| stub_vad_returns_silence | StubVad::process_frame → Silence |
| stub_stt_returns_empty | StubStt::transcribe → Ok("") |
| stub_tts_returns_empty | StubTts::synthesize → Ok([]) |
| voice_state_serializes_snake_case | Idle → "idle", Speaking → "speaking" |
| voice_config_default_values | sample_rate=16000, frame=30ms, silence=600ms |
