// Rust↔前端手工对齐的类型（Phase 1 不上 ts-rs）。
//
// 与 `src-tauri/src/commands.rs` 对齐：
//   - `ChatStreamEvent`：serde tag = `kind`，camelCase → {"kind":"delta","text":"..."} / ...
//   - `Scene` / `PerceptionUpdate`：Rust 端是权威定义；改这里时务必同步改 Rust。

export type ChatStreamEvent =
  | { kind: "delta"; text: string }
  | { kind: "done" }
  | { kind: "error"; message: string };

// 场景判别（对齐 `event_bus.rs` 的 `Scene` 枚举，serde rename_all = "snake_case"）。
// Rust serde snake_case → 编码 "coding" / "browsing" / ... / "file_explorer" / "unknown"。
export type Scene =
  | "coding"
  | "browsing"
  | "reading"
  | "terminal"
  | "file_explorer"
  | "communication"
  | "unknown";

// 感知更新载荷（对齐 `commands.rs` 的 `PerceptionUpdatePayload`，serde rename_all = "camelCase"）。
// 经 Tauri 事件 `perception-update` 推送；**UI 安全**——无 title、无 exe_path。
export interface PerceptionUpdate {
  processName: string;
  scene: Scene;
  blocked: boolean;
}

// 屏幕捕获载荷（对齐 `commands.rs` 的 `ScreenCapturedPayload`，serde rename_all = "camelCase"）。
// 经 Tauri 事件 `screen-captured` 推送；**UI 安全，无 image**——image 只留在 Rust 侧 bus。
export interface ScreenCaptured {
  processName: string;
  scene: Scene;
  capturedAt: number;
}

// 大脑网关 Provider（当前 gateway.mjs 只实现 openai-compatible）。
export type BrainProvider = "openai-compatible";

// 大脑网关设置（对齐 `commands.rs` 的 `BrainSettingsPayload`，serde rename_all = "camelCase"）。
// `get_brain_settings` 命令的返回值——**不含 apiKey 明文**，`hasApiKey` 只是布尔状态。
export interface BrainSettings {
  baseUrl: string;
  model: string;
  provider: string;
  hasApiKey: boolean;
}

// 对话历史轮次（对齐 `memory::store::Turn`，serde rename_all = "camelCase"）。
// `get_conversation_history` 命令的返回值。
export interface HistoryTurn {
  turnIndex: number;
  role: "user" | "assistant";
  text: string;
}

// Companion 反应载荷（对齐 `companion_reactor::CompanionReactionPayload`，
// serde rename_all = "camelCase"）。
// 经 Tauri 事件 `companion-reaction` 推送——companion 自动冒出的吐槽/评论。
export interface CompanionReaction {
  text: string;
  scene: Scene;
  timestamp: number;
}

// Live2D 模型信息（对齐 `live2d::Live2DModel`，serde rename_all = "camelCase"）。
// `scan_live2d_models` 命令的返回值——经过校验的有效模型。
export interface Live2DModel {
  name: string;
  model3Path: string;
  moc3Path: string;
  textures: string[];
  hasPhysics: boolean;
  hasPose: boolean;
  motionCount: number;
  expressionCount: number;
}

// 语音状态（对齐 `voice::VoiceState`，serde rename_all = "snake_case"）。
export type VoiceState = "idle" | "listening" | "processing" | "speaking";

// 语音管线音频参数（对齐 `voice::VoiceConfig`，serde rename_all = "camelCase"）。
// **不含 LLM 配置**——语音场景的 LLM 调用走共享的 BrainBridge。
export interface VoiceConfig {
  sampleRate: number;
  frameDurationMs: number;
  vadSilenceThresholdMs: number;
}
