import { useState, useEffect } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { VoiceState, VoiceConfig } from "../types";

/// 语音状态指示器组件（骨架占位）。
///
/// 本轮语音管线未接入真实引擎（VAD/STT/TTS），状态始终 `idle`。
/// 组件结构已就位，后续管线接入后只需订阅状态变更事件即可。
function VoiceIndicator() {
  const [state, setState] = useState<VoiceState>("idle");
  const [config, setConfig] = useState<VoiceConfig | null>(null);

  useEffect(() => {
    invoke<VoiceState>("get_voice_status")
      .then(setState)
      .catch((err) => console.error("Failed to get voice status:", err));
    invoke<VoiceConfig>("get_voice_config")
      .then(setConfig)
      .catch((err) => console.error("Failed to get voice config:", err));
  }, []);

  const stateLabel: Record<VoiceState, string> = {
    idle: "语音未激活",
    listening: "正在听…",
    processing: "思考中…",
    speaking: "说话中…",
  };

  const stateIcon: Record<VoiceState, string> = {
    idle: "🎤",
    listening: "👂",
    processing: "🤔",
    speaking: "💬",
  };

  return (
    <div className="voice-indicator" data-state={state}>
      <span className="voice-icon">{stateIcon[state]}</span>
      <span className="voice-state-label">{stateLabel[state]}</span>
      {config && (
        <span className="voice-config-meta">
          {config.sampleRate / 1000}kHz · {config.frameDurationMs}ms
        </span>
      )}
    </div>
  );
}

export default VoiceIndicator;
