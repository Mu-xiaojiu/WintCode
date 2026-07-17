//! 语音管线阶段 trait 骨架（VAD/STT/TTS）。
//!
//! 对应 `architecture-voice.md` 二、标准管线：
//!   麦克风 → VAD（端点检测）→ STT（语音转文字）→ LLM（经共享 BrainBridge）→ TTS → 播放
//!
//! 本轮只定义 trait 接口 + Stub 占位实现，不接入真实引擎（Silero VAD / whisper.cpp / Kokoro
//! 都是后续工作）。Stub 实现确保管线骨架可以编译运行，同时 log warn 告知"未接入"。

#![allow(dead_code)]

// ───────────────────────── VAD（语音活动检测）─────────────────────────

/// VAD 处理结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadResult {
    /// 当前帧是静音。
    Silence,
    /// 当前帧检测到语音活动。
    Speech,
    /// 检测到静音超过阈值，判定句子结束（可触发 STT + LLM）。
    SpeechEnded,
}

/// VAD 引擎 trait：输入 PCM 帧，输出语音活动判定。
///
/// 候选实现：Silero VAD（ONNX 模型 + `ort` crate）。
pub trait VadEngine: Send {
    /// 处理一帧 PCM 音频（f32，归一化到 [-1.0, 1.0]）。
    fn process_frame(&mut self, pcm: &[f32]) -> VadResult;
}

/// VAD 占位实现——始终返回 `Silence`，不接入真实引擎。
pub struct StubVad;

impl VadEngine for StubVad {
    fn process_frame(&mut self, _pcm: &[f32]) -> VadResult {
        tracing::warn!("voice: StubVad 未接入真实 VAD 引擎，返回 Silence");
        VadResult::Silence
    }
}

// ───────────────────────── STT（语音转文字）─────────────────────────

/// STT 引擎 trait：输入 PCM 音频，输出识别文字。
///
/// 候选实现：whisper.cpp（Vulkan 后端，`whisper-rs` 绑定）。
pub trait SttEngine: Send {
    /// 输入 PCM 音频片段，返回识别文字。
    ///
    /// 流式场景下可能返回部分结果（partial），最终结果由调用方在 SpeechEnded 后拼接。
    fn transcribe(&mut self, pcm: &[f32]) -> Result<String, String>;
}

/// STT 占位实现——始终返回空字符串，不接入真实引擎。
pub struct StubStt;

impl SttEngine for StubStt {
    fn transcribe(&mut self, _pcm: &[f32]) -> Result<String, String> {
        tracing::warn!("voice: StubStt 未接入真实 STT 引擎，返回空字符串");
        Ok(String::new())
    }
}

// ───────────────────────── TTS（文字转语音）─────────────────────────

/// TTS 引擎 trait：输入文字，输出 PCM 音频。
///
/// 候选实现：Kokoro-82M（首选）或 sherpa-onnx（备选）。
pub trait TtsEngine: Send {
    /// 输入文字，返回 PCM 音频（f32，归一化到 [-1.0, 1.0]）。
    fn synthesize(&mut self, text: &str) -> Result<Vec<f32>, String>;
}

/// TTS 占位实现——始终返回空音频，不接入真实引擎。
pub struct StubTts;

impl TtsEngine for StubTts {
    fn synthesize(&mut self, _text: &str) -> Result<Vec<f32>, String> {
        tracing::warn!("voice: StubTts 未接入真实 TTS 引擎，返回空音频");
        Ok(Vec::new())
    }
}

// ───────────────────────── 单元测试 ─────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_vad_returns_silence() {
        let mut vad = StubVad;
        let frame = vec![0.0; 480]; // 假帧
        assert_eq!(vad.process_frame(&frame), VadResult::Silence);
    }

    #[test]
    fn stub_stt_returns_empty() {
        let mut stt = StubStt;
        let pcm = vec![0.0; 16000]; // 假 1 秒音频
        let result = stt.transcribe(&pcm).expect("StubStt 应返回 Ok");
        assert!(result.is_empty());
    }

    #[test]
    fn stub_tts_returns_empty() {
        let mut tts = StubTts;
        let result = tts.synthesize("你好").expect("StubTts 应返回 Ok");
        assert!(result.is_empty());
    }

    #[test]
    fn vad_result_variants() {
        // 确保 VadResult 的三个变体都能构造和比较。
        assert_ne!(VadResult::Silence, VadResult::Speech);
        assert_ne!(VadResult::Speech, VadResult::SpeechEnded);
        assert_ne!(VadResult::Silence, VadResult::SpeechEnded);
    }
}
