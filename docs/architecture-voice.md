# AIHelper 架构 · Voice

> 当前只完成接口骨架。没有麦克风采集、VAD、STT、TTS 或音频播放；`get_voice_status` 恒返回 Idle。

## 1. 当前代码

```text
voice/
├── mod.rs       VoiceState、VoiceConfig、Tauri Commands
└── pipeline.rs  VadEngine、SttEngine、TtsEngine 与 Stub
```

### VoiceState

```rust
pub enum VoiceState {
    Idle,
    Listening,
    Processing,
    Speaking,
}
```

### VoiceConfig

默认参数：

- Sample Rate：16000 Hz
- Frame Duration：30 ms
- VAD Silence Threshold：600 ms

这些值目前只作为配置结构存在，没有驱动真实音频管线。

## 2. 实际 Trait

```rust
pub enum VadResult {
    Silence,
    Speech,
    SpeechEnded,
}

pub trait VadEngine: Send {
    fn process_frame(&mut self, pcm: &[f32]) -> VadResult;
}

pub trait SttEngine: Send {
    fn transcribe(&mut self, pcm: &[f32]) -> Result<String, String>;
}

pub trait TtsEngine: Send {
    fn synthesize(&mut self, text: &str) -> Result<Vec<f32>, String>;
}
```

Stub 行为：

- `StubVad` 永远返回 Silence。
- `StubStt` 返回空字符串。
- `StubTts` 返回空 PCM。

Voice Pipeline 目前标记 `allow(dead_code)`，因为它是有意保留但尚未装配的接口地基。

## 3. EventBus 预留

已定义但没有生产者/消费者：

- `VoiceInputPartial`
- `VoiceInputFinal`
- `AssistantSpeaking`
- `AssistantSpeechDone`
- `InterruptDetected`

## 4. 目标管线

```text
Microphone
→ Audio frames
→ VAD / Endpointing
→ STT
→ ConversationSession + BrainBridge
→ Streaming response
→ TTS
→ Playback
```

文字和语音应写入同一个 `ConversationSession`，不能形成两套记忆。

## 5. 为什么不立即实现

Voice 依赖尚未完成的基础能力：

- Brain Prompt Cancel。
- 用户请求优先于 Companion。
- Sidecar 自包含发布。
- 结构化超时和错误。

如果先接音频引擎，用户一打断就会遇到无法取消的网关请求，最终得到一条“能说话但不能自然接话”的流水线。

## 6. 后续阶段

1. 音频 I/O 和设备枚举。
2. 真实 VAD 与端点检测。
3. STT Spike，优先验证目标 Windows 硬件。
4. 将 Final Transcript 写入现有聊天链路。
5. TTS 与播放。
6. Barge-in：停止播放、Cancel LLM、恢复 Listening。
7. 设备热插拔、错误恢复和延迟测量。

具体引擎选择必须通过控制变量 Spike 决定，不在架构文档里凭榜单拍脑袋。

*最后更新：2026-07-17*
