# AIHelper 架构设计文档 · 语音手臂

> 配套子文档，覆盖语音交互管线的骨架设计与未来引擎接入路线图。**语音管线骨架已实现**——trait 定义 + Stub 实现 + VoiceState/VoiceConfig + 事件类型。真实引擎接入为下一阶段工作。

---

## 一、体验目标

用户要的是"接话感"——不是"能语音对话"，而是延迟低到感觉不出等待。这需要一整条流式管线：

```
麦克风输入
  → VAD / 端点检测（判断"这句话说完了没"）
  → 流式 STT（边说边转文字）
  → LLM 生成（复用 brain_bridge 网关，连接云端 LLM）
  → 流式 TTS（边生成文字边合成语音）
  → 播放
```

> **架构决策（2026-07-16）**：语音管线的 LLM 部分复用 `BrainBridge`（共享 baseUrl/model/provider），不单独配置语音 LLM。这意味着语音对话和文字对话走同一个云端 LLM——切换供应商/模型时全局生效，无需单独维护语音模型配置。

---

## 二、已实现的骨架

### 2.1 代码结构

```
voice/
├── mod.rs          # VoiceState/VoiceConfig + Tauri 命令
└── pipeline.rs     # VadEngine/SttEngine/TtsEngine trait + Stub 实现
```

### 2.2 VoiceState 枚举

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum VoiceState {
    Idle,        // 空闲，未在语音对话中
    Listening,   // 正在监听用户说话（VAD 检测到语音活动）
    Processing,  // 正在处理（STT → LLM 推理中）
    Speaking,    // 正在播放 TTS（助手说话中）
}
```

当前 MVP 阶段 `VoiceState` 恒为 `Idle`——管线尚未激活，仅提供状态查询能力供前端展示。

### 2.3 VoiceConfig

```rust
pub struct VoiceConfig {
    pub sample_rate: u32,              // 采样率，默认 16000
    pub frame_duration_ms: u32,        // 音频帧时长，默认 30ms
    pub vad_silence_threshold_ms: u32, // VAD 静音判定阈值，默认 600ms
}
```

这些是音频处理参数，与 LLM 配置（baseUrl/model/provider，由 brain_bridge 管理）物理分开。

### 2.4 Tauri 命令

| 命令 | 返回 | 说明 |
|---|---|---|
| `get_voice_status` | `VoiceState` | 当前语音状态（恒为 Idle） |
| `get_voice_config` | `VoiceConfig` | 当前音频配置 |

### 2.5 引擎 Trait 定义

`pipeline.rs` 定义了三个引擎 trait，为未来接入真实引擎预留接口：

```rust
// VAD 引擎：检测语音活动 + 端点
pub trait VadEngine: Send + Sync {
    fn process(&self, frame: &[f32]) -> VadResult;
}

pub enum VadResult {
    Speech,
    Silence,
    EndpointDetected, // 句子结束
}

// STT 引擎：语音转文字
pub trait SttEngine: Send + Sync {
    async fn transcribe(&self, audio: &[f32]) -> Result<String, VoiceError>;
}

// TTS 引擎：文字转语音
pub trait TtsEngine: Send + Sync {
    async fn synthesize(&self, text: &str) -> Result<Vec<f32>, VoiceError>;
}
```

每个 trait 都有对应的 Stub 实现（`StubVad` / `StubStt` / `StubTts`），调用时通过 `tracing::warn!` 记录日志告警（"引擎未接入"），不执行真实逻辑。

### 2.6 事件类型

`event_bus.rs` 中已定义 5 个语音事件类型（当前尚无代码发射，为管线接入预留）：

| 事件 | 用途 |
|---|---|
| `VoiceInputPartial` | 流式 STT 中间结果（用户还在说话，已转出部分文字） |
| `VoiceInputFinal` | 一句话识别完成（VAD 检测到端点，最终文字） |
| `AssistantSpeaking` | TTS 开始播放（前端可显示"正在说话"动画 + 切换 Live2D 表情） |
| `AssistantSpeechDone` | TTS 播放结束 |
| `InterruptDetected` | 用户打断（barge-in：助手说话时检测到新的语音活动） |

---

## 三、引擎选型路线图

骨架已就绪，下一步是替换 Stub 为真实引擎实现。候选选型：

### 3.1 VAD（端点检测）

| 候选 | 说明 | 部署 |
|---|---|---|
| **Silero VAD**（首选） | 事实标准，各框架内置支持；通过 ONNX 模型 + `ort` crate（ONNX Runtime Rust 绑定）运行 | 本地 |
| WebRTC VAD | 更轻量但准确度不如 Silero | 本地 |

延迟参考：~85-100ms，静音超过 ~600ms 判定句子结束。

### 3.2 STT（语音转文字）

| 候选 | 说明 | 部署 |
|---|---|---|
| **whisper.cpp**（首选） | Vulkan 后端跨厂商；`whisper-rs` Rust 绑定；编译时启用 Vulkan feature | 本地 |
| faster-whisper | CTranslate2 底层不支持 ROCm，AMD 显卡上静默回退纯 CPU——**不推荐** | 本地 |
| 云端 STT API | OpenAI Whisper API / Azure Speech 等——延迟高但零部署成本 | 云端 |

延迟参考：small/medium 模型量级数百毫秒内。

### 3.3 TTS（文字转语音）

| 候选 | 说明 | 部署 |
|---|---|---|
| **Kokoro-82M**（首选） | 纯 CPU 就有不错的实时倍率；但 Rust 集成成熟度待验证 | 本地 |
| **sherpa-onnx**（备选1） | ONNX Runtime 生态，Rust 绑定更成熟，支持多 TTS 引擎含 Kokoro 模型 | 本地 |
| **Piper**（备选2） | 更轻量、更早成熟，`piper-rs` Rust 绑定存在 | 本地 |

延迟参考：Kokoro 首包 ~97ms。

> **Kokoro Rust 集成风险**：Kokoro 主要在 Python/ONNX 生态，Rust 原生绑定成熟度待验证。如果失败，降级路径：sherpa-onnx → Piper → 退化为 Python 子进程调用。

### 3.4 音频 I/O

| 候选 | 用途 |
|---|---|
| `cpal` | 跨平台音频输入/输出（Rust crate） |

---

## 四、端到端延迟预算

| 环节 | 组件 | 部署 | 参考量级 |
|---|---|---|---|
| VAD | Silero VAD | 本地 | ~85-100ms |
| STT | whisper.cpp | 本地 | 数百毫秒（视模型大小） |
| LLM 首 token | brain_bridge → 云端 LLM | **云端** | 取决于供应商（~200-800ms） |
| TTS 首包 | Kokoro | 本地 | ~97ms |
| **端到端目标** | | 混合 | **参考 ~500-1000ms**（说完到开始出声） |

> ⚠️ **LLM 延迟是最大变量**：语音管线的 LLM 走云端（brain_bridge → gateway.mjs → 云端供应商），首 token 延迟取决于供应商（OpenAI ~200-500ms，DeepSeek ~300-800ms）。如果延迟不可接受，未来可考虑本地 LLM 方案（但会重新引入本地部署复杂度）。这是"语音走云端 LLM"架构决策的已知 tradeoff。

---

## 五、打断（barge-in）设计

用户中途打断助手说话，是"像人聊天"体验的关键。需要自研状态机：

```
检测到新语音活动（VAD 触发）
  → 立刻停止音频播放 + 丢弃尚未播放的 TTS buffer
  → 取消正在进行的 LLM 流式请求（drop ChatStream，brain_bridge 的 prompt_lock 释放）
  → 重新进入 Listening 状态，处理新的用户输入
```

延迟目标：打断响应 <200ms 才算自然。

**brain_bridge 的取消语义**：由于 LLM 走云端，"取消正在进行的请求"意味着 drop Rust 侧的 `ChatStream`（停止消费 gateway.mjs 的 JSONL chunk）+ 可选地发一个 cancel 信号给 gateway.mjs（让后者断开与云端的 SSE 连接）。云端是否继续生成/计费取决于供应商，但前端不再展示后续内容。

---

## 六、并发与优先级

由于 LLM 走 brain_bridge（单一网关 + prompt_lock 串行化），语音和文字对话的并发问题简化为：

- **语音请求 vs 文字请求**：brain_bridge 的 `prompt_lock` 保证同一时刻只有一个 LLM 请求在飞。如果用户正在文字对话（brain_bridge 正在 stream），此时开口说话——语音请求需要等当前请求完成（或取消当前请求）。
- **语音请求 vs 陪伴反应**：同理，companion_reactor 的 brain_bridge 调用和语音请求共享 prompt_lock。
- **建议优先级**：语音（用户正在说话，最高）> 文字对话（用户主动发起）> 陪伴反应（系统主动，最低，可取消）。

> 与此前本地 MoE 模型方案的对比：此前大脑和语音快脑共享同一块 GPU 显存，存在"本地推理资源抢占"问题；现在 LLM 走云端，不存在 GPU 资源争抢——但引入了"云端请求排队"问题（prompt_lock 串行化）。云端请求的取消比本地推理的抢占简单——drop stream 即可。

---

## 七、Rust 生态依赖（预估）

| 用途 | 候选 crate | 状态 |
|---|---|---|
| 音频输入/输出 | `cpal` | 待引入 |
| VAD | Silero VAD ONNX + `ort` | 待引入 |
| STT | `whisper-rs`（启用 Vulkan feature） | 待引入 |
| LLM | 复用 `brain_bridge`（已有） | **已就绪** |
| TTS | Kokoro via `ort` / `sherpa-onnx` / `piper-rs` | 待引入 |

---

## 八、开放问题

- **云端 LLM 延迟是否可接受**：语音走云端 LLM，首 token 延迟取决于供应商——需要实测验证"接话感"目标是否可行，如果不行需要重新评估本地 LLM 方案。
- **STT/TTS 引擎 Rust 集成验证**：whisper-rs 的 Vulkan 后端、Kokoro 的 Rust 绑定成熟度都需要单独技术验证。
- **AMD 7900XTX 上的 STT/TTS 延迟实测**：现有数据多来自 Nvidia/Apple 评测，AMD/Vulkan 后端的实测数据缺失。
- **打断状态机实现**：需要设计 VoiceState 的状态转换图 + 超时/异常路径。
- **音频设备热插拔**：用户中途切换麦克风/扬声器时需要平滑处理。

---

*文档版本：v2.0 · 最后更新：2026-07-16（全量重写：移除本地 MoE 模型共享/显存调度/本地推理抢占等已废弃章节；改为反映已实现的语音管线骨架——trait + Stub + VoiceState/VoiceConfig + 事件类型；LLM 部分改为复用 brain_bridge 云端网关；引擎选型保留但标注为"路线图"）*
