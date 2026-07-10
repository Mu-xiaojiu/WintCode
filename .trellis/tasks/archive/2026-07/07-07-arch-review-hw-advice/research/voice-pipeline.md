# Research: 本地优先实时语音对话管线（2026年中）

- **Query**: 要做到"用户说完立刻接话"的实时语音连麦，本地优先的技术管线应该怎么搭？
- **Scope**: external (web search)
- **Date**: 2026-07-07

## 关键结论（评审者必读）

- 端到端目标：本地方案在消费级硬件上把"说完到开始出声"做到 **~400-600ms** 是现实可达的量级（对标 RealtimeVoiceChat / WhisperX+Silero 等开源参考实现），但云端专用语音管线（Cartesia Sonic、ElevenLabs Flash、Qwen3-TTS 等）能做到 TTS 首包 <100-150ms、整体更压缩——本地方案在"极限体验"上天然有差距，需要提前建立"本地流畅"≠"云端旗舰语音产品丝滑感"的心理预期。
- **关键风险（本次二次调研新发现)**：faster-whisper 底层 CTranslate2 **官方并不支持 ROCm**，在 7900XTX 上按官方文档直接部署会**静默回退到纯 CPU 推理**（不报错，只是变慢），是最容易踩的坑；要吃满 GPU 只能用社区 ROCm 补丁版 CTranslate2。
- 相对地，**whisper.cpp 的 Vulkan 后端跨厂商、在 AMD/Windows 上开箱可用、无需 ROCm 环境**，对这套单显卡台式机是更省心的默认选择；建议 whisper.cpp(Vulkan) 定为一档方案，faster-whisper(ROCm 补丁版) 作为需要更高精度/批处理吞吐时的二档选项。
- TTS 侧不必纠结 AMD GPU 兼容性：**Kokoro-82M 纯 CPU 就能跑出不错的实时倍率**，把显存留给大模型本体更划算；后续如需更高自然度/声音克隆，可再评估 Chatterbox（0.5B，MIT）或 Orpheus（Apache，支持流式+情感），两者对算力要求更高，建议作为"进阶选项"而非 MVP 首选。
- 编排框架维持原结论：Pipecat（v1.0，2026年4月，Apache 协议）"本地优先"的组件划分（VAD/STT/TTS 均可全离线）适合参考；LiveKit Agents 默认假设有 WebRTC 媒体服务器基建，对单机单用户桌面助手是"杀鸡用牛刀"，不建议引入。
- "打断"（barge-in）延迟目标 <200ms 是行业共识，但没有找到成熟的、可直接抄的 Rust 原生打断状态机实现——检测新语音活动 → 停播放/丢弃未播 TTS buffer → 取消 LLM 生成 → 重新监听，这一整套需要自研，是当前文档完全空白且没有捷径可抄的部分。

## Findings

### 标准管线与延迟分解
麦克风输入 → **VAD/端点检测** → 流式 **STT** → 流式 **LLM** 生成 → 流式 **TTS** → 播放。2026 年生产级参考的延迟预算（各环节量级，非本机实测）：
- VAD（Silero VAD）：约 85-100ms；"打断"（barge-in）响应要控制在 200ms 内才自然。端点判定常见做法：静音超过 ~600ms 判定一句话说完，而不是用固定计时器。
- 流式 STT（faster-whisper，small/medium/turbo 模型）：消费级 GPU 上单块可到 15-22ms/chunk（Whisper Large-v3 Turbo 用 4 层解码器替代 32 层，显著提速）；纯 CPU 上量级是 300-600ms/3秒音频，对实时性影响更大。
- LLM 首 token（TTFT）：7-8B 级别模型典型 120-300ms。
- 流式 TTS：**Kokoro-82M** 首包延迟约 **97ms**，HuggingFace TTS Arena 排名第一的开源本地 TTS，速度显著快于同类。
- 端到端参考值：多个本地方案（如开源项目 RealtimeVoiceChat，用 RealtimeSTT + RealtimeTTS + Ollama 跑 24B 模型）做到约 **500ms** 端到端响应；另一个 WhisperX+Silero-VAD 组合报告 380-520ms。
- 来源：[2025 Voice AI Guide Part-3](https://medium.com/@programmerraja/2025-voice-ai-guide-how-to-make-your-own-real-time-voice-agent-part-3-7ca328aaea72)、[Whisper.cpp vs faster-whisper 2026 对比](https://www.promptquorum.com/power-local-llm/local-whisper-stt-comparison-2026)、[RealtimeVoiceChat (Hacker News)](https://news.ycombinator.com/item?id=43899029)

### 本地可用的组件选型
- **VAD**：Silero VAD 是事实标准，各框架（含 Pipecat）内置支持。
- **STT**：faster-whisper（内置 Silero VAD 联动，`vad_filter=True`）是目前最实用的本地流式方案；whisper.cpp 也已内置原生 VAD，两者差距在缩小。
- **TTS**：**Kokoro-82M**（速度最快，质量口碑好）或 **Piper**（更轻量、更早成熟）是本地离线场景的首选。
- **编排框架**：**Pipecat**（Daily 出品，2026年4月发布 v1.0，Apache 协议）明确提供 `local` / `mlx-whisper` / `whisper` / `piper` / `kokoro` / `silero` / `rnnoise` 等 extras，**可以完全离线运行、不依赖云 API**，且是"零基础设施"的本地开发体验（直接跑在 localhost，不需要额外服务）。对比 **LiveKit Agents**：更偏"基础设施优先"，默认假设有一个 WebRTC 媒体服务器在跑（通常用 Docker），更适合多人/房间场景，不太贴合"单用户桌面助手"这个形态。
- **结论**：AIHelper 的"语音连麦"手臂，参照 Pipecat 的管线组合思路（VAD+流式STT+本地LLM+流式TTS）来设计更贴合场景，不必引入 LiveKit 那一整套媒体服务器基建；具体到 Rust/Tauri 技术栈，可以是"参考 Pipecat 的组件选型，自己在 Rust 里实现等价管线"，而不一定要嵌入 Python 版 Pipecat 本体。

## Caveats / Not Found

- 以上延迟数字主要来自 Nvidia GPU（RTX 4070/4090）或 Apple Silicon 的评测，没有找到专门针对 AMD 7900XTX 的流式 STT/TTS 延迟评测。7900XTX 的原始算力大致在 RTX 4070–4080 区间，量级上应该接近，但需要实测校准，不能直接当作承诺值。
- "打断/接话"这类交互细节（如打断后如何丢弃已生成但未播放的 TTS 音频、如何快速重置 LLM 生成状态）本次调研只确认了业界的延迟目标（<200ms），没有找到针对 Rust 原生实现（而非 Python Pipecat）的具体工程参考，落地时这部分可能需要自己设计状态机。

## 补充调研（2026-07-07 二次核实：AMD/Windows 专项 + TTS/技术细节更新）

### ASR 在 AMD/Windows 上的真实可行性（本次二次调研最重要的修正）
- **faster-whisper / CTranslate2**：截至 2026 年中，官方 CTranslate2 依然**没有 ROCm 后端**，只支持 CUDA + CPU；官方 faster-whisper 的 CUDA 镜像在 AMD 机器上启动会接受 ROCm 环境变量但**静默回退到 CPU**，不会报错提示"其实没吃到 GPU"。社区已有可行的绕过方案：从源码用 `-DGPU_RUNTIME=HIP` 编译 ROCm 版 CTranslate2；针对 RX 7900 XTX 有专门的 2026 年 3 月部署指南（ROCm 7.2 + PyTorch 2.8.0 + CTranslate2-rocm 4.1.0 + faster-whisper 1.2.1 + WhisperX 3.7.4），也有打包好的 Docker 镜像（覆盖 gfx900~gfx1151）。**结论：能跑，但官方路径不支持，必须用社区补丁栈，这是部署复杂度和长期维护性上的真实成本。**
- **whisper.cpp**：Vulkan 后端跨厂商（NVIDIA/AMD/Intel 通用），2024 年上线、2025-2026 年逐步成熟；1.8.3 版本（2026年1月）针对核显场景有显著优化。在没有 CUDA 的 AMD 卡上，Vulkan（或 ROCm/HIP 路径）是"唯一有意义的加速路径"。已有社区维护的 Windows 预编译二进制（含 Vulkan 支持），无需自己编译。已知坑：多 GPU（核显+独显）设备时 Vulkan 后端按整数索引选设备，不同 API 枚举顺序不一致可能选错设备导致静默落到 CPU——单显卡台式机基本不受影响。**结论：对这套单显卡 AMD 台式机，whisper.cpp + Vulkan 是更省心、无需额外补丁的默认选项。**

### TTS 补充：2026 年上半年新增/更强的选项
在 Kokoro-82M / Piper 之外，这几个方案 2026 年上半年也进入主流视野，可作为"质量进阶"选项记录：
- **Orpheus**（Canopy AI，Llama 架构，3B/1B/400M/150M 多档，Apache 协议）：零样本声音克隆、情感引导、实时流式输出，多语言（含中文）。
- **Chatterbox**（Resemble AI，0.5B，MIT 协议）：零样本声音克隆（约 5 秒参考音频），自带情感夸张控制；官方盲测称 Turbo 音色 65.3% 优于 ElevenLabs（厂商自测数据，仅供参考，非独立验证）。
- **Sesame CSM**：多说话人场景较强，MOS 评分 4.7，接近 ElevenLabs Turbo v2.5 的 4.8。
- 需要澄清：外部资料提到的"<100ms 流式延迟"标杆（Cartesia Sonic、Qwen3-TTS、ElevenLabs Flash、Inworld Mini）**都是云端 API**，不能和本地方案直接类比；本地开源里 Kokoro 的 ~97ms 首包延迟已是第一梯队。
- 2026 年社区实际趋势是"组合使用"而非"选一个打天下"：常见搭配是 Kokoro 负责日常快速合成，Chatterbox-Turbo 负责需要高质量/克隆音色的场景。对 AIHelper MVP 而言，Kokoro 单独已足够，其余方案留作后续扩展。

### llama.cpp 长对话相关参数补充（交叉引用 `long-context-memory.md`）
`llama-server` 除 `--cache-ram` 主机内存前缀缓存外，还有几个直接相关参数：`--cache-reuse`（KV shifting 复用）、`--slot-save-path` + `/slots/{id}/save` API（手动落盘/恢复某个会话的 KV 状态）、`context shift`（`LLAMA_ARG_CONTEXT_SHIFT`，上下文写满后丢弃旧 token 的兜底行为，默认关闭）。这些是"让长对话不变慢"的具体旋钮，语音连麦的多轮 session 复用可直接复用这套机制。

## 参考资料

- [Speech-to-Text on an AMD GPU with Whisper — ROCm Blogs](https://rocm.blogs.amd.com/artificial-intelligence/whisper/README.html)
- [Does faster whisper support AMD GPU? · Issue #1370 · SYSTRAN/faster-whisper](https://github.com/SYSTRAN/faster-whisper/issues/1370)
- [WhisperX on AMD GPU (ROCm 7.2) — RX 7900 XTX Installation Guide · Discussion #1364](https://github.com/m-bain/whisperX/discussions/1364)
- [wyoming-faster-whisper-rocm（社区 ROCm 构建）](https://github.com/Donkey545/wyoming-faster-whisper-rocm)
- [Whisper.cpp 1.8.3 "12x Performance Boost" With Integrated Graphics - Phoronix](https://www.phoronix.com/news/Whisper-cpp-1.8.3-12x-Perf)
- [Vulkan Backend | ggml-org/whisper.cpp | DeepWiki](https://deepwiki.com/ggml-org/whisper.cpp/2.4.1-vulkan-backend)
- [whisper.cpp Windows binary w/ Vulkan GPU support](https://github.com/jerryshell/whisper.cpp-windows-vulkan-bin)
- [Whisper.cpp vs faster-whisper 2026: Local STT Benchmarks](https://www.promptquorum.com/power-local-llm/local-whisper-stt-comparison-2026)
- [Best Local TTS Models 2026: 8 Open-Source Voices Tested](https://localaimaster.com/blog/best-local-tts-models)
- [Kokoro vs XTTS vs Chatterbox: Best Local TTS in 2026?](https://localaimaster.com/blog/kokoro-vs-xtts-vs-chatterbox)
- [Best Open-Source TTS 2026: Chatterbox 65.3% Beats ElevenLabs](https://findskill.ai/blog/best-open-source-tts-2026/)
- [llama.cpp server README（context-shift / cache-reuse / slot-save-path）](https://github.com/ggml-org/llama.cpp/blob/master/tools/server/README.md)
- 其余来源见正文各小节内联标注（Pipecat / LiveKit / RealtimeVoiceChat 等）
