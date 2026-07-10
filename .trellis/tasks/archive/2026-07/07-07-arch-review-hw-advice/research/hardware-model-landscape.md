# Research: AMD 7900XTX + 7800X3D + 32GB DDR5 本地大模型可行性（Windows，2026年中）

- **Query**: 这套硬件能跑什么规模/量化的本地模型？哪种推理引擎在 Windows + AMD 上最实用？
- **Scope**: external (web search)
- **Date**: 2026-07-07

## Findings

### ROCm on Windows 现状（RDNA3 / 7900XTX）
- ROCm 已经到 7.2.x（2026年3月发布 7.2，首次官方支持 RDNA4/9070 系列，Windows/Linux 统一安装包）。但对 **RDNA3（7900XTX 所在代）在原生 Windows 上的支持仍然有限/实验性**：Ollama 在 Windows 上目前仍要靠实验性的 `OLLAMA_VULKAN=1` 路径，LM Studio 在 Windows 上默认走 Vulkan/OpenCL，vLLM 需要 Docker + Linux 容器。
- 结论很直接：**在 Windows 上买 7900XTX 期望 ROCm 像 CUDA 一样"开箱即用"会失望**；Linux 或 WSL2 才是 ROCm 全功能体验的路线。原生 Windows 下，**Vulkan 后端（llama.cpp / LM Studio）是务实选择**。
- 来源：[AMD ROCm Supported GPUs in 2026](https://www.kunalganglani.com/blog/rocm-consumer-gpu-cuda-alternative-2026)、[AMD Radeon for Local LLMs in 2026: Where ROCm Stands](https://runlocalmodel.com/amd-radeon-rocm-local-llm-2026.html)、[Windows support matrices by ROCm version（官方）](https://rocm.docs.amd.com/projects/radeon-ryzen/en/latest/docs/compatibility/compatibilityrad/windows/windows_compatibility.html)、[GitHub: HOWTO-7900XTX-Win-ROCM](https://github.com/OrsoEric/HOWTO-7900XTX-Win-ROCM)

### Vulkan vs ROCm 性能
- ROCm 在 prompt-processing 吞吐和多卡扩展上通常领先；Vulkan 兼容性最广（Windows/新卡/未官方支持的卡都能用），在部分场景 token 生成速度反而更快。单卡 Windows 场景下，多数 2026 年的实测建议：**Windows 用 Vulkan，Linux 才值得为 10-20% 的吞吐提升折腾 ROCm/HIP**。
- 实测参考点：7900XTX 跑 Llama 3.1 8B 约 **96 tok/s**（约为 RTX 4090 的 75%，但价格低很多）。
- 来源：[llama.cpp GPU Benchmark 2026](https://knightli.com/en/2026/04/23/llama-cpp-gpu-benchmark-cuda-rocm-vulkan-scoreboard/)、[Phoronix: ROCm 7.1 vs RADV Vulkan](https://www.phoronix.com/review/rocm-71-llama-cpp-vulkan)、[Local AI Master: 7900XTX 96 tok/s](https://localaimaster.com/blog/amd-rocm-local-llm-setup)

### 推荐推理引擎（按这套 Windows+7900XTX 配置排序）
1. **llama.cpp（Vulkan 后端）或 LM Studio（内置 Vulkan/OpenCL）**——摩擦最小，官方支持范围内。
2. 若愿意上 WSL2/双系统 Linux：ROCm 后端的 llama.cpp / vLLM，多约 10-20% 吞吐提升，但环境搭建成本明显更高。
3. Ollama：Windows 下 AMD 支持仍标注"实验性"，可用但不是最优先选择。

### 24GB 显存 + 32GB 内存下的模型选型
- **24GB 显存是本地大模型的"甜点位"**：可以跑到 ~32B 稠密模型 Q4_K_M（Qwen3-32B Q4_K_M 约 19.76GB，留有上下文空间），或更大的 MoE 模型（因为 MoE 只需把"总参数"放进显存，计算只用"激活参数"，速度不受总参数量拖累）。
- **通用"大脑"/任务分发**：**Qwen3-32B**（稠密，Q4_K_M）— 目前在这个显存档位综合评价最高的全能模型，编码/推理/工具调用都可以。
- **低延迟"快脑"（适合语音轮次响应）**：**Qwen3-30B-A3B-Instruct-2507**（MoE，总30B/激活3B）或更新的 **Qwen3.6-35B-A3B**（2026年中新发布，MoE 总35B/激活3B，原生支持MTP 投机解码，官方在 RTX 6000 上报 240 tok/s，同代 27B 版本报 160 tok/s，7900XTX 上量级预计低于此但同一数量级），或 **gpt-oss-20b**（OpenAI 开源，MoE 总21B/激活3.6B，原生 MXFP4 量化仅需 ~12-16GB，在 24GB 卡上綽綽有余，社区benchmark显示24GB卡上约 10-30 tok/s（视 reasoning effort 设置而异），官方称质量对齐 o3-mini）。MoE 模型激活参数小，生成速度明显快于同显存占用的稠密模型，非常适合"要求快"的场景。
- **代码开发模块**：**Qwen3-Coder-30B-A3B-Instruct**——同一 MoE 架构，128个专家（8个激活），专门针对 agentic coding / function calling / 长上下文（原生 256K，YaRN 可扩展到 1M）微调，非思考模式（无 thinking 输出）延迟更低；官方确认支持标准 OpenAI-style tool schema（`tools`+JSON-schema `parameters`），llama.cpp 需要 `--jinja` 参数配合 llama-server 才能正确触发 tool calling（社区反馈早期 GGUF 转换一度有 tool-calling bug，Unsloth 已与 Qwen 团队协作修复，下载时选已修复的量化版本）。
- **"想跑更大模型"的现实边界**：gpt-oss-120b 需要约 66GB（INT4 量化）才能装下，Qwen3-235B-A22B 级别更大——这套机器 24GB 显存 + 32GB 内存合计约 56GB（还要扣除系统/其它程序占用），**装不下这个级别的模型**，llama.cpp 的 `--n-cpu-moe` CPU 卸载专家层技术能救的是"内存够大、只是显存不够"的场景，这台机器是内存也不够大，所以 120B+ 级别模型在当前内存配置下不现实（除非先加内存到 64GB+）。
- **两个模型分工是合理的**：一个小 MoE（Qwen3-30B-A3B 系 / gpt-oss-20b）常驻显存做实时语音/日常对话，一个更大的稠密模型（Qwen3-32B）按需调用做深度任务（代码审查、复杂分析）——注意两者通常不能同时以全速常驻（20B MoE ~14GB + 32B 稠密 ~20GB > 24GB 显存上限），需要做加载/卸载调度，或让"大模型"任务接受更高延迟。
- 来源（本节模型存在性/参数/量化需求已于补充调研中逐一核实）：[Qwen3.6-35B-A3B 官方博客](https://qwen.ai/blog?id=qwen3.6-35b-a3b)、[Qwen/Qwen3.6-35B-A3B · Hugging Face](https://huggingface.co/Qwen/Qwen3.6-35B-A3B)、[gpt-oss-20b 硬件需求 (IntuitionLabs)](https://intuitionlabs.ai/articles/hardware-requirements-gpt-oss-20b)、[gpt-oss-20b 分GPU benchmark (Millstone AI)](https://www.millstoneai.com/inference-benchmark/gpt-oss-20b-mxfp4)、[gpt-oss-120b & gpt-oss-20b Model Card (arXiv 2508.10925)](https://arxiv.org/pdf/2508.10925)、[Qwen3-Coder-30B-A3B-Instruct · Hugging Face](https://huggingface.co/Qwen/Qwen3-Coder-30B-A3B-Instruct)、[Qwen3-Coder 本地部署指南 (Unsloth)](https://unsloth.ai/docs/models/tutorials/qwen3-coder-how-to-run-locally)

### MoE CPU 卸载技术（备用手段，非本机主力方案）
- llama.cpp 的 `--n-cpu-moe N`（配合 `-ngl 99`）可以把 MoE 模型的专家 FFN 权重卸载到系统内存，只把 attention 等常用张量留在显存，因为专家层"用得少、体积大"。原理是把 token 的小激活向量通过 PCIe 传给 CPU 计算，再传回显存，所以瓶颈是 PCIe 带宽而非 CPU 算力。
- 参考数字：RTX 3080 Ti（12GB 显存）配合此技术跑 Qwen3.6-35B-A3B 能到 20+ tok/s。但**这套技术救不了"内存也不够"的情况**——例如 60GB 级别模型在 64GB 内存机器上会直接把系统内存打满崩溃，这台机器只有 32GB 内存，天花板明显更低。
- 来源：[Doctor-Shotgun: llama.cpp MoE offload guide](https://huggingface.co/blog/Doctor-Shotgun/llamacpp-moe-offload-guide)、[Medium: Qwen3-235B-A22B partial offloading](https://medium.com/@david.sanftenberg/gpu-poor-how-to-configure-offloading-for-the-qwen-3-235b-a22b-moe-model-using-llama-cpp-13dc15287bed)

## Caveats / Not Found

- 以上 tok/s 数字大多来自 Linux/ROCm 或 Nvidia 对比评测，Windows + Vulkan 在这块 7900XTX 上的真实吞吐需要实机验证，量级应该接近但不完全等同。
- 补充调研已核实 Qwen3.6-35B-A3B、gpt-oss-20b、Qwen3-Coder-30B-A3B-Instruct 等具体型号**确实存在**（非编造），量化后显存需求也有官方/社区数据支撑；但**没有找到针对 7900XTX 这张卡的直接实测 tok/s**——现有 benchmark 主要来自 RTX 4090/3090/6000、H100/H200 等 Nvidia 卡，本文给出的"7900XTX 上量级预计"是按同显存/同架构类比推算，不是实测值，落地前建议先用小规模测试跑一轮实测再定型号。
- 32GB 内存这个约束是本次调研中反复触发"预算超限"判断的关键变量——如果未来考虑加内存到 64GB，MoE CPU 卸载技术能解锁的模型上限会显著提高，值得作为一个明确的"硬件升级选项"告诉用户。
- 本次补充核实通过 WebSearch 完成，未逐一 WebFetch 官方原始页面做逐字核对（部分域名在本环境被网络策略拦截直接抓取），核心数字来自搜索引擎对多个独立来源的摘要整合，多来源互相印证、可信度较高，但严谨起见落地前建议人工再核对一次官方页面（如 Hugging Face 模型卡、Qwen 官方博客）。
