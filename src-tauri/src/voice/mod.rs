//! 语音管线模块（对应 PRD `07-16-voice-pipeline-scaffold`）。
//!
//! 职责：定义 VAD/STT/TTS 管线阶段接口 + Stub 占位实现 + VoiceState 状态机 +
//! VoiceConfig 音频参数。不接入真实引擎——这是骨架先行。
//!
//! **开放问题定案**：语音快脑**复用聊天用的 `BrainBridge` 实例**（共享 baseUrl/model/provider），
//! `VoiceConfig` 只管音频参数（采样率/帧长/VAD 阈值），不引入独立的语音 LLM 配置。
//! 语音场景的 LLM 调用直接走共享的 `BrainBridge::send_prompt`。

pub mod pipeline;

use serde::Serialize;

/// 语音管线状态（供前端展示当前语音状态）。
///
/// serde snake_case 对齐前端 `src/types.ts` 的 `VoiceState`。
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)] // 骨架阶段：Listening/Processing/Speaking 供后续管线接入时使用
pub enum VoiceState {
    /// 语音功能未激活（本轮默认状态，管线未接入）。
    #[default]
    Idle,
    /// 正在监听用户说话（VAD 运行中）。
    Listening,
    /// 正在处理（STT → LLM 生成中）。
    Processing,
    /// 正在播放 TTS 音频。
    Speaking,
}

/// 语音管线音频参数（**不含 LLM 配置**——LLM 调用走共享的 `BrainBridge`）。
///
/// serde camelCase 对齐前端 `src/types.ts` 的 `VoiceConfig`。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceConfig {
    /// 音频采样率（Hz）。16kHz 是 whisper.cpp / Silero VAD 的标准输入。
    pub sample_rate: u32,
    /// VAD 帧长（毫秒）。Silero VAD 推荐 30ms。
    pub frame_duration_ms: u32,
    /// 静音判定阈值（毫秒）。超过此值的连续静音判定句子结束。
    pub vad_silence_threshold_ms: u64,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            sample_rate: 16000,
            frame_duration_ms: 30,
            vad_silence_threshold_ms: 600,
        }
    }
}

/// 获取当前语音状态（本轮始终返回 `Idle`——管线未接入）。
#[tauri::command]
pub fn get_voice_status() -> VoiceState {
    VoiceState::Idle
}

/// 获取语音管线音频参数（供前端展示配置信息）。
#[tauri::command]
pub fn get_voice_config() -> VoiceConfig {
    VoiceConfig::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voice_state_default_is_idle() {
        assert_eq!(VoiceState::default(), VoiceState::Idle);
    }

    #[test]
    fn voice_state_serializes_snake_case() {
        assert_eq!(
            serde_json::to_string(&VoiceState::Idle).unwrap(),
            r#""idle""#
        );
        assert_eq!(
            serde_json::to_string(&VoiceState::Listening).unwrap(),
            r#""listening""#
        );
        assert_eq!(
            serde_json::to_string(&VoiceState::Processing).unwrap(),
            r#""processing""#
        );
        assert_eq!(
            serde_json::to_string(&VoiceState::Speaking).unwrap(),
            r#""speaking""#
        );
    }

    #[test]
    fn voice_config_default_values() {
        let config = VoiceConfig::default();
        assert_eq!(config.sample_rate, 16000);
        assert_eq!(config.frame_duration_ms, 30);
        assert_eq!(config.vad_silence_threshold_ms, 600);
    }

    #[test]
    fn voice_config_serializes_camel_case() {
        let config = VoiceConfig::default();
        let json = serde_json::to_string(&config).unwrap();
        assert!(json.contains("\"sampleRate\""));
        assert!(json.contains("\"frameDurationMs\""));
        assert!(json.contains("\"vadSilenceThresholdMs\""));
    }
}
